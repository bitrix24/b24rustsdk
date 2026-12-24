#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::numerators::{
    ListParams, NumeratorFields, ResetPeriod, SequenceInput, SettingsInput,
};
use bitrix24::{Client, ClientBuilder, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V1: &str = "/rest/1/test/";
const V3: &str = "/rest/api/1/test/";
const ID: Id = Id(45);
const GENERATOR: &str = "Bitrix_Main_Numerator_Generator_SequentNumberGenerator";

fn builder(server: &MockServer, base: &str) -> ClientBuilder {
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .no_proxy()
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(1),
        })
}

fn client(server: &MockServer, base: &str) -> Client {
    builder(server, base).build().unwrap()
}

fn route(action: &str) -> String {
    format!("{V1}crm.documentgenerator.numerator.{action}.json")
}

async fn respond(server: &MockServer, action: &str, body: Value, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(route(action)))
        .and(body_json(body))
        .respond_with(response)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn reply(server: &MockServer, action: &str, body: Value, envelope: Value) {
    respond(
        server,
        action,
        body,
        ResponseTemplate::new(200).set_body_json(envelope),
    )
    .await;
}

#[tokio::test]
async fn get_keeps_original_json_and_decodes_nullable_sequence_settings() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let raw = r#"{"id":"45", "name":"Invoices","template":"INV-{NUMBER}","code":null,
        "settings":{"Bitrix_Main_Numerator_Generator_SequentNumberGenerator":{
            "start":100,"step":2,"length":0,"padString":"0","periodicBy":null,
            "timezone":null,"isDirectNumeration":false,"future":9007199254740993
        },"another":{"value":"private-marker"}}}"#;
    respond(
        &server,
        "get",
        json!({"id":45}),
        ResponseTemplate::new(200).set_body_raw(
            format!(r#"{{"result":{{"numerator":{raw}}}}}"#),
            "application/json",
        ),
    )
    .await;

    let row = client.numerators().get(ID).await.unwrap();
    assert_eq!(row.raw.get(), raw);
    assert!(!format!("{row:?}").contains("private-marker"));
    assert_eq!(row.id, Some(ID));
    assert_eq!(row.name.as_deref(), Some("Invoices"));
    assert_eq!(row.template.as_deref(), Some("INV-{NUMBER}"));
    assert!(row.code.is_none());
    let settings = row.settings.unwrap();
    assert!(settings.raw.get().contains("private-marker"));
    let sequence = settings.sequence.unwrap();
    assert_eq!(sequence.start, Some(100));
    assert_eq!(sequence.step, Some(2));
    assert_eq!(sequence.length, Some(0));
    assert_eq!(sequence.pad_string.as_deref(), Some("0"));
    assert!(sequence.periodic_by.is_none() && sequence.timezone.is_none());
    assert_eq!(sequence.is_direct_numeration, Some(false));
    assert!(sequence.raw.get().contains("9007199254740993"));
}

#[tokio::test]
async fn list_advances_by_fifty_without_a_cursor_until_an_empty_page() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.numerators();
    let rows = |start: u64| {
        (start + 1..=start + 50)
            .map(|id| json!({"id":id}))
            .collect::<Vec<_>>()
    };
    reply(
        &server,
        "list",
        json!({}),
        json!({"result":{"numerators":rows(0)}}),
    )
    .await;
    reply(
        &server,
        "list",
        json!({"start":50}),
        json!({"result":{"numerators":rows(50)},"total":"50"}),
    )
    .await;
    reply(
        &server,
        "list",
        json!({"start":100}),
        json!({"result":{"numerators":[]},"total":0}),
    )
    .await;
    let first = api.list(&ListParams::default()).await.unwrap();
    assert_eq!((first.total, first.next_start), (None, Some(50)));
    let second = api
        .list(&ListParams {
            start: first.next_start,
        })
        .await
        .unwrap();
    assert_eq!(second.numerators[0].id, Some(Id(51)));
    assert_eq!(second.numerators[49].id, Some(Id(100)));
    assert_eq!((second.total, second.next_start), (Some(50), Some(100)));
    let end = api
        .list(&ListParams {
            start: second.next_start,
        })
        .await
        .unwrap();
    assert!(end.numerators.is_empty());
    assert_eq!((end.total, end.next_start), (Some(0), None));
}

#[tokio::test]
async fn short_page_stops_by_length_and_keeps_sparse_rows_and_page_count() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    reply(
        &server,
        "list",
        json!({"start":0}),
        json!({
            "result":{"numerators":[
                {"id":"3","code":"INVOICE","settings":{(GENERATOR):{"start":0,"periodicBy":"day"}}},
                {"id":null,"code":"","settings":null},
                {"name":"Sparse","future":"private-marker"},
                {"id":8,"settings":{}}
            ]}, "total":"19"
        }),
    )
    .await;
    let page = client
        .numerators()
        .list(&ListParams { start: Some(0) })
        .await
        .unwrap();
    assert_eq!((page.total, page.next_start), (Some(19), None));
    let rows = &page.numerators;
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].id, Some(Id(3)));
    assert_eq!(rows[0].code.as_deref(), Some("INVOICE"));
    let seq = rows[0]
        .settings
        .as_ref()
        .unwrap()
        .sequence
        .as_ref()
        .unwrap();
    assert_eq!(seq.start, Some(0));
    assert_eq!(seq.periodic_by, Some(ResetPeriod::Day));
    assert!(seq.length.is_none() && seq.pad_string.is_none() && seq.is_direct_numeration.is_none());
    assert!(rows[1].id.is_none() && rows[1].settings.is_none());
    assert_eq!(rows[1].code.as_deref(), Some(""));
    assert!(rows[2].id.is_none() && rows[2].code.is_none());
    assert!(rows[2].raw.get().contains("private-marker"));
    assert!(!format!("{page:?}").contains("private-marker"));
    assert!(rows[3].settings.as_ref().unwrap().sequence.is_none());
}

#[tokio::test]
async fn php_empty_settings_are_present_in_list_and_get_with_the_original_array() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.numerators();
    let row = json!({"id":"45","settings":[]});
    reply(
        &server,
        "list",
        json!({}),
        json!({"result":{"numerators":[row]}}),
    )
    .await;
    reply(
        &server,
        "get",
        json!({"id":45}),
        json!({"result":{"numerator":row}}),
    )
    .await;

    let mut page = api.list(&ListParams::default()).await.unwrap();
    let single = api.get(ID).await.unwrap();
    for item in [page.numerators.pop().unwrap(), single] {
        assert_eq!(item.id, Some(ID));
        let settings = item.settings.unwrap();
        assert!(settings.sequence.is_none());
        assert_eq!(settings.raw.get(), "[]");
    }
}

#[tokio::test]
async fn add_sends_nested_generator_and_reads_wrapped_record() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let fields = NumeratorFields {
        settings: Some(SettingsInput {
            sequence: SequenceInput {
                start: Some(100),
                step: Some(3),
                length: Some(6),
                pad_string: Some("0".into()),
                periodic_by: Some(ResetPeriod::Month),
                timezone: Some("Europe/Moscow".into()),
                is_direct_numeration: Some(false),
            },
        }),
        extra: [("name".into(), json!("ignored"))].into_iter().collect(),
        ..NumeratorFields::new("Orders", "ORD-{NUMBER}")
    };
    let settings = json!({(GENERATOR):{
        "start":100,"step":3,"length":6,"padString":"0","periodicBy":"month",
        "timezone":"Europe/Moscow","isDirectNumeration":false
    }});
    reply(
        &server,
        "add",
        json!({"fields":{"name":"Orders","template":"ORD-{NUMBER}","settings":settings}}),
        json!({"result":{"numerator":{"id":45,"name":"Orders","settings":settings}}}),
    )
    .await;
    let saved = client.numerators().add(&fields).await.unwrap();
    assert_eq!(saved.id, Some(ID));
    let seq = saved.settings.unwrap().sequence.unwrap();
    assert_eq!(seq.periodic_by, Some(ResetPeriod::Month));
    assert_eq!(seq.timezone.as_deref(), Some("Europe/Moscow"));
}

#[tokio::test]
async fn update_sends_only_changed_fields_and_decodes_result_directly() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.numerators();
    let fields = NumeratorFields {
        settings: Some(SettingsInput {
            sequence: SequenceInput {
                length: Some(0),
                periodic_by: Some(ResetPeriod::Disabled),
                timezone: Some(String::new()),
                is_direct_numeration: Some(false),
                ..Default::default()
            },
        }),
        ..Default::default()
    };
    let changes = json!({(GENERATOR):{
        "length":0, "periodicBy":"", "timezone":"", "isDirectNumeration":false
    }});
    let stored = json!({(GENERATOR):{"periodicBy":null,"timezone":null}});
    reply(
        &server,
        "update",
        json!({"id":45,"fields":{"settings":changes}}),
        json!({"result":{"id":"45","code":null,"settings":stored}}),
    )
    .await;
    let saved = api.update(ID, &fields).await.unwrap();
    assert_eq!(saved.id, Some(ID));
    assert!(saved
        .settings
        .unwrap()
        .sequence
        .unwrap()
        .periodic_by
        .is_none());

    reply(
        &server,
        "update",
        json!({"id":45,"fields":{"template":"NEW-{NUMBER}"}}),
        json!({"result":{
            "id":45, "template":"NEW-{NUMBER}",
            "settings":{(GENERATOR):{"periodicBy":"year","isDirectNumeration":true}}
        }}),
    )
    .await;
    let row = api
        .update(
            ID,
            &NumeratorFields {
                template: Some("NEW-{NUMBER}".into()),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(row.template.as_deref(), Some("NEW-{NUMBER}"));
    let seq = row.settings.unwrap().sequence.unwrap();
    assert_eq!(seq.periodic_by, Some(ResetPeriod::Year));
    assert_eq!(seq.is_direct_numeration, Some(true));
}

#[tokio::test]
async fn invalid_ids_and_missing_creation_fields_fail_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.numerators();
    for fields in [
        NumeratorFields::default(),
        NumeratorFields::new(" ", "{NUMBER}"),
        NumeratorFields::new("Orders", ""),
        NumeratorFields {
            name: Some("Orders".into()),
            extra: [("template".into(), Value::Null)].into_iter().collect(),
            ..Default::default()
        },
    ] {
        assert!(matches!(api.add(&fields).await, Err(Error::Params(_))));
    }
    assert!(matches!(api.get(Id(0)).await, Err(Error::Params(_))));
    assert!(matches!(
        api.update(Id(0), &NumeratorFields::default()).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(api.delete(Id(0)).await, Err(Error::Params(_))));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn malformed_pages_and_unrepresentable_offsets_are_not_end_of_list() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.numerators();
    for result in [
        json!({}),
        json!([[]]),
        json!({"numerators":false}),
        json!({"numerators":null}),
        json!({"numerators":{}}),
        json!({"numerators":[null]}),
        json!({"numerators":[[]]}),
        json!({"numerators":[{"id":"0"}]}),
        json!({"numerators":[{"id":45,"settings":[1]}]}),
        json!({"numerators":[],"numerator":{"id":45}}),
        json!({"numerators":vec![json!({"id":1});51]}),
    ] {
        reply(&server, "list", json!({}), json!({"result":result})).await;
        assert!(matches!(
            api.list(&ListParams::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    reply(
        &server,
        "list",
        json!({"start":u64::MAX}),
        json!({"result":{"numerators":vec![json!({"id":1});50]}}),
    )
    .await;
    assert!(matches!(
        api.list(&ListParams {
            start: Some(u64::MAX)
        })
        .await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn an_unknown_reset_period_is_readable_but_never_sent() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    reply(
        &server,
        "get",
        json!({"id":45}),
        json!({"result":{"numerator":{"id":45,"settings":{(GENERATOR):{"start":7,"periodicBy":"quarter"}}}}}),
    )
    .await;
    let stored = client.numerators().get(ID).await.unwrap();
    let seq = stored.settings.unwrap().sequence.unwrap();
    assert_eq!(seq.periodic_by, Some(ResetPeriod::Unknown));
    assert_eq!(seq.start, Some(7));
    assert!(seq.raw.get().contains("quarter"));
    // Writing the placeholder back would silently change the numerator.
    assert!(serde_json::to_value(ResetPeriod::Unknown).is_err());
    let mut fields = NumeratorFields::new("Orders", "{NUMBER}");
    fields.settings = Some(SettingsInput::new(SequenceInput {
        periodic_by: seq.periodic_by,
        ..Default::default()
    }));
    let api = client.numerators();
    for result in [api.add(&fields).await, api.update(ID, &fields).await] {
        assert!(matches!(result, Err(Error::Params(_))));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn get_rejects_wrong_identity_or_malformed_settings_without_leaking_data() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    for numerator in [
        json!({"id":44}),
        json!({"id":null}),
        json!({"id":"private-marker"}),
        json!({"id":45,"settings":[1]}),
        json!({"id":45,"settings":[{}]}),
        json!({"id":45,"settings":{(GENERATOR):[1,2]}}),
        json!({"id":45,"settings":{(GENERATOR):{"periodicBy":{"day":null}}}}),
        json!({"id":45,"settings":{(GENERATOR):{"isDirectNumeration":"N"}}}),
    ] {
        reply(
            &server,
            "get",
            json!({"id":45}),
            json!({"result":{"numerator":numerator}}),
        )
        .await;
        let error = client.numerators().get(ID).await.unwrap_err();
        assert!(matches!(error, Error::Protocol(_)));
        assert!(!format!("{error:?}").contains("private-marker"));
    }
}

#[tokio::test]
async fn wrong_wrappers_duplicate_ids_and_mixed_results_cannot_confirm_writes() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.numerators();
    let fields = NumeratorFields::new("Orders", "{NUMBER}");
    let add = json!({"fields":{"name":"Orders","template":"{NUMBER}"}});
    let update = json!({"id":45,"fields":{"name":"Orders","template":"{NUMBER}"}});
    for raw in [
        r#"{"id":45}"#,
        r#"[{"id":45}]"#,
        r#"{"numerator":false}"#,
        r#"{"numerator":null}"#,
        r#"{"numerator":{}}"#,
        r#"{"numerator":{"id":"0"}}"#,
        r#"{"numerator":{"id":44,"id":45}}"#,
        r#"{"numerator":{"id":44},"numerator":{"id":45}}"#,
        r#"{"id":44,"numerator":{"id":45}}"#,
    ] {
        respond(
            &server,
            "add",
            add.clone(),
            ResponseTemplate::new(200)
                .set_body_raw(format!(r#"{{"result":{raw}}}"#), "application/json"),
        )
        .await;
        assert!(matches!(api.add(&fields).await, Err(Error::Protocol(_))));
    }
    for raw in [
        "null",
        "false",
        "true",
        "[]",
        "{}",
        r#"{"id":44}"#,
        r#"{"id":null}"#,
        r#"{"id":44,"id":45}"#,
        r#"{"numerator":{"id":45}}"#,
        r#"{"id":45,"numerator":{"id":46}}"#,
    ] {
        respond(
            &server,
            "update",
            update.clone(),
            ResponseTemplate::new(200)
                .set_body_raw(format!(r#"{{"result":{raw}}}"#), "application/json"),
        )
        .await;
        assert!(matches!(
            api.update(ID, &fields).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn only_explicit_null_confirms_deletion() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.numerators();
    let body = json!({"id":45});
    for envelope in [
        json!({}),
        json!({"result":false}),
        json!({"result":true}),
        json!({"result":0}),
        json!({"result":""}),
        json!({"result":[]}),
        json!({"result":{}}),
        json!({"result":null,"error":"QUERY_LIMIT_EXCEEDED"}),
        json!({"result":null,"error_description":"failure"}),
    ] {
        reply(&server, "delete", body.clone(), envelope).await;
        assert!(matches!(api.delete(ID).await, Err(Error::Protocol(_))));
    }
    reply(&server, "delete", body, json!({"result":null})).await;
    api.delete(ID).await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 10);
}

const CALLS: [(&str, u32); 5] = [
    ("list", 2),
    ("get", 2),
    ("add", 1),
    ("update", 1),
    ("delete", 1),
];

async fn failures(client: &Client) -> [Error; 5] {
    let api = client.numerators();
    let fields = NumeratorFields::new("Orders", "{NUMBER}");
    [
        api.list(&ListParams::default()).await.unwrap_err(),
        api.get(ID).await.unwrap_err(),
        api.add(&fields).await.unwrap_err(),
        api.update(ID, &fields).await.unwrap_err(),
        api.delete(ID).await.unwrap_err(),
    ]
}

#[tokio::test]
async fn v3_fails_before_http_and_parameter_validation() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (err, (action, _)) in failures(&client).await.into_iter().zip(CALLS) {
        let expected = format!("crm.documentgenerator.numerator.{action}");
        assert!(matches!(err, Error::V3Unsupported(name) if name == expected));
    }
    assert!(matches!(
        client.numerators().add(&NumeratorFields::default()).await,
        Err(Error::V3Unsupported(_))
    ));
    assert!(matches!(
        client.numerators().delete(Id(0)).await,
        Err(Error::V3Unsupported(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn only_reads_retry_ambiguous_gateway_failures() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    for (action, attempts) in CALLS {
        Mock::given(method("POST"))
            .and(path(route(action)))
            .respond_with(ResponseTemplate::new(502))
            .expect(u64::from(attempts))
            .mount(&server)
            .await;
    }
    for (err, (action, attempts)) in failures(&client).await.into_iter().zip(CALLS) {
        let error = err.api().unwrap();
        assert_eq!(
            error.method,
            format!("crm.documentgenerator.numerator.{action}")
        );
        assert_eq!((error.http_status, error.attempt), (502, attempts));
    }
}

#[tokio::test]
async fn timed_out_creation_is_not_replayed() {
    let server = MockServer::start().await;
    let client = builder(&server, V1)
        .timeout(Duration::from_millis(300))
        .build()
        .unwrap();
    Mock::given(method("POST"))
        .and(path(route("add")))
        .and(body_json(
            json!({"fields":{"name":"Orders","template":"{NUMBER}"}}),
        ))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(3)))
        .expect(1)
        .mount(&server)
        .await;
    let err = client
        .numerators()
        .add(&NumeratorFields::new("Orders", "{NUMBER}"))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Transport { source, .. } if source.is_timeout()));
}

#[tokio::test]
async fn empty_and_numeric_error_codes_keep_descriptions_without_replay() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let body = json!({"fields":{"name":"Orders","template":"{NUMBER}"}});
    for (code, description) in [
        ("0", "Empty required fields"),
        ("", "Cannot modify templates"),
    ] {
        respond(
            &server,
            "add",
            body.clone(),
            ResponseTemplate::new(400).set_body_json(json!({
                "error":code,"error_description":description
            })),
        )
        .await;
        let err = client
            .numerators()
            .add(&NumeratorFields::new("Orders", "{NUMBER}"))
            .await
            .unwrap_err();
        let error = err.api().unwrap();
        assert_eq!((error.http_status, error.attempt), (400, 1));
        assert_eq!(error.code, code);
        assert_eq!(error.description, description);
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn explicit_limiter_refusal_allows_same_write_to_be_sent_again() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let body = json!({"fields":{"name":"Orders","template":"{NUMBER}"}});
    respond(
        &server,
        "add",
        body.clone(),
        ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
    )
    .await;
    reply(
        &server,
        "add",
        body,
        json!({"result":{"numerator":{"id":"45"}}}),
    )
    .await;
    let row = client
        .numerators()
        .add(&NumeratorFields::new("Orders", "{NUMBER}"))
        .await
        .unwrap();
    assert_eq!(row.id, Some(ID));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

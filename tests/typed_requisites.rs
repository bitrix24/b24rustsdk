#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::requisites::{
    EntityTypeId, ListParams, Order, RequisiteFields, Sort, SortIndex, YesNo,
};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(server: &MockServer, v3: bool) -> Client {
    let base = if v3 {
        "/rest/api/1/test/"
    } else {
        "/rest/1/test/"
    };
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        })
        .build()
        .unwrap()
}

fn route(action: &str) -> String {
    format!("/rest/1/test/crm.requisite.{action}.json")
}

async fn reply(server: &MockServer, action: &str, body: Value, response: Value) {
    Mock::given(method("POST"))
        .and(path(route(action)))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(response))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn new_fields() -> RequisiteFields {
    RequisiteFields::new(EntityTypeId::COMPANY, Id(21), Id(1), "Office")
}

fn add_body() -> Value {
    json!({"fields":{"ENTITY_TYPE_ID":4,"ENTITY_ID":21,"PRESET_ID":1,"NAME":"Office"}})
}

fn patch() -> RequisiteFields {
    RequisiteFields {
        name: Some("Branch".into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn fields_are_a_direct_map_with_custom_settings_and_status_types() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    reply(
        &server,
        "fields",
        json!({}),
        json!({"result":{
            "ID":{"type":"integer","isReadOnly":true,"title":"ID"},
            "PRESET_ID":{"type":"integer","isRequired":true,"isImmutable":true},
            "RQ_TAX_REGIME":{"type":"crm_status","statusType":["RQ_TAX_REGIME_MX"]},
            "UF_CRM_101":{"type":"string","isDynamic":true,"isMultiple":false,
                "formLabel":"Reference","settings":{"DEFAULT_VALUE":"private-marker"}}
        }}),
    )
    .await;
    let fields = client.requisites().fields().await.unwrap();
    assert_eq!(fields["ID"].is_read_only, Some(true));
    assert_eq!(fields["PRESET_ID"].is_required, Some(true));
    assert_eq!(fields["PRESET_ID"].is_immutable, Some(true));
    assert_eq!(
        fields["RQ_TAX_REGIME"].field_type.as_deref(),
        Some("crm_status")
    );
    assert!(fields["RQ_TAX_REGIME"]
        .raw
        .get()
        .contains("RQ_TAX_REGIME_MX"));
    assert_eq!(fields["UF_CRM_101"].is_dynamic, Some(true));
    assert_eq!(fields["UF_CRM_101"].is_multiple, Some(false));
    assert!(fields["UF_CRM_101"].raw.get().contains("private-marker"));
    assert!(!format!("{fields:?}").contains("private-marker"));
    reply(&server, "fields", json!({}), json!({"result":{}})).await;
    assert!(client.requisites().fields().await.unwrap().is_empty());
}

#[tokio::test]
async fn get_reads_mixed_ids_and_preserves_strings_flags_nulls_and_unknown_fields() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let record = json!({
        "ID":"31","ENTITY_TYPE_ID":"4","ENTITY_ID":21,"PRESET_ID":"1",
        "CREATED_BY_ID":"9","MODIFY_BY_ID":null,"DATE_CREATE":"2025-10-09T12:00:00+02:00",
        "DATE_MODIFY":"","NAME":"Office","CODE":null,"XML_ID":"external-31",
        "ACTIVE":"Y","ADDRESS_ONLY":"N","SORT":"500","RQ_COMPANY_ID":"A-001",
        "RQ_COMPANY_NAME":"Example","RQ_FIRST_NAME":null,"RQ_INN":"00123",
        "RQ_VAT_PAYER":"N","UF_CRM_101":["private-marker"],"FUTURE":{"custom":true}
    });
    reply(&server, "get", json!({"id":31}), json!({"result":record})).await;
    let row = client.requisites().get(Id(31)).await.unwrap();
    assert_eq!(row.id, Some(Id(31)));
    assert_eq!(row.entity_type_id, Some(EntityTypeId::COMPANY));
    assert_eq!(row.entity_id, Some(Id(21)));
    assert_eq!(row.preset_id, Some(Id(1)));
    assert_eq!(row.created_by_id, Some(Id(9)));
    assert_eq!(row.date_modify.as_deref(), Some(""));
    assert!(row.modify_by_id.is_none() && row.code.is_none() && row.rq_last_name.is_none());
    assert_eq!(row.active, Some(YesNo::Yes));
    assert_eq!(row.address_only, Some(YesNo::No));
    assert_eq!(row.sort, Some(SortIndex(500)));
    assert_eq!(row.rq_company_id.as_deref(), Some("A-001"));
    assert_eq!(row.rq_inn.as_deref(), Some("00123"));
    assert_eq!(
        serde_json::from_str::<Value>(row.raw.get()).unwrap(),
        record
    );
    assert!(!format!("{row:?}").contains("private-marker"));
}

#[tokio::test]
async fn list_keeps_v1_filters_order_and_outer_page_metadata() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisites();
    let mut params = ListParams {
        select: Some(vec!["ID".into(), "ENTITY_TYPE_ID".into(), "SORT".into()]),
        filter: Some(
            [
                ("@ENTITY_ID".into(), json!([21, 22])),
                ("=PRESET_ID".into(), json!("1")),
            ]
            .into_iter()
            .collect(),
        ),
        order: Order(vec![Sort::desc("SORT"), Sort::asc("ID")]),
        start: None,
    };
    let mut body = json!({
        "filter":{"@ENTITY_ID":[21,22],"=PRESET_ID":"1"},
        "order":{"SORT":"DESC","ID":"ASC"},"select":["ID","ENTITY_TYPE_ID","SORT"]
    });
    let rows: Vec<_> = (1..=50)
        .map(|id| json!({"ID":id,"ENTITY_TYPE_ID":3,"SORT":0}))
        .collect();
    reply(
        &server,
        "list",
        body.clone(),
        json!({"result":rows,"next":"50","total":"51"}),
    )
    .await;
    let page = api.list(&params).await.unwrap();
    assert_eq!(page.requisites.len(), 50);
    assert_eq!(
        page.requisites[0].entity_type_id,
        Some(EntityTypeId::CONTACT)
    );
    assert_eq!(page.requisites[0].sort, Some(SortIndex(0)));
    assert_eq!(page.requisites[49].id, Some(Id(50)));
    assert_eq!((page.next, page.total), (Some(50), Some(51)));
    let requests = server.received_requests().await.unwrap();
    let sent = std::str::from_utf8(&requests[0].body).unwrap();
    assert!(sent.contains(r#""order":{"SORT":"DESC","ID":"ASC"}"#));

    params.start = page.next;
    body["start"] = json!(50);
    reply(
        &server,
        "list",
        body,
        json!({"result":[{"ID":"51","SORT":null}],"total":51}),
    )
    .await;
    let last = api.list(&params).await.unwrap();
    assert_eq!(last.requisites[0].id, Some(Id(51)));
    assert_eq!(last.requisites[0].sort, None);
    assert_eq!((last.next, last.total), (None, Some(51)));
}

#[tokio::test]
async fn list_allows_a_custom_field_only_and_distinguishes_zero_from_missing() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisites();
    let params = ListParams {
        select: Some(vec!["UF_CRM_101".into()]),
        ..Default::default()
    };
    reply(
        &server,
        "list",
        json!({"select":["UF_CRM_101"]}),
        json!({"result":[{"UF_CRM_101":"45"}]}),
    )
    .await;
    let page = api.list(&params).await.unwrap();
    assert_eq!(page.total, None);
    assert_eq!(page.requisites[0].id, None);
    assert_eq!(page.requisites[0].raw.get(), r#"{"UF_CRM_101":"45"}"#);
    let empty = ListParams {
        select: Some(vec![]),
        start: Some(0),
        ..Default::default()
    };
    reply(
        &server,
        "list",
        json!({"select":[],"start":0}),
        json!({"result":[],"total":0}),
    )
    .await;
    let page = api.list(&empty).await.unwrap();
    assert!(page.requisites.is_empty());
    assert_eq!((page.next, page.total), (None, Some(0)));
}

#[tokio::test]
async fn writes_merge_extra_preserve_nulls_and_decode_scalar_results() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisites();
    let mut fields = new_fields();
    fields.rq_inn = Some("00123".into());
    fields.active = Some(YesNo::Yes);
    fields.extra.insert("NAME".into(), Value::Null);
    fields.extra.insert("UF_CRM_101".into(), json!(["A", "B"]));
    reply(
        &server,
        "add",
        json!({"fields":{
            "NAME":"Office","ENTITY_TYPE_ID":4,"ENTITY_ID":21,"PRESET_ID":1,
            "RQ_INN":"00123","ACTIVE":"Y","UF_CRM_101":["A","B"]
        }}),
        json!({"result":"31"}),
    )
    .await;
    let id = api.add(&fields).await.unwrap();
    assert_eq!(id, Id(31));
    let mut changes = RequisiteFields {
        sort: Some(0),
        address_only: Some(YesNo::No),
        ..Default::default()
    };
    changes.extra.insert("RQ_KPP".into(), Value::Null);
    reply(
        &server,
        "update",
        json!({"id":31,"fields":{"SORT":0,"ADDRESS_ONLY":"N","RQ_KPP":null}}),
        json!({"result":true}),
    )
    .await;
    assert!(api.update(id, &changes).await.unwrap());
    reply(&server, "delete", json!({"id":31}), json!({"result":true})).await;
    assert!(api.delete(id).await.unwrap());

    let contact = RequisiteFields {
        extra: [
            ("ENTITY_TYPE_ID".into(), json!("3")),
            ("ENTITY_ID".into(), json!("22")),
            ("PRESET_ID".into(), json!(2)),
            ("NAME".into(), json!("Personal")),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    reply(
        &server,
        "add",
        json!({"fields":contact.extra}),
        json!({"result":32}),
    )
    .await;
    let id = api.add(&contact).await.unwrap();
    assert_eq!(id, Id(32));
    reply(
        &server,
        "update",
        json!({"id":32,"fields":{"NAME":"Branch"}}),
        json!({"result":false}),
    )
    .await;
    assert!(!api.update(id, &patch()).await.unwrap());
    reply(&server, "delete", json!({"id":32}), json!({"result":false})).await;
    assert!(!api.delete(id).await.unwrap());
}

#[tokio::test]
async fn v3_is_rejected_before_input_validation_or_http() {
    let server = MockServer::start().await;
    let client = client(&server, true);
    let api = client.requisites();
    for (action, error) in [
        ("fields", api.fields().await.unwrap_err()),
        ("get", api.get(Id(0)).await.unwrap_err()),
        ("list", api.list(&Default::default()).await.unwrap_err()),
        ("add", api.add(&Default::default()).await.unwrap_err()),
        (
            "update",
            api.update(Id(0), &Default::default()).await.unwrap_err(),
        ),
        ("delete", api.delete(Id(0)).await.unwrap_err()),
    ] {
        assert!(
            matches!(error, Error::V3Unsupported(name) if name == format!("crm.requisite.{action}"))
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_params_stop_before_http_even_through_extra() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisites();
    let duplicate = ListParams {
        order: Order(vec![Sort::asc("ID"), Sort::desc("ID")]),
        ..Default::default()
    };
    for error in [
        api.get(Id(0)).await.unwrap_err(),
        api.delete(Id(0)).await.unwrap_err(),
        api.update(Id(0), &patch()).await.unwrap_err(),
        api.update(Id(1), &Default::default()).await.unwrap_err(),
        api.update(Id(1), &new_fields()).await.unwrap_err(),
        api.list(&duplicate).await.unwrap_err(),
    ] {
        assert!(matches!(error, Error::Params(_)));
    }
    for fields in [
        RequisiteFields::default(),
        RequisiteFields {
            entity_id: Some(Id(0)),
            ..new_fields()
        },
        RequisiteFields {
            preset_id: None,
            ..new_fields()
        },
        RequisiteFields {
            entity_type_id: Some(EntityTypeId::DEAL),
            ..new_fields()
        },
        RequisiteFields {
            name: Some("  ".into()),
            ..new_fields()
        },
        RequisiteFields {
            preset_id: None,
            extra: [("PRESET_ID".into(), json!("0"))].into_iter().collect(),
            ..new_fields()
        },
    ] {
        assert!(matches!(api.add(&fields).await, Err(Error::Params(_))));
    }
    for (key, value) in [
        ("ID", json!(1)),
        ("DATE_CREATE", Value::Null),
        ("CREATED_BY_ID", json!(1)),
        ("ENTITY_TYPE_ID", json!(4)),
        ("entity_id", json!("1")),
        ("PRESET_ID", Value::Null),
        ("NAME", json!(" ")),
        ("NAME", Value::Null),
        ("ACTIVE", json!(true)),
        ("ADDRESS_ONLY", json!("X")),
        ("SORT", json!(0.5)),
        ("RQ_INN", json!(123)),
        (" ", json!(1)),
    ] {
        let fields = RequisiteFields {
            extra: [(key.into(), value)].into_iter().collect(),
            ..Default::default()
        };
        assert!(matches!(
            api.update(Id(1), &fields).await,
            Err(Error::Params(_))
        ));
    }
    let mut fields = new_fields();
    fields.extra.insert("ID".into(), json!("9"));
    assert!(matches!(api.add(&fields).await, Err(Error::Params(_))));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn wrong_envelopes_and_invalid_projections_are_protocol_errors() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisites();
    for result in [
        Value::Null,
        json!([]),
        json!({"fields":{"ID":{"type":"integer"}}}),
        json!({"result":{"ID":{"type":"integer"}}}),
        json!({"ID":{}}),
        json!({"NAME":{"type":" "}}),
        json!({"ID":null}),
        json!({"NAME":{"isRequired":"Y"}}),
    ] {
        reply(&server, "fields", json!({}), json!({"result":result})).await;
        assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    }
    for result in [
        Value::Null,
        json!([]),
        json!({}),
        json!({"requisite":{"ID":7}}),
        json!({"ID":"8"}),
        json!({"ID":7,"SORT":"1.2"}),
        json!({"ID":7,"ACTIVE":true}),
        json!({"ID":7,"ENTITY_TYPE_ID":"2"}),
        json!({"ID":7,"ENTITY_ID":0}),
    ] {
        reply(&server, "get", json!({"id":7}), json!({"result":result})).await;
        assert!(matches!(api.get(Id(7)).await, Err(Error::Protocol(_))));
    }
    for envelope in [
        json!({}),
        json!({"result":null}),
        json!({"result":{"items":[]}}),
        json!({"result":{"requisites":[]}}),
        json!({"result":[null]}),
        json!({"result":[[]]}),
        json!({"result":[{"ID":"0"}]}),
        json!({"result":[{"ID":4,"PRESET_ID":"bad"}]}),
        json!({"result":[],"next":-1}),
        json!({"result":[],"total":false}),
    ] {
        reply(&server, "list", json!({}), envelope).await;
        assert!(matches!(
            api.list(&Default::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    let params = ListParams {
        select: Some(vec!["ID".into()]),
        ..Default::default()
    };
    reply(
        &server,
        "list",
        json!({"select":["ID"]}),
        json!({"result":[{"ID":null}]}),
    )
    .await;
    assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
}

#[tokio::test]
async fn duplicate_names_do_not_hide_conflicting_ids_or_metadata() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    for (action, raw) in [
        (
            "fields",
            r#"{"result":{"NAME":{"isRequired":true},"NAME":{}}}"#,
        ),
        ("get", r#"{"result":{"ID":8,"ID":"7"}}"#),
    ] {
        Mock::given(path(route(action)))
            .respond_with(ResponseTemplate::new(200).set_body_raw(raw, "application/json"))
            .expect(1)
            .mount(&server)
            .await;
    }
    assert!(matches!(
        client.requisites().fields().await,
        Err(Error::Protocol(_))
    ));
    assert!(matches!(
        client.requisites().get(Id(7)).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn malformed_or_conflicting_write_results_neither_confirm_nor_replay() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisites();
    let mut expected = 0;
    for envelope in [
        json!({}),
        json!({"result":null}),
        json!({"result":0}),
        json!({"result":"0"}),
        json!({"result":{"ID":7}}),
        json!({"result":true}),
        json!({"result":7,"error":"QUERY_LIMIT_EXCEEDED"}),
    ] {
        reply(&server, "add", add_body(), envelope).await;
        assert!(matches!(
            api.add(&new_fields()).await,
            Err(Error::Protocol(_))
        ));
        expected += 1;
    }
    for envelope in [
        json!({}),
        json!({"result":null}),
        json!({"result":1}),
        json!({"result":"true"}),
        json!({"result":{"success":true}}),
        json!({"result":true,"error":"QUERY_LIMIT_EXCEEDED"}),
    ] {
        reply(
            &server,
            "update",
            json!({"id":7,"fields":{"NAME":"Branch"}}),
            envelope.clone(),
        )
        .await;
        reply(&server, "delete", json!({"id":7}), envelope).await;
        assert!(matches!(
            api.update(Id(7), &patch()).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(api.delete(Id(7)).await, Err(Error::Protocol(_))));
        expected += 2;
    }
    assert_eq!(server.received_requests().await.unwrap().len(), expected);
}

#[tokio::test]
async fn only_reads_retry_an_ambiguous_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisites();
    for action in ["fields", "get", "list", "add", "update", "delete"] {
        Mock::given(method("POST"))
            .and(path(route(action)))
            .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
    }
    reply(&server, "fields", json!({}), json!({"result":{}})).await;
    reply(&server, "get", json!({"id":7}), json!({"result":{"ID":7}})).await;
    reply(&server, "list", json!({}), json!({"result":[]})).await;
    assert!(api.fields().await.unwrap().is_empty());
    assert_eq!(api.get(Id(7)).await.unwrap().id, Some(Id(7)));
    assert!(api
        .list(&Default::default())
        .await
        .unwrap()
        .requisites
        .is_empty());
    for error in [
        api.add(&new_fields()).await.unwrap_err(),
        api.update(Id(7), &patch()).await.unwrap_err(),
        api.delete(Id(7)).await.unwrap_err(),
    ] {
        assert_eq!(error.api().unwrap().http_status, 502);
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 9);
}

#[tokio::test]
async fn explicit_rejection_allows_retry_and_empty_error_code_keeps_description() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisites();
    Mock::given(path(route("add")))
        .and(body_json(add_body()))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    reply(&server, "add", add_body(), json!({"result":7})).await;
    assert_eq!(api.add(&new_fields()).await.unwrap(), Id(7));
    Mock::given(path(route("get")))
        .and(body_json(json!({"id":7})))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({"error":"","error_description":"Access denied."})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let error = api.get(Id(7)).await.unwrap_err();
    let info = error.api().unwrap();
    assert!(info.code.is_empty());
    assert_eq!(info.description, "Access denied.");
}

#[tokio::test]
async fn list_preserves_numeric_and_string_zero_access_errors() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    for code in [json!(0), json!("0")] {
        Mock::given(method("POST"))
            .and(path(route("list")))
            .and(body_json(json!({})))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({
                "error":code,"error_description":"Access denied."
            })))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        let error = client
            .requisites()
            .list(&ListParams::default())
            .await
            .unwrap_err();
        let info = error.api().unwrap();
        assert_eq!((info.http_status, info.attempt), (400, 1));
        assert_eq!(info.code, "0");
        assert_eq!(info.description, "Access denied.");
    }
}

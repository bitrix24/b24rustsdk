#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::items::EntityTypeId;
use bitrix24::typed::crm::types::{
    LinkFlag, ListParams, Order, RelationInput, RelationsInput, Sort, TypeFields, YesNo,
};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V1: &str = "/rest/1/test/";
const V3: &str = "/rest/api/1/test/";
const KIND: EntityTypeId = EntityTypeId::new(2024);
const ID: Id = Id(16);

fn client(server: &MockServer, base: &str) -> Client {
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(1),
        })
        .build()
        .unwrap()
}

async fn reply(server: &MockServer, action: &str, body: Value, envelope: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{V1}crm.type.{action}.json")))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn list_keeps_sort_priority_sparse_rows_and_outer_metadata() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let mut query = ListParams {
        filter: Some(
            [
                ("customSectionId".into(), json!(4)),
                (
                    "0".into(),
                    json!({"logic":"OR","0":{"%title":"A"},"1":{"%title":"B"}}),
                ),
            ]
            .into_iter()
            .collect(),
        ),
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        start: Some(50),
    };
    reply(&server, "list", json!({
        "filter":{"customSectionId":4,"0":{"logic":"OR","0":{"%title":"A"},"1":{"%title":"B"}}},
        "order":{"title":"ASC","id":"DESC"}, "start":50
    }), json!({
        "result":{"types":[
            {"id":"16","entityTypeId":2024,"title":"A","isStagesEnabled":"N","code":"","customSectionId":null},
            {"title":"B","daysBeforeClose":null,"future":"private-marker"}
        ]},"next":"100","total":101
    })).await;

    let page = client.crm_types().list(&query).await.unwrap();
    assert_eq!((page.next, page.total), (Some(100), Some(101)));
    assert_eq!(page.types.len(), 2);
    let first = &page.types[0];
    assert_eq!(first.id, Some(ID));
    assert_eq!(first.entity_type_id, Some(KIND));
    assert_eq!(first.is_stages_enabled, Some(YesNo::No));
    assert_eq!(first.code.as_deref(), Some(""));
    assert!(first.custom_section_id.is_none() && first.relations.is_none());
    let second = &page.types[1];
    assert!(second.id.is_none() && second.days_before_close.is_none());
    assert!(second.raw.get().contains("private-marker"));
    assert!(!format!("{page:?}").contains("private-marker"));

    query.order.0.push(Sort::asc("id"));
    assert!(matches!(
        client.crm_types().list(&query).await,
        Err(Error::Params(_))
    ));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let body = std::str::from_utf8(&requests[0].body).unwrap();
    assert!(body.contains(r#""order":{"title":"ASC","id":"DESC"}"#));
}

#[tokio::test]
async fn list_rejects_zero_ids_but_allows_omitted_ids() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let types = client.crm_types();
    let query = ListParams::default();
    reply(
        &server,
        "list",
        json!({}),
        json!({"result":{"types":[{"id":16},{"entityTypeId":2024},{"title":"Sparse"}]}}),
    )
    .await;
    let page = types.list(&query).await.unwrap();
    let ids: Vec<_> = page
        .types
        .iter()
        .map(|row| (row.id, row.entity_type_id))
        .collect();
    assert_eq!(ids, [(Some(ID), None), (None, Some(KIND)), (None, None)]);

    for invalid in [
        json!({"id":0,"entityTypeId":2024}),
        json!({"id":16,"entityTypeId":"0"}),
    ] {
        reply(
            &server,
            "list",
            json!({}),
            json!({"result":{"types":[{"id":15,"entityTypeId":2022},invalid]}}),
        )
        .await;
        assert!(matches!(types.list(&query).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn empty_list_preserves_zero_and_missing_counts() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    for (start, expected, envelope, total) in [
        (
            None,
            json!({}),
            json!({"result":{"types":[]},"total":"0"}),
            Some(0),
        ),
        (
            Some(-1),
            json!({"start":-1}),
            json!({"result":{"types":[]}}),
            None,
        ),
    ] {
        reply(&server, "list", expected, envelope).await;
        let page = client
            .crm_types()
            .list(&ListParams {
                start,
                ..Default::default()
            })
            .await
            .unwrap();
        assert!(page.types.is_empty());
        assert_eq!((page.next, page.total), (None, total));
    }
}

#[tokio::test]
async fn lookups_distinguish_record_id_and_entity_type_and_preserve_raw_settings() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let types = client.crm_types();
    let raw = r#"{"id":16, "entityTypeId":"2024","title":"Delivery","createdBy":"5","daysBeforeClose":0,"isInitialized":"Y","future":9007199254740993}"#;
    Mock::given(method("POST"))
        .and(path(format!("{V1}crm.type.get.json")))
        .and(body_json(json!({"id":16})))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            format!(r#"{{"result":{{"type":{raw}}}}}"#),
            "application/json",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let settings = types.get(ID).await.unwrap();
    assert_eq!(settings.raw.get(), raw);
    assert_eq!(settings.id, Some(ID));
    assert_eq!(settings.entity_type_id, Some(KIND));
    assert_eq!(settings.created_by, Some(Id(5)));
    assert_eq!(settings.days_before_close, Some(0));
    assert_eq!(settings.is_initialized, Some(YesNo::Yes));

    reply(&server, "getByEntityTypeId", json!({"entityTypeId":2024}), json!({"result":{"type":{
        "id":"16","entityTypeId":2024,"code":null,
        "relations":{"parent":[{"entityTypeId":"2","isChildrenListEnabled":"N","isPredefined":"Y"}],"child":[]},
        "linkedUserFields":{"TASKS_TASK|UF_CRM_TASK":"N"}
    }}})).await;
    let found = types
        .get_by_entity_type_id(settings.entity_type_id.unwrap())
        .await
        .unwrap();
    assert_eq!(found.id, Some(ID));
    assert_eq!(found.code, None);
    let links = found.relations.unwrap();
    let parents = links.parent.unwrap();
    assert_eq!(parents[0].entity_type_id, Some(EntityTypeId::DEAL));
    assert_eq!(parents[0].is_children_list_enabled, Some(YesNo::No));
    assert_eq!(parents[0].is_predefined, Some(YesNo::Yes));
    assert!(links.child.unwrap().is_empty());
    assert_eq!(
        found.linked_user_fields.unwrap()["TASKS_TASK|UF_CRM_TASK"],
        YesNo::No
    );
}

#[tokio::test]
async fn fields_has_no_type_argument_and_keeps_boolean_metadata() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    reply(&server, "fields", json!({}), json!({"result":{"fields":{
        "entityTypeId":{"type":"integer","isRequired":true,"isReadOnly":false,"isImmutable":true,"upperName":"ENTITY_TYPE_ID"},
        "future":{"title":null,"isMultiple":false,"settings":{"limit":3}}
    }}})).await;
    let fields = client.crm_types().fields().await.unwrap();
    assert_eq!(
        fields["entityTypeId"].field_type.as_deref(),
        Some("integer")
    );
    assert_eq!(fields["entityTypeId"].is_read_only, Some(false));
    assert_eq!(fields["entityTypeId"].is_immutable, Some(true));
    assert!(fields["future"].title.is_none());
    assert_eq!(fields["future"].is_multiple, Some(false));
    assert!(fields["future"].raw.get().contains("limit"));
    reply(
        &server,
        "fields",
        json!({}),
        json!({"result":{"fields":{}}}),
    )
    .await;
    assert!(client.crm_types().fields().await.unwrap().is_empty());
}

#[tokio::test]
async fn writes_distinguish_settings_flags_link_strings_and_clear_operations() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let types = client.crm_types();
    let creation = TypeFields {
        entity_type_id: Some(KIND),
        is_automation_enabled: Some(YesNo::No),
        is_use_in_userfield_enabled: Some(YesNo::Yes),
        days_before_close: Some(0),
        linked_user_fields: Some(
            [("TASKS_TASK|UF_CRM_TASK".into(), LinkFlag(false))]
                .into_iter()
                .collect(),
        ),
        relations: Some(RelationsInput {
            parent: Some(vec![RelationInput {
                entity_type_id: EntityTypeId::DEAL,
                is_children_list_enabled: Some(LinkFlag(true)),
            }]),
            ..Default::default()
        }),
        extra: [("title".into(), json!("ignored"))].into_iter().collect(),
        ..TypeFields::new("Delivery")
    };
    reply(&server, "add", json!({"fields":{
        "title":"Delivery","entityTypeId":2024,"daysBeforeClose":0,"isAutomationEnabled":"N",
        "isUseInUserfieldEnabled":"Y","linkedUserFields":{"TASKS_TASK|UF_CRM_TASK":"false"},
        "relations":{"parent":[{"entityTypeId":2,"isChildrenListEnabled":"true"}]}
    }}), json!({"result":{"type":{"id":"16","entityTypeId":"2024","title":"Delivery","isInitialized":"N"}}})).await;
    let created = types.add(&creation).await.unwrap();
    assert_eq!(created.id, Some(ID));
    assert_eq!(created.is_initialized, Some(YesNo::No));

    let patch = TypeFields {
        code: Some(String::new()),
        is_documents_enabled: Some(YesNo::No),
        relations: Some(RelationsInput {
            child: Some(vec![]),
            ..Default::default()
        }),
        extra: [("daysBeforeClose".into(), Value::Null)]
            .into_iter()
            .collect(),
        ..Default::default()
    };
    reply(
        &server,
        "update",
        json!({"id":16,"fields":{
            "code":"","isDocumentsEnabled":"N","relations":{"child":[]},"daysBeforeClose":null
        }}),
        json!({"result":{"type":{"id":16,"title":"Saved","daysBeforeClose":null}}}),
    )
    .await;
    let updated = types.update(ID, &patch).await.unwrap();
    assert_eq!(updated.title.as_deref(), Some("Saved"));
    assert!(updated.days_before_close.is_none());
    reply(&server, "delete", json!({"id":16}), json!({"result":[]})).await;
    types.delete(ID).await.unwrap();
}

#[tokio::test]
async fn malformed_pages_schemas_and_records_are_not_successes() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let types = client.crm_types();
    for result in [
        json!([]),
        json!([[]]),
        json!({"items":[]}),
        json!({"types":null}),
        json!({"types":[null]}),
        json!({"types":[[]]}),
        json!({"types":[{"isClientEnabled":{"Y":null}}]}),
        json!({"types":[{"entityTypeId":"private-marker"}]}),
    ] {
        reply(&server, "list", json!({}), json!({"result":result})).await;
        let error = types.list(&ListParams::default()).await.unwrap_err();
        assert!(matches!(error, Error::Protocol(_)));
        assert!(!format!("{error:?}").contains("private-marker"));
    }
    for result in [
        json!({}),
        json!([{}]),
        json!({"fields":[]}),
        json!({"fields":{"title":false}}),
    ] {
        reply(&server, "fields", json!({}), json!({"result":result})).await;
        assert!(matches!(types.fields().await, Err(Error::Protocol(_))));
    }
    for result in [
        json!({"id":16}),
        json!([{"id":16}]),
        json!({"type":null}),
        json!({"type":[]}),
        json!({"type":{"id":17}}),
        json!({"type":{"id":16,"relations":[[],[]]}}),
        json!({"type":{"id":16,"relations":{"child":[[2,"Y","N"]]}}}),
    ] {
        reply(&server, "get", json!({"id":16}), json!({"result":result})).await;
        assert!(matches!(types.get(ID).await, Err(Error::Protocol(_))));
    }
    for settings in [json!({"id":16}), json!({"id":16,"entityTypeId":2026})] {
        reply(
            &server,
            "getByEntityTypeId",
            json!({"entityTypeId":2024}),
            json!({"result":{"type":settings}}),
        )
        .await;
        assert!(matches!(
            types.get_by_entity_type_id(KIND).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn invalid_identities_and_false_or_null_write_results_are_rejected() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let types = client.crm_types();
    let fields = TypeFields::new("Sample");
    for result in [
        json!({"id":16}),
        json!({"type":{"title":"Sample"}}),
        json!({"type":{"id":"0"}}),
        json!({"type":{"id":16,"entityTypeId":0}}),
    ] {
        reply(
            &server,
            "add",
            json!({"fields":{"title":"Sample"}}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(types.add(&fields).await, Err(Error::Protocol(_))));
    }
    for result in [
        json!(true),
        json!(false),
        json!({"type":{"id":17}}),
        json!({"type":null}),
    ] {
        reply(
            &server,
            "update",
            json!({"id":16,"fields":{"title":"Sample"}}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            types.update(ID, &fields).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        Value::Null,
        json!(false),
        json!(true),
        json!(""),
        json!({}),
        json!([0]),
    ] {
        reply(
            &server,
            "delete",
            json!({"id":16}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(types.delete(ID).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn creation_and_update_enforce_distinct_field_rules_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let types = client.crm_types();
    assert!(matches!(
        types.add(&TypeFields::default()).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        types.update(ID, &TypeFields::new(" ")).await,
        Err(Error::Params(_))
    ));
    let mut fields = TypeFields::new("Sample");
    fields.days_before_close = Some(366);
    assert!(matches!(types.add(&fields).await, Err(Error::Params(_))));
    fields.days_before_close = Some(365);
    for value in [127, 192, 1028, 1031] {
        fields.entity_type_id = Some(EntityTypeId::new(value));
        assert!(matches!(types.add(&fields).await, Err(Error::Params(_))));
    }
    fields.entity_type_id = Some(KIND);
    assert!(matches!(
        types.update(ID, &fields).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
    for value in [128, 191, 1030] {
        fields.entity_type_id = Some(EntityTypeId::new(value));
        reply(
            &server,
            "add",
            json!({"fields":{"title":"Sample","daysBeforeClose":365,"entityTypeId":value}}),
            json!({"result":{"type":{"id":16,"entityTypeId":value}}}),
        )
        .await;
        assert_eq!(
            types.add(&fields).await.unwrap().entity_type_id,
            fields.entity_type_id
        );
    }
}

const CALLS: [(&str, u32); 7] = [
    ("crm.type.list", 2),
    ("crm.type.get", 2),
    ("crm.type.getByEntityTypeId", 2),
    ("crm.type.fields", 2),
    ("crm.type.add", 1),
    ("crm.type.update", 1),
    ("crm.type.delete", 1),
];

async fn failures(client: &Client) -> [Error; 7] {
    let types = client.crm_types();
    let fields = TypeFields::new("Sample");
    [
        types.list(&ListParams::default()).await.unwrap_err(),
        types.get(ID).await.unwrap_err(),
        types.get_by_entity_type_id(KIND).await.unwrap_err(),
        types.fields().await.unwrap_err(),
        types.add(&fields).await.unwrap_err(),
        types.update(ID, &fields).await.unwrap_err(),
        types.delete(ID).await.unwrap_err(),
    ]
}

#[tokio::test]
async fn all_methods_reject_v3_before_http_or_field_validation() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (error, (name, _)) in failures(&client).await.into_iter().zip(CALLS) {
        assert!(matches!(error, Error::V3Unsupported(method) if method == name));
    }
    assert!(matches!(
        client.crm_types().add(&TypeFields::default()).await,
        Err(Error::V3Unsupported("crm.type.add"))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn only_reads_replay_a_bare_502() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    for (name, attempts) in CALLS {
        Mock::given(method("POST"))
            .and(path(format!("{V1}{name}.json")))
            .respond_with(ResponseTemplate::new(502))
            .expect(u64::from(attempts))
            .mount(&server)
            .await;
    }
    for (error, (name, attempts)) in failures(&client).await.into_iter().zip(CALLS) {
        let api = error.api().unwrap();
        assert_eq!(api.method, name);
        assert_eq!((api.http_status, api.attempt), (502, attempts));
    }
}

#[tokio::test]
async fn explicit_rate_limit_allows_retry_but_other_api_errors_do_not() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let types = client.crm_types();
    let fields = TypeFields::new("Sample");
    let body = json!({"fields":{"title":"Sample"}});
    Mock::given(path(format!("{V1}crm.type.add.json")))
        .and(body_json(body.clone()))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    reply(
        &server,
        "add",
        body,
        json!({"result":{"type":{"id":16,"entityTypeId":2024}}}),
    )
    .await;
    assert_eq!(types.add(&fields).await.unwrap().entity_type_id, Some(KIND));

    Mock::given(path(format!("{V1}crm.type.update.json")))
        .and(body_json(json!({"id":16,"fields":{"title":"Sample"}})))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error":"BX_ERROR","error_description":"private-marker"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let error = types.update(ID, &fields).await.unwrap_err();
    assert!(error.is_code("BX_ERROR"));
    assert!(!format!("{error:?}").contains("private-marker"));
}

#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::statuses::{
    AddFields, DeleteParams, EntityTypeId, Filter, ListParams, Order, Semantics, Sort, SortIndex,
    UpdateFields, YesNo,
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
    format!("/rest/1/test/crm.status.{action}.json")
}

async fn reply(server: &MockServer, action: &str, body: Value, envelope: Value) {
    Mock::given(method("POST"))
        .and(path(route(action)))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn rest_version_is_checked_before_validation_or_http() {
    let server = MockServer::start().await;
    let client = client(&server, true);
    let api = client.statuses();
    for (name, error) in [
        ("get", api.get(Id(0)).await.unwrap_err()),
        ("list", api.list(&ListParams::default()).await.unwrap_err()),
        (
            "add",
            api.add(&AddFields::new("", "", "")).await.unwrap_err(),
        ),
        (
            "update",
            api.update(Id(0), &UpdateFields::default())
                .await
                .unwrap_err(),
        ),
        ("delete", api.delete(Id(0)).await.unwrap_err()),
        ("fields", api.fields().await.unwrap_err()),
        ("entity.types", api.entity_types().await.unwrap_err()),
        ("entity.items", api.entity_items("").await.unwrap_err()),
    ] {
        assert!(matches!(error, Error::V3Unsupported(m) if m == format!("crm.status.{name}")));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_ids_and_missing_required_values_stop_locally() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.statuses();
    let duplicate = ListParams {
        order: Order(vec![Sort::desc("ID"), Sort::asc("ID")]),
        ..Default::default()
    };
    for error in [
        api.get(Id(0)).await.unwrap_err(),
        api.delete(DeleteParams::forced(Id(0))).await.unwrap_err(),
        api.update(Id(0), &UpdateFields::default())
            .await
            .unwrap_err(),
        api.entity_items(" ").await.unwrap_err(),
        api.add(&AddFields::new("", "A", "Entry"))
            .await
            .unwrap_err(),
        api.add(&AddFields::new("SOURCE", " ", "Entry"))
            .await
            .unwrap_err(),
        api.add(&AddFields::new("SOURCE", "A", ""))
            .await
            .unwrap_err(),
        api.list(&duplicate).await.unwrap_err(),
    ] {
        assert!(matches!(error, Error::Params(_)));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn get_distinguishes_numeric_id_symbolic_code_and_zero_category() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    reply(
        &server,
        "get",
        json!({"id":73}),
        json!({"result":{
            "ID":"73","ENTITY_ID":"DEAL_STAGE","STATUS_ID":"NEW","SORT":"0",
            "NAME":"Start","NAME_INIT":"","SYSTEM":"Y","SEMANTICS":null,
            "CATEGORY_ID":"0","COLOR":"#123456","UF_TEST":"private-marker"
        }}),
    )
    .await;
    let status = client.statuses().get(Id(73)).await.unwrap();
    assert_eq!(status.id, Some(Id(73)));
    assert_eq!(status.entity_id.as_deref(), Some("DEAL_STAGE"));
    assert_eq!(status.status_id.as_deref(), Some("NEW"));
    assert_eq!(status.category_id, Some(Id(0)));
    assert_eq!(status.system, Some(YesNo::Yes));
    assert_eq!(status.name_init.as_deref(), Some(""));
    assert_eq!(status.sort, Some(SortIndex(0)));
    assert!(status.extra.is_none() && status.semantics.is_none());
    assert!(status.raw.get().contains("private-marker"));
    assert!(!format!("{status:?}").contains("private-marker"));
}

#[tokio::test]
async fn list_keeps_sort_priority_string_filters_and_nested_display_fields() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let filter = Filter {
        entity_id: Some("DEAL_STAGE".into()),
        status_id: Some("NEW".into()),
        sort: Some("0".into()),
        semantics: Some(Semantics::InProgress),
        category_id: Some(Id(0)),
        ..Default::default()
    };
    let params = ListParams {
        order: Order(vec![Sort::asc("SORT"), Sort::desc("ID")]),
        filter: Some(filter),
    };
    reply(&server, "list", json!({
        "filter":{"ENTITY_ID":"DEAL_STAGE","SORT":"0","STATUS_ID":"NEW","SEMANTICS":"","CATEGORY_ID":0},
        "order":{"SORT":"ASC","ID":"DESC"}
    }), json!({"result":[{
        "ID":27,"CATEGORY_ID":null,"SORT":0,"SYSTEM":"N","SEMANTICS":"",
        "EXTRA":{"SEMANTICS":"process","COLOR":"#abcdef","other":true}
    }],"total":"1"})).await;
    let list = client.statuses().list(&params).await.unwrap();
    let requests = server.received_requests().await.unwrap();
    let body = std::str::from_utf8(&requests[0].body).unwrap();
    assert!(body.contains(r#""order":{"SORT":"ASC","ID":"DESC"}"#));
    assert_eq!(list.total, Some(1));
    let row = &list.statuses[0];
    assert_eq!(row.category_id, None);
    assert_eq!(row.sort, Some(SortIndex(0)));
    assert_eq!(row.system, Some(YesNo::No));
    assert_eq!(row.semantics.as_deref(), Some(""));
    let extra = row.extra.as_ref().unwrap();
    assert_eq!(extra.semantics.as_deref(), Some("process"));
    assert_eq!(extra.color.as_deref(), Some("#abcdef"));
    assert!(extra.raw.get().contains("other"));
}

#[tokio::test]
async fn dictionary_types_support_absent_metadata_object_and_empty_array() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    reply(&server,"entity.types",json!({}),json!({"result":[
        {"ID":"SOURCE","NAME":"Sources"},
        {"ID":"DEAL_STAGE","ENTITY_TYPE_ID":2,"CATEGORY_ID":0,
         "SEMANTIC_INFO":{"START_FIELD":"NEW","FINAL_SUCCESS_FIELD":"WON","FINAL_UNSUCCESS_FIELD":"LOSE","FINAL_SORT":0}},
        {"ID":"DYNAMIC_177_STAGE_7","CATEGORY_ID":"7","CATEGORY_SORT":0,"SEMANTIC_INFO":[],
         "IS_ENABLED":true,"IS_DEFAULT_CATEGORY":false,"PREFIX":"DT177_7"}
    ]})).await;
    let types = client.statuses().entity_types().await.unwrap();
    assert_eq!(types.len(), 3);
    assert_eq!(types[0].id.as_deref(), Some("SOURCE"));
    assert!(types[0].semantic_info.is_none());
    assert_eq!(types[1].entity_type_id, Some(EntityTypeId::DEAL));
    assert_eq!(types[1].category_id, Some(Id(0)));
    let info = types[1].semantic_info.as_ref().unwrap();
    assert_eq!(info.final_sort, Some(SortIndex(0)));
    assert_eq!(info.final_success_field.as_deref(), Some("WON"));
    assert_eq!(types[2].category_id, Some(Id(7)));
    assert_eq!(types[2].category_sort, Some(SortIndex(0)));
    assert_eq!(types[2].is_default_category, Some(false));
    assert_eq!(types[2].is_enabled, Some(true));
    assert_eq!(types[2].semantic_info.as_ref().unwrap().raw.get(), "[]");
}

#[tokio::test]
async fn entity_items_take_camel_case_entity_id_and_do_not_require_row_ids() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    reply(
        &server,
        "entity.items",
        json!({"entityId":"DEAL_STAGE_1"}),
        json!({"result":[
            {"STATUS_ID":"C1:NEW","NAME":"Start","SORT":10},
            {"STATUS_ID":"C1:WON","SORT":"90","NAME":null}
        ]}),
    )
    .await;
    let items = client
        .statuses()
        .entity_items("DEAL_STAGE_1")
        .await
        .unwrap();
    assert_eq!(items[0].status_id.as_deref(), Some("C1:NEW"));
    assert_eq!(items[0].sort, Some(SortIndex(10)));
    assert_eq!(items[1].sort, Some(SortIndex(90)));
    assert_eq!(items[1].name, None);
}

#[tokio::test]
async fn fields_are_a_direct_map_with_boolean_metadata() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    reply(
        &server,
        "fields",
        json!({}),
        json!({"result":{
            "ENTITY_ID":{"type":"string","isRequired":true,"isReadOnly":false,"isImmutable":true,
             "isMultiple":false,"title":"Dictionary","unknown":7}
        }}),
    )
    .await;
    let fields = client.statuses().fields().await.unwrap();
    let field = &fields["ENTITY_ID"];
    assert_eq!(field.field_type.as_deref(), Some("string"));
    assert_eq!(field.is_read_only, Some(false));
    assert_eq!(field.is_immutable, Some(true));
    assert!(field.is_dynamic.is_none() && field.raw.get().contains("unknown"));
}

#[tokio::test]
async fn empty_collections_and_absent_totals_are_distinct_from_zero() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.statuses();
    reply(
        &server,
        "list",
        json!({"filter":{"ENTITY_ID":"SOURCE"}}),
        json!({"result":[],"total":0}),
    )
    .await;
    let list = api.list(&ListParams::for_entity("SOURCE")).await.unwrap();
    assert!(list.statuses.is_empty());
    assert_eq!(list.total, Some(0));
    reply(
        &server,
        "list",
        json!({}),
        json!({"result":[{"ID":null,"NAME":null}]}),
    )
    .await;
    let list = api.list(&ListParams::default()).await.unwrap();
    assert!(list.total.is_none() && list.statuses[0].id.is_none());
    reply(&server, "fields", json!({}), json!({"result":{}})).await;
    assert!(api.fields().await.unwrap().is_empty());
    reply(&server, "entity.types", json!({}), json!({"result":[]})).await;
    assert!(api.entity_types().await.unwrap().is_empty());
    reply(
        &server,
        "entity.items",
        json!({"entityId":"SOURCE"}),
        json!({"result":[]}),
    )
    .await;
    assert!(api.entity_items("SOURCE").await.unwrap().is_empty());
}

#[tokio::test]
async fn writes_send_only_documented_fields_and_preserve_false() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.statuses();
    let add = AddFields {
        sort: Some(0),
        color: Some("#abcdef".into()),
        semantics: Some(Semantics::InProgress),
        ..AddFields::new("DEAL_STAGE_1", "REVIEW", "Review")
    };
    reply(
        &server,
        "add",
        json!({"fields":{
            "ENTITY_ID":"DEAL_STAGE_1","STATUS_ID":"REVIEW","NAME":"Review",
            "SORT":0,"COLOR":"#abcdef","SEMANTICS":""
        }}),
        json!({"result":42}),
    )
    .await;
    let id = api.add(&add).await.unwrap();
    assert_eq!(id, Id(42));
    let changes = UpdateFields {
        sort: Some(0),
        ..Default::default()
    };
    reply(
        &server,
        "update",
        json!({"id":42,"fields":{"SORT":0}}),
        json!({"result":false}),
    )
    .await;
    assert!(!api.update(id, &changes).await.unwrap());
    let changes = UpdateFields {
        name: Some("Checked".into()),
        color: Some("#aabbcc".into()),
        ..Default::default()
    };
    reply(
        &server,
        "update",
        json!({"id":42,"fields":{"NAME":"Checked","COLOR":"#aabbcc"}}),
        json!({"result":true}),
    )
    .await;
    assert!(api.update(id, &changes).await.unwrap());
    reply(&server, "delete", json!({"id":42}), json!({"result":false})).await;
    assert!(!api.delete(id).await.unwrap());
    reply(
        &server,
        "delete",
        json!({"id":43,"params":{"FORCED":"Y"}}),
        json!({"result":true}),
    )
    .await;
    assert!(api.delete(DeleteParams::forced(Id(43))).await.unwrap());
}

#[tokio::test]
async fn wrong_ids_and_malformed_reads_are_protocol_errors() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.statuses();
    for result in [
        Value::Null,
        json!({}),
        json!([]),
        json!({"ID":null}),
        json!({"ID":"0"}),
        json!({"ID":8}),
        json!({"ID":7,"SYSTEM":{"Y":null}}),
        json!({"ID":7,"SORT":false}),
    ] {
        reply(&server, "get", json!({"id":7}), json!({"result":result})).await;
        assert!(matches!(api.get(Id(7)).await, Err(Error::Protocol(_))));
    }
    for result in [
        Value::Null,
        json!({}),
        json!([null]),
        json!([[]]),
        json!(false),
    ] {
        for action in ["entity.types", "list"] {
            reply(&server, action, json!({}), json!({"result":result})).await;
        }
        reply(
            &server,
            "entity.items",
            json!({"entityId":"SOURCE"}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            api.list(&Default::default()).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(api.entity_types().await, Err(Error::Protocol(_))));
        assert!(matches!(
            api.entity_items("SOURCE").await,
            Err(Error::Protocol(_))
        ));
    }
    for row in [
        json!({"SORT":"1.5"}),
        json!({"ID":0}),
        json!({"EXTRA":[1]}),
        json!({"STATUS_ID":7}),
    ] {
        reply(&server, "list", json!({}), json!({"result":[row]})).await;
        assert!(matches!(
            api.list(&Default::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    for row in [
        json!({"SEMANTIC_INFO":[1]}),
        json!({"IS_ENABLED":"N"}),
        json!({"ID":7}),
    ] {
        reply(&server, "entity.types", json!({}), json!({"result":[row]})).await;
        assert!(matches!(api.entity_types().await, Err(Error::Protocol(_))));
    }
    for result in [
        Value::Null,
        json!([]),
        json!({"ID":null}),
        json!({"ID":{"isRequired":"Y"}}),
    ] {
        reply(&server, "fields", json!({}), json!({"result":result})).await;
        assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    }
}

fn add_body() -> Value {
    json!({"fields":{"ENTITY_ID":"SOURCE","STATUS_ID":"A","NAME":"Entry"}})
}

#[tokio::test]
async fn ambiguous_responses_do_not_confirm_or_replay_writes() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.statuses();
    let add = AddFields::new("SOURCE", "A", "Entry");
    let changes = UpdateFields {
        sort: Some(10),
        ..Default::default()
    };
    let mut expected = 0;
    for envelope in [
        json!({}),
        json!({"result":null}),
        json!({"result":0}),
        json!({"result":"0"}),
        json!({"result":false}),
        json!({"result":[]}),
        json!({"result":{"ID":9}}),
        json!({"result":9,"error":"QUERY_LIMIT_EXCEEDED"}),
    ] {
        reply(&server, "add", add_body(), envelope).await;
        assert!(matches!(api.add(&add).await, Err(Error::Protocol(_))));
        expected += 1;
    }
    for envelope in [
        json!({}),
        json!({"result":null}),
        json!({"result":1}),
        json!({"result":"true"}),
        json!({"result":[]}),
        json!({"result":{}}),
        json!({"result":true,"error":"QUERY_LIMIT_EXCEEDED"}),
    ] {
        reply(
            &server,
            "update",
            json!({"id":9,"fields":{"SORT":10}}),
            envelope.clone(),
        )
        .await;
        reply(&server, "delete", json!({"id":9}), envelope).await;
        assert!(matches!(
            api.update(Id(9), &changes).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(api.delete(Id(9)).await, Err(Error::Protocol(_))));
        expected += 2;
    }
    assert_eq!(server.received_requests().await.unwrap().len(), expected);
}

#[tokio::test]
async fn only_reads_retry_after_ambiguous_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.statuses();
    for (action, attempts) in [
        ("get", 2),
        ("list", 2),
        ("fields", 2),
        ("entity.types", 2),
        ("entity.items", 2),
        ("add", 1),
        ("update", 1),
        ("delete", 1),
    ] {
        Mock::given(method("POST"))
            .and(path(route(action)))
            .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
            .expect(attempts)
            .mount(&server)
            .await;
    }
    let fields = UpdateFields {
        name: Some("New".into()),
        ..Default::default()
    };
    for error in [
        api.get(Id(9)).await.unwrap_err(),
        api.list(&Default::default()).await.unwrap_err(),
        api.fields().await.unwrap_err(),
        api.entity_types().await.unwrap_err(),
        api.entity_items("SOURCE").await.unwrap_err(),
        api.add(&AddFields::new("SOURCE", "A", "Entry"))
            .await
            .unwrap_err(),
        api.update(Id(9), &fields).await.unwrap_err(),
        api.delete(Id(9)).await.unwrap_err(),
    ] {
        assert_eq!(error.api().unwrap().http_status, 502);
    }
}

#[tokio::test]
async fn explicit_rate_limit_retries_and_empty_error_codes_keep_the_description() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.statuses();
    Mock::given(path(route("add")))
        .and(body_json(add_body()))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    reply(&server, "add", add_body(), json!({"result":"91"})).await;
    assert_eq!(
        api.add(&AddFields::new("SOURCE", "A", "Entry"))
            .await
            .unwrap(),
        Id(91)
    );
    Mock::given(path(route("list")))
        .and(body_json(json!({})))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({"error":"","error_description":"Access denied."})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let error = api.list(&Default::default()).await.unwrap_err();
    let api_error = error.api().unwrap();
    assert_eq!(api_error.http_status, 400);
    assert!(api_error.code.is_empty());
    assert_eq!(api_error.description, "Access denied.");
    reply(
        &server,
        "get",
        json!({"id":91}),
        json!({"error":"Status is not found."}),
    )
    .await;
    assert!(api
        .get(Id(91))
        .await
        .unwrap_err()
        .is_code("Status is not found."));
}

#[tokio::test]
async fn repeated_field_names_cannot_hide_a_required_attribute() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path(route("fields")))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"result":{"NAME":{"isRequired":true},"NAME":{"isRequired":false}}}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let result = client(&server, false).statuses().fields().await;
    assert!(matches!(result, Err(Error::Protocol(_))));
}

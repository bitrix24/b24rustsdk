#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::categories::{CategoryFields, Filter, GetParams, ListParams, YesNo};
use bitrix24::typed::crm::items::EntityTypeId;
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V1: &str = "/rest/1/test/";
const V3: &str = "/rest/api/1/test/";
const DEAL: EntityTypeId = EntityTypeId::DEAL;
const SMART: EntityTypeId = EntityTypeId::new(1152);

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

fn route(action: &str) -> String {
    format!("{V1}crm.category.{action}.json")
}

async fn reply(server: &MockServer, action: &str, params: Value, envelope: Value) {
    Mock::given(method("POST"))
        .and(path(route(action)))
        .and(body_json(params))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn version_check_precedes_validation_and_http_for_every_method() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.categories();
    let fields = CategoryFields::default();
    for (err, method) in [
        (
            api.list(&ListParams::new(DEAL)).await.unwrap_err(),
            "crm.category.list",
        ),
        (
            api.get(&GetParams::new(DEAL, Id(0))).await.unwrap_err(),
            "crm.category.get",
        ),
        (api.fields(DEAL).await.unwrap_err(), "crm.category.fields"),
        (
            api.add(DEAL, &fields).await.unwrap_err(),
            "crm.category.add",
        ),
        (
            api.update(DEAL, Id(0), &fields).await.unwrap_err(),
            "crm.category.update",
        ),
        (
            api.delete(DEAL, Id(8)).await.unwrap_err(),
            "crm.category.delete",
        ),
    ] {
        assert!(matches!(err, Error::V3Unsupported(name) if name == method));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn list_preserves_zero_id_order_nullable_fields_and_top_level_total() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    reply(
        &server,
        "list",
        json!({"entityTypeId":2}),
        json!({
            "result":{"categories":[
                {"id":"7","entityTypeId":"2","name":"Sales","sort":0,"isDefault":"N",
                 "originId":"","originatorId":"external","custom":{"text":"private-marker"}},
                {"id":0,"name":"General","isDefault":"Y","originId":null}
            ]}, "total":"2"
        }),
    )
    .await;
    let list = client
        .categories()
        .list(&ListParams::new(DEAL))
        .await
        .unwrap();
    assert_eq!(list.total, Some(2));
    assert_eq!(list.categories.len(), 2);
    let first = &list.categories[0];
    assert_eq!(first.id, Some(Id(7)));
    assert_eq!(first.entity_type_id, Some(DEAL));
    assert_eq!(first.name.as_deref(), Some("Sales"));
    assert_eq!(first.sort, Some(0));
    assert_eq!(first.is_default, Some(YesNo::No));
    assert_eq!(first.origin_id.as_deref(), Some(""));
    assert_eq!(first.originator_id.as_deref(), Some("external"));
    assert_eq!(
        bitrix24::unwrap_key(&first.raw, "custom").unwrap().get(),
        r#"{"text":"private-marker"}"#
    );
    assert!(!format!("{list:?}").contains("private-marker"));
    let general = &list.categories[1];
    assert_eq!(general.id, Some(Id(0)));
    assert_eq!(general.is_default, Some(YesNo::Yes));
    assert!(general.origin_id.is_none() && general.entity_type_id.is_none());
}

#[tokio::test]
async fn code_filter_and_menu_use_distinct_shapes_and_preserve_false_and_zero() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let code = "CATALOG_CONTRACTOR_CONTACT";
    reply(
        &server,
        "list",
        json!({
            "entityTypeId":3,"filter":{"code":code},"isCategoryMenu":false
        }),
        json!({"result":{"categories":[{"id":4,"isSystem":"Y","code":code}]}}),
    )
    .await;
    let list = client
        .categories()
        .list(&ListParams {
            filter: Some(Filter { code: code.into() }),
            is_category_menu: Some(false),
            ..ListParams::new(EntityTypeId::CONTACT)
        })
        .await
        .unwrap();
    assert_eq!(list.total, None);
    assert_eq!(list.categories[0].code.as_deref(), Some(code));
    assert_eq!(list.categories[0].is_system, Some(YesNo::Yes));
    assert_eq!(list.categories[0].counter, None);

    reply(
        &server,
        "list",
        json!({"entityTypeId":1152,"isCategoryMenu":true}),
        json!({"result":{"categories":[{"id":3,"counter":0},{"id":6,"counter":12}]}, "total":2}),
    )
    .await;
    let menu = client
        .categories()
        .list(&ListParams {
            is_category_menu: Some(true),
            ..ListParams::new(SMART)
        })
        .await
        .unwrap();
    assert_eq!(menu.categories[0].counter, Some(0));
    assert_eq!(menu.categories[1].counter, Some(12));
    assert_eq!(menu.categories[0].is_system, None);
}

#[tokio::test]
async fn empty_list_and_empty_metadata_are_valid_with_their_own_wrappers() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.categories();
    reply(
        &server,
        "list",
        json!({"entityTypeId":2}),
        json!({"result":{"categories":[]},"total":0}),
    )
    .await;
    let result = api.list(&ListParams::new(DEAL)).await.unwrap();
    assert!(result.categories.is_empty());
    assert_eq!(result.total, Some(0));
    reply(
        &server,
        "fields",
        json!({"entityTypeId":2}),
        json!({"result":{"fields":{}}}),
    )
    .await;
    assert!(api.fields(DEAL).await.unwrap().is_empty());
}

#[tokio::test]
async fn get_accepts_general_pipeline_and_fields_keep_booleans_and_raw_settings() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.categories();
    reply(
        &server,
        "get",
        json!({"entityTypeId":2,"id":0}),
        json!({"result":{"category":{"id":"0","name":"General","entityTypeId":2,"isDefault":"Y"}}}),
    )
    .await;
    let general = api.get(&GetParams::new(DEAL, Id(0))).await.unwrap();
    assert_eq!(general.id, Some(Id(0)));
    assert!(general.origin_id.is_none() && general.originator_id.is_none());

    reply(
        &server,
        "fields",
        json!({"entityTypeId":2}),
        json!({"result":{"fields":{
            "isDefault":{"type":"boolean","isRequired":false,"isReadOnly":true,"isImmutable":false,
                "isMultiple":false,"isDynamic":false,"title":"Default","upperName":"IS_DEFAULT"},
            "extra":{"title":null,"settings":{"key":"private-marker"}}
        }}}),
    )
    .await;
    let fields = api.fields(DEAL).await.unwrap();
    let flag = &fields["isDefault"];
    assert_eq!(flag.field_type.as_deref(), Some("boolean"));
    assert_eq!(flag.is_required, Some(false));
    assert_eq!(flag.is_read_only, Some(true));
    assert_eq!(flag.upper_name.as_deref(), Some("IS_DEFAULT"));
    assert_eq!(fields["extra"].title, None);
    assert_eq!(fields["extra"].is_dynamic, None);
    assert!(fields["extra"].raw.get().contains("private-marker"));
    assert!(!format!("{fields:?}").contains("private-marker"));
}

#[tokio::test]
async fn writes_keep_partial_fields_and_only_null_confirms_delete() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.categories();
    reply(&server,"add",json!({"entityTypeId":1152,"fields":{"name":"Delivery","isDefault":false,"sort":0}}),
        json!({"result":{"category":{"id":"42","entityTypeId":1152,"name":"Delivery","isDefault":"N"}}})).await;
    let created = api
        .add(
            SMART,
            &CategoryFields {
                sort: Some(0),
                is_default: Some(false),
                extra: [("name".into(), json!("ignored"))].into_iter().collect(),
                ..CategoryFields::new("Delivery")
            },
        )
        .await
        .unwrap();
    assert_eq!(created.id, Some(Id(42)));
    assert_eq!(created.is_default, Some(YesNo::No));

    reply(
        &server,
        "update",
        json!({"entityTypeId":1152,"id":42,"fields":{"isDefault":true}}),
        json!({"result":{"category":{"id":42,"isDefault":"Y"}}}),
    )
    .await;
    let updated = api
        .update(
            SMART,
            Id(42),
            &CategoryFields {
                is_default: Some(true),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(updated.is_default, Some(YesNo::Yes));

    reply(
        &server,
        "update",
        json!({"entityTypeId":2,"id":0,"fields":{"sort":0}}),
        json!({"result":{"category":{"id":0,"sort":0}}}),
    )
    .await;
    let general = api
        .update(
            DEAL,
            Id(0),
            &CategoryFields {
                sort: Some(0),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(general.id, Some(Id(0)));

    reply(
        &server,
        "update",
        json!({"entityTypeId":2,"id":7,"fields":{"originId":"","originatorId":null}}),
        json!({"result":{"category":{"id":7,"originId":"","originatorId":null}}}),
    )
    .await;
    let row = api
        .update(
            DEAL,
            Id(7),
            &CategoryFields {
                origin_id: Some(String::new()),
                extra: [("originatorId".into(), Value::Null)].into_iter().collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert_eq!(row.origin_id.as_deref(), Some(""));
    assert_eq!(row.originator_id, None);

    reply(
        &server,
        "delete",
        json!({"entityTypeId":2,"id":7}),
        json!({"result":null}),
    )
    .await;
    api.delete(DEAL, Id(7)).await.unwrap();
}

#[tokio::test]
async fn creation_validates_the_effective_name_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.categories();
    for invalid in [
        CategoryFields::default(),
        CategoryFields::new(""),
        CategoryFields::new(" \t "),
        CategoryFields::new("Ж".repeat(256)),
        CategoryFields {
            extra: [("name".into(), Value::Null)].into_iter().collect(),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            api.add(DEAL, &invalid).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
    let name = "Ж".repeat(255);
    reply(
        &server,
        "add",
        json!({"entityTypeId":2,"fields":{"name":name}}),
        json!({"result":{"category":{"id":8}}}),
    )
    .await;
    assert_eq!(
        api.add(DEAL, &CategoryFields::new(name)).await.unwrap().id,
        Some(Id(8))
    );
}

#[tokio::test]
async fn malformed_lists_and_schemas_never_become_empty_results() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.categories();
    let body = json!({"entityTypeId":2});
    for result in [
        Value::Null,
        json!(false),
        json!({}),
        json!([[]]),
        json!({"categories":null}),
        json!({"categories":[null]}),
        json!({"categories":[[]]}),
        json!({"categories":[{"id":1},{"entityTypeId":3}]}),
        json!({"categories":[{"isDefault":{"Y":null}}]}),
        json!({"categories":[{"isSystem":"private-marker"}]}),
    ] {
        reply(&server, "list", body.clone(), json!({"result":result})).await;
        let err = api.list(&ListParams::new(DEAL)).await.unwrap_err();
        assert!(matches!(err, Error::Protocol(_)));
        assert!(!format!("{err:?}").contains("private-marker"));
    }
    for result in [
        json!([{}]),
        json!({"fields":null}),
        json!({"fields":[]}),
        json!({"fields":{"id":false}}),
        json!({"fields":{"name":{"isReadOnly":"N"}}}),
    ] {
        reply(&server, "fields", body.clone(), json!({"result":result})).await;
        assert!(matches!(api.fields(DEAL).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn single_results_must_match_the_request_and_creation_needs_a_new_id() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.categories();
    let fields = CategoryFields::new("Example");
    for result in [
        json!([{"id":7}]),
        json!({"item":{"id":7}}),
        json!({"category":null}),
        json!({"category":[]}),
        json!({"category":{"name":"Missing ID"}}),
        json!({"category":{"id":7,"entityTypeId":4}}),
        json!({"category":{"id":8}}),
    ] {
        reply(
            &server,
            "get",
            json!({"entityTypeId":2,"id":7}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            api.get(&GetParams::new(DEAL, Id(7))).await,
            Err(Error::Protocol(_))
        ));
        reply(
            &server,
            "update",
            json!({"entityTypeId":2,"id":7,"fields":{"name":"Example"}}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            api.update(DEAL, Id(7), &fields).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        Value::Null,
        json!(false),
        json!({"category":{}}),
        json!({"category":{"id":"0"}}),
        json!({"category":{"id":1,"entityTypeId":3}}),
    ] {
        reply(
            &server,
            "add",
            json!({"entityTypeId":2,"fields":{"name":"Example"}}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            api.add(DEAL, &fields).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn missing_and_other_empty_values_do_not_confirm_deletion() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    for envelope in [
        json!({}),
        json!({"result":[]}),
        json!({"result":{}}),
        json!({"result":""}),
        json!({"result":false}),
        json!({"result":true}),
        json!({"result":0}),
        json!({"result":null,"error":"QUERY_LIMIT_EXCEEDED"}),
    ] {
        reply(
            &server,
            "delete",
            json!({"entityTypeId":2,"id":7}),
            envelope,
        )
        .await;
        assert!(matches!(
            client.categories().delete(DEAL, Id(7)).await,
            Err(Error::Protocol(_))
        ));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 8);
}

#[tokio::test]
async fn delete_preserves_zero_and_empty_error_codes_and_descriptions_without_retry() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    for (id, code, description) in [
        (7, "0", "В воронке есть сделки"),
        (0, "", "Нельзя удалить общую воронку"),
    ] {
        Mock::given(method("POST"))
            .and(path(route("delete")))
            .and(body_json(json!({"entityTypeId":2,"id":id})))
            .respond_with(ResponseTemplate::new(400).set_body_json(json!({
                "error": code,
                "error_description": description
            })))
            .expect(1)
            .mount(&server)
            .await;

        let err = client.categories().delete(DEAL, Id(id)).await.unwrap_err();
        let api = err.api().unwrap();
        assert_eq!((api.http_status, api.attempt), (400, 1));
        assert_eq!(api.code, code);
        assert_eq!(api.description, description);
    }
}

#[tokio::test]
async fn add_default_contact_category_preserves_error_160_without_retry() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let description = "Internal server error.";
    Mock::given(method("POST"))
        .and(path(route("add")))
        .and(body_json(json!({
            "entityTypeId":3,"fields":{"name":"Example","isDefault":true}
        })))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": "160",
            "error_description": description
        })))
        .expect(1)
        .mount(&server)
        .await;

    let fields = CategoryFields {
        is_default: Some(true),
        ..CategoryFields::new("Example")
    };
    let err = client
        .categories()
        .add(EntityTypeId::CONTACT, &fields)
        .await
        .unwrap_err();
    let api = err.api().unwrap();
    assert_eq!((api.http_status, api.attempt), (400, 1));
    assert_eq!(api.code, "160");
    assert_eq!(api.description, description);
}

#[tokio::test]
async fn only_reads_retry_a_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.categories();
    for (name, attempts) in [
        ("list", 2),
        ("get", 2),
        ("fields", 2),
        ("add", 1),
        ("update", 1),
        ("delete", 1),
    ] {
        Mock::given(method("POST"))
            .and(path(route(name)))
            .respond_with(ResponseTemplate::new(502))
            .expect(attempts)
            .mount(&server)
            .await;
    }
    let fields = CategoryFields::new("Example");
    for err in [
        api.list(&ListParams::new(DEAL)).await.unwrap_err(),
        api.get(&GetParams::new(DEAL, Id(0))).await.unwrap_err(),
        api.fields(DEAL).await.unwrap_err(),
        api.add(DEAL, &fields).await.unwrap_err(),
        api.update(DEAL, Id(7), &fields).await.unwrap_err(),
        api.delete(DEAL, Id(7)).await.unwrap_err(),
    ] {
        assert_eq!(err.api().unwrap().http_status, 502);
    }
}

#[tokio::test]
async fn explicit_limit_allows_retry_and_other_errors_propagate() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let params = json!({"entityTypeId":2,"fields":{"name":"Example"}});
    Mock::given(method("POST"))
        .and(path(route("add")))
        .and(body_json(params.clone()))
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
        params,
        json!({"result":{"category":{"id":8}}}),
    )
    .await;
    let api = client.categories();
    let row = api
        .add(DEAL, &CategoryFields::new("Example"))
        .await
        .unwrap();
    assert_eq!(row.id, Some(Id(8)));
    Mock::given(method("POST"))
        .and(path(route("delete")))
        .and(body_json(json!({"entityTypeId":2,"id":8})))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error":"ACCESS_DENIED"})))
        .expect(1)
        .mount(&server)
        .await;
    assert!(api
        .delete(DEAL, Id(8))
        .await
        .unwrap_err()
        .is_code("ACCESS_DENIED"));
}

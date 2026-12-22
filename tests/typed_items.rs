#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::items::{
    EntityTypeId, GetParams, ItemFields, ListParams, Order, Sort, YesNo,
};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V1: &str = "/rest/1/test/";
const V3: &str = "/rest/api/1/test/";
const DEAL: EntityTypeId = EntityTypeId::DEAL;
const SMART: EntityTypeId = EntityTypeId::new(1268);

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

async fn expect(server: &MockServer, action: &str, body: Value, envelope: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{V1}crm.item.{action}.json")))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[test]
fn yes_no_accepts_only_exact_y_and_n_strings() {
    for (value, flag) in [("Y", YesNo::Yes), ("N", YesNo::No)] {
        assert_eq!(serde_json::from_value::<YesNo>(json!(value)).unwrap(), flag);
        assert_eq!(json!(flag), json!(value));
    }
    let item: bitrix24::typed::crm::items::Item =
        serde_json::from_str(r#"{"opened":null}"#).unwrap();
    assert_eq!(item.opened, None);

    for invalid in [
        json!({"Y":null}),
        json!({"N":null}),
        json!(["Y"]),
        json!(true),
        json!(false),
        json!(0),
        json!(1),
        Value::Null,
        json!("y"),
        json!("n"),
        json!("Y "),
        json!(""),
    ] {
        assert!(serde_json::from_value::<YesNo>(invalid).is_err());
    }
}

#[tokio::test]
async fn get_preserves_the_original_item_and_decodes_v1_fields() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let raw = r#"{"id":"8", "entityTypeId":"1268","title":null,"categoryId":0,"stageId":"DT1268_1:NEW","opened":"Y","assignedById":"7","contactIds":[4,"5"],"opportunity":12.50,"UF_CRM_1":{"value":"marker"}}"#;
    Mock::given(method("POST"))
        .and(path(format!("{V1}crm.item.get.json")))
        .and(body_json(
            json!({"entityTypeId":1268,"id":8,"useOriginalUfNames":"Y"}),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            format!(r#"{{"result":{{"item":{raw}}}}}"#),
            "application/json",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let item = client
        .items()
        .use_original_uf_names(YesNo::Yes)
        .get(&GetParams::new(SMART, Id(8)))
        .await
        .unwrap();
    assert_eq!(item.raw.get(), raw);
    assert_eq!(item.id, Some(Id(8)));
    assert_eq!(item.entity_type_id, Some(SMART));
    assert_eq!(item.category_id, Some(Id(0)));
    assert_eq!(item.stage_id.as_deref(), Some("DT1268_1:NEW"));
    assert_eq!(item.opened, Some(YesNo::Yes));
    assert_eq!(item.assigned_by_id, Some(Id(7)));
    assert_eq!(item.contact_ids, Some(vec![Id(4), Id(5)]));
    assert_eq!(item.opportunity, Some(12.5));
    assert!(item.title.is_none() && item.created_time.is_none());
    assert!(!format!("{item:?}").contains("marker"));
}

#[tokio::test]
async fn list_keeps_sort_priority_on_the_wire_and_reads_top_level_paging() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let items = client.items().use_original_uf_names(YesNo::No);
    let mut params = ListParams {
        select: Some(vec!["title".into(), "ufCrm1".into()]),
        filter: Some(
            [
                (">id".into(), json!(4)),
                ("@stageId".into(), json!(["NEW", "WON"])),
            ]
            .into_iter()
            .collect(),
        ),
        order: Order(vec![Sort::desc("title"), Sort::asc("id")]),
        start: Some(50),
        ..ListParams::new(DEAL)
    };
    expect(&server, "list", json!({
        "entityTypeId":2, "select":["title","ufCrm1"], "filter":{">id":4,"@stageId":["NEW","WON"]},
        "order":{"title":"DESC","id":"ASC"}, "start":50, "useOriginalUfNames":"N"
    }), json!({
        "result":{"items":[{"title":"Z","ufCrm1":[1,2]},{"title":"A"}]},
        "next":"100", "total":102
    })).await;
    let page = items.list(&params).await.unwrap();
    assert_eq!((page.next, page.total), (Some(100), Some(102)));
    assert_eq!(page.items.len(), 2);
    assert_eq!(page.items[0].title.as_deref(), Some("Z"));
    assert_eq!(page.items[1].title.as_deref(), Some("A"));
    assert!(page.items[0].id.is_none());
    assert_eq!(
        bitrix24::unwrap_key(&page.items[0].raw, "ufCrm1")
            .unwrap()
            .get(),
        "[1,2]"
    );

    params.order.0.push(Sort::desc("id"));
    assert!(matches!(items.list(&params).await, Err(Error::Params(_))));
    let sent = server.received_requests().await.unwrap();
    assert_eq!(sent.len(), 1);
    // JSON equality alone cannot detect a reordering of these sort keys.
    let body = std::str::from_utf8(&sent[0].body).unwrap();
    assert!(body.contains(r#""order":{"title":"DESC","id":"ASC"}"#));
}

#[tokio::test]
async fn empty_pages_distinguish_zero_from_absent_metadata() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let mut params = ListParams::new(SMART);
    expect(
        &server,
        "list",
        json!({"entityTypeId":1268}),
        json!({"result":{"items":[]}, "total":"0"}),
    )
    .await;
    let page = client.items().list(&params).await.unwrap();
    assert!(page.items.is_empty());
    assert_eq!((page.next, page.total), (None, Some(0)));

    params.start = Some(-1);
    params.select = Some(vec![]);
    expect(
        &server,
        "list",
        json!({"entityTypeId":1268,"start":-1,"select":[]}),
        json!({"result":{"items":[]}}),
    )
    .await;
    let page = client.items().list(&params).await.unwrap();
    assert!(page.items.is_empty());
    assert_eq!((page.next, page.total), (None, None));
}

#[tokio::test]
async fn writes_use_v1_keys_and_return_saved_records_or_an_empty_array() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let items = client.items().use_original_uf_names(YesNo::Yes);
    let fields = ItemFields {
        title: Some("Sample".into()),
        category_id: Some(Id(0)),
        assigned_by_id: Some(Id(7)),
        opened: Some(YesNo::No),
        opportunity: Some(0.0),
        extra: [
            ("title".into(), json!("ignored")),
            ("UF_CRM_1".into(), json!(9007199254740993u64)),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    expect(
        &server,
        "add",
        json!({
            "entityTypeId":2,"useOriginalUfNames":"Y",
            "fields":{"title":"Sample","categoryId":0,"assignedById":7,"opened":"N",
                "opportunity":0.0,"UF_CRM_1":9007199254740993u64}
        }),
        json!({"result":{"item":{"id":"42","title":"Saved","opened":"N","entityTypeId":2}}}),
    )
    .await;
    let created = items.add(DEAL, &fields).await.unwrap();
    assert_eq!(created.id, Some(Id(42)));
    assert_eq!(created.title.as_deref(), Some("Saved"));
    assert_eq!(created.opened, Some(YesNo::No));

    let changes = ItemFields {
        title: Some(String::new()),
        contact_ids: Some(vec![]),
        extra: [("UF_CRM_1".into(), Value::Null)].into_iter().collect(),
        ..Default::default()
    };
    expect(
        &server,
        "update",
        json!({
            "entityTypeId":2,"id":42,"useOriginalUfNames":"Y",
            "fields":{"title":"","contactIds":[],"UF_CRM_1":null}
        }),
        json!({"result":{"item":{"id":42,"UF_CRM_1":null,"updatedTime":"2026-01-01T00:00:00Z"}}}),
    )
    .await;
    let updated = items.update(DEAL, Id(42), &changes).await.unwrap();
    assert_eq!(
        updated.updated_time.as_deref(),
        Some("2026-01-01T00:00:00Z")
    );
    assert_eq!(
        bitrix24::unwrap_key(&updated.raw, "UF_CRM_1")
            .unwrap()
            .get(),
        "null"
    );

    expect(
        &server,
        "delete",
        json!({"entityTypeId":2,"id":42}),
        json!({"result":[]}),
    )
    .await;
    items.delete(DEAL, Id(42)).await.unwrap();
}

#[tokio::test]
async fn fields_returns_descriptions_by_name_including_custom_settings() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    expect(
        &server,
        "fields",
        json!({"entityTypeId":1268,"useOriginalUfNames":"Y"}),
        json!({"result":{"fields":{
            "id":{"type":"integer","isReadOnly":true,"upperName":"ID"},
            "UF_CRM_1":{"type":"string","title":"Custom","isMultiple":false,
                "settings":{"size":20}}
        }}}),
    )
    .await;
    let fields = client
        .items()
        .use_original_uf_names(YesNo::Yes)
        .fields(SMART)
        .await
        .unwrap();
    assert_eq!(fields["id"].is_read_only, Some(true));
    assert_eq!(fields["id"].upper_name.as_deref(), Some("ID"));
    let custom = &fields["UF_CRM_1"];
    assert_eq!(custom.field_type.as_deref(), Some("string"));
    assert_eq!(custom.is_multiple, Some(false));
    assert_eq!(custom.is_required, None);
    assert_eq!(
        bitrix24::unwrap_key(&custom.raw, "settings").unwrap().get(),
        r#"{"size":20}"#
    );
}

#[tokio::test]
async fn every_method_rejects_v3_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let items = client.items();
    let fields = ItemFields::default();

    for (error, name) in [
        (
            items.get(&GetParams::new(DEAL, Id(1))).await.unwrap_err(),
            "crm.item.get",
        ),
        (
            items.list(&ListParams::new(DEAL)).await.unwrap_err(),
            "crm.item.list",
        ),
        (items.fields(DEAL).await.unwrap_err(), "crm.item.fields"),
        (items.add(DEAL, &fields).await.unwrap_err(), "crm.item.add"),
        (
            items.update(DEAL, Id(1), &fields).await.unwrap_err(),
            "crm.item.update",
        ),
        (
            items.delete(DEAL, Id(1)).await.unwrap_err(),
            "crm.item.delete",
        ),
    ] {
        assert!(matches!(error, Error::V3Unsupported(method) if method == name));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn non_finite_opportunity_cannot_clear_a_field() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let fields = ItemFields {
        opportunity: Some(f64::NAN),
        ..Default::default()
    };
    assert!(matches!(
        client.items().add(DEAL, &fields).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        client.items().update(DEAL, Id(1), &fields).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn malformed_wrappers_and_rows_are_not_empty_results() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let items = client.items();
    let body = json!({"entityTypeId":2});
    for result in [
        json!({}),
        json!([]),
        json!([[]]),
        json!({"items":null}),
        json!({"items":{}}),
        json!({"items":[null]}),
        json!({"items":[[]]}),
        json!({"items":[{"opened":{"N":null}}]}),
        json!({"items":[{"entityTypeId":2},{"entityTypeId":"4"}]}),
        json!({"items":[{"id":"invalid-marker"}]}),
    ] {
        expect(&server, "list", body.clone(), json!({"result":result})).await;
        let error = items.list(&ListParams::new(DEAL)).await.unwrap_err();
        assert!(matches!(error, Error::Protocol(_)));
        assert!(!format!("{error:?}").contains("invalid-marker"));
    }
    for result in [
        json!({"id":1}),
        json!([{"id":1}]),
        json!({"item":null}),
        json!({"item":[1]}),
        json!({"item":{"id":1,"opened":{"Y":null}}}),
        json!({"item":{"id":1,"entityTypeId":4}}),
        json!({"item":{"id":2}}),
    ] {
        expect(
            &server,
            "get",
            json!({"entityTypeId":2,"id":1}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            items.get(&GetParams::new(DEAL, Id(1))).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!({}),
        json!([{}]),
        json!({"fields":[]}),
        json!({"fields":{"id":false}}),
        json!({"fields":{"id":{"isReadOnly":"Y"}}}),
    ] {
        expect(&server, "fields", body.clone(), json!({"result":result})).await;
        assert!(matches!(items.fields(DEAL).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn wrong_write_results_never_report_success() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let items = client.items();
    let fields = ItemFields::default();
    for result in [
        json!({"id":42}),
        json!({"item":{"id":"0"}}),
        json!({"item":{"title":"x"}}),
    ] {
        expect(
            &server,
            "add",
            json!({"entityTypeId":2,"fields":{}}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            items.add(DEAL, &fields).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!(true),
        json!({"result":true}),
        json!({"item":{}}),
        json!({"item":{"id":43}}),
    ] {
        expect(
            &server,
            "update",
            json!({"entityTypeId":2,"id":42,"fields":{}}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            items.update(DEAL, Id(42), &fields).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!(true),
        json!(false),
        json!(null),
        json!(""),
        json!({}),
        json!([1]),
    ] {
        expect(
            &server,
            "delete",
            json!({"entityTypeId":2,"id":42}),
            json!({"result":result}),
        )
        .await;
        assert!(matches!(
            items.delete(DEAL, Id(42)).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn only_reads_are_retried_on_a_gateway_502() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let items = client.items();
    let fields = ItemFields::default();

    for (action, attempts) in [
        ("get", 2),
        ("list", 2),
        ("fields", 2),
        ("add", 1),
        ("update", 1),
        ("delete", 1),
    ] {
        Mock::given(method("POST"))
            .and(path(format!("{V1}crm.item.{action}.json")))
            .respond_with(ResponseTemplate::new(502))
            .expect(attempts)
            .mount(&server)
            .await;
    }
    for error in [
        items.get(&GetParams::new(DEAL, Id(42))).await.unwrap_err(),
        items.list(&ListParams::new(DEAL)).await.unwrap_err(),
        items.fields(DEAL).await.unwrap_err(),
        items.add(DEAL, &fields).await.unwrap_err(),
        items.update(DEAL, Id(42), &fields).await.unwrap_err(),
        items.delete(DEAL, Id(42)).await.unwrap_err(),
    ] {
        assert_eq!(error.api().unwrap().http_status, 502);
    }
}

#[tokio::test]
async fn explicit_rate_limit_keeps_safe_retries_and_other_api_errors_propagate() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    Mock::given(path(format!("{V1}crm.item.add.json")))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    expect(
        &server,
        "add",
        json!({"entityTypeId":2,"fields":{}}),
        json!({"result":{"item":{"id":42}}}),
    )
    .await;
    let saved = client
        .items()
        .add(DEAL, &ItemFields::default())
        .await
        .unwrap();
    assert_eq!(saved.id, Some(Id(42)));

    expect(
        &server,
        "get",
        json!({"entityTypeId":2,"id":42}),
        json!({"error":"NOT_FOUND"}),
    )
    .await;
    let err = client
        .items()
        .get(&GetParams::new(DEAL, Id(42)))
        .await
        .unwrap_err();
    assert!(err.is_code("NOT_FOUND"));
}

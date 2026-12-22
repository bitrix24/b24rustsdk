#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::requisite_links::{
    EntityTypeId, GetResult, LinkFields, LinkKey, ListParams, Order, Sort, LEGACY_INVOICE,
};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn client(server: &MockServer, v3: bool) -> Client {
    let prefix = if v3 { "rest/api" } else { "rest" };
    Client::builder(format!("{}/{prefix}/1/test/", server.uri()))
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

async fn expect(server: &MockServer, op: &str, body: Value, reply: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(format!("/rest/1/test/crm.requisite.link.{op}.json")))
        .and(body_json(body))
        .respond_with(reply)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn ok(server: &MockServer, op: &str, body: Value, result: Value) {
    expect(
        server,
        op,
        body,
        ResponseTemplate::new(200).set_body_json(json!({"result":result})),
    )
    .await;
}

fn key() -> LinkKey {
    LinkKey::new(EntityTypeId::SMART_INVOICE, Id(315))
}

fn request() -> Value {
    json!({"entityTypeId":31,"entityId":315})
}

fn row() -> Value {
    json!({"ENTITY_TYPE_ID":31,"ENTITY_ID":"315","REQUISITE_ID":"60",
        "BANK_DETAIL_ID":24,"MC_REQUISITE_ID":"2","MC_BANK_DETAIL_ID":"0"})
}

fn reset() -> Value {
    json!({"fields":{"ENTITY_TYPE_ID":31,"ENTITY_ID":315,"REQUISITE_ID":0,
        "BANK_DETAIL_ID":0,"MC_REQUISITE_ID":0,"MC_BANK_DETAIL_ID":0}})
}

fn filter(data: Value) -> ListParams {
    ListParams {
        filter: Some(data.as_object().unwrap().clone()),
        ..Default::default()
    }
}

#[tokio::test]
async fn version_precedes_input_validation_without_http() {
    let server = MockServer::start().await;
    let client = client(&server, true);
    let api = client.requisite_links();
    let bad = LinkKey::new(EntityTypeId::LEAD, Id(0));
    for (name, err) in [
        ("fields", api.fields().await.unwrap_err()),
        ("get", api.get(bad).await.unwrap_err()),
        (
            "list",
            api.list(&filter(json!({"INVALID":0}))).await.unwrap_err(),
        ),
        (
            "register",
            api.register(bad, &LinkFields::default()).await.unwrap_err(),
        ),
        ("unregister", api.unregister(bad).await.unwrap_err()),
    ] {
        assert!(
            matches!(err, Error::V3Unsupported(m) if m == format!("crm.requisite.link.{name}"))
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_keys_and_both_orphan_banks_stop_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    for (kind, id) in [
        (0, 1),
        (2, 0),
        (1, 1),
        (3, 1),
        (4, 1),
        (8, 1),
        (127, 1),
        (192, 1),
        (1028, 1),
        (1031, 1),
    ] {
        let bad = LinkKey::new(EntityTypeId::new(kind), Id(id));
        assert!(matches!(ListParams::for_key(bad), Err(Error::Params(_))));
        assert!(matches!(api.get(bad).await, Err(Error::Params(_))));
        assert!(matches!(
            api.register(bad, &Default::default()).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(api.unregister(bad).await, Err(Error::Params(_))));
    }
    for fields in [
        LinkFields {
            bank_detail_id: Id(8),
            mc_requisite_id: Id(7),
            ..Default::default()
        },
        LinkFields {
            mc_bank_detail_id: Id(8),
            requisite_id: Id(7),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            api.register(key(), &fields).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn direct_field_map_preserves_false_and_raw_but_rejects_duplicates_and_wrappers() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    ok(
        &server,
        "fields",
        json!({}),
        json!({"ENTITY_ID":{
            "type":"integer","isRequired":true,"isReadOnly":false,"title":"private-marker","extra":7
        }}),
    )
    .await;
    let fields = api.fields().await.unwrap();
    let field = &fields["ENTITY_ID"];
    assert_eq!(field.field_type.as_deref(), Some("integer"));
    assert_eq!(field.is_required, Some(true));
    assert_eq!(field.is_read_only, Some(false));
    assert!(field.raw.get().contains("extra"));
    assert!(!format!("{fields:?}").contains("private-marker"));
    for result in [
        json!([]),
        json!({}),
        json!({"fields":{"type":"integer"}}),
        json!({"ENTITY_ID":{}}),
        json!({"ENTITY_ID":{"type":" "}}),
        json!({"ENTITY_ID":["integer"]}),
    ] {
        ok(&server, "fields", json!({}), result).await;
        assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    }
    expect(
        &server,
        "fields",
        json!({}),
        ResponseTemplate::new(200).set_body_raw(
            r#"{"result":{"ENTITY_ID":{"type":"integer"},"ENTITY_ID":{"type":"string"}}}"#,
            "application/json",
        ),
    )
    .await;
    assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
}

#[tokio::test]
async fn get_distinguishes_object_false_and_not_found() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    let mut data = row();
    data["custom"] = json!("private-marker");
    ok(&server, "get", request(), data).await;
    let GetResult::Link(link) = api.get(key()).await.unwrap() else {
        panic!()
    };
    assert!(link.key() == Some(key()));
    assert_eq!(link.requisite_id, Some(Id(60)));
    assert_eq!(link.bank_detail_id, Some(Id(24)));
    assert_eq!(link.mc_requisite_id, Some(Id(2)));
    assert_eq!(link.mc_bank_detail_id, Some(Id(0)));
    assert!(link.raw.get().contains("private-marker"));
    assert!(!format!("{link:?}").contains("private-marker"));
    ok(&server, "get", request(), json!(false)).await;
    assert!(matches!(api.get(key()).await.unwrap(), GetResult::False));
    expect(
        &server,
        "get",
        request(),
        ResponseTemplate::new(400)
            .set_body_json(json!({"error":"","error_description":"Not found"})),
    )
    .await;
    let err = api.get(key()).await.unwrap_err();
    assert_eq!(err.api().unwrap().description, "Not found");
    assert_eq!(err.api().unwrap().attempt, 1);
}

#[tokio::test]
async fn get_rejects_wrong_keys_incomplete_rows_orphans_and_non_objects() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    let mut invalid = vec![
        json!(true),
        json!(null),
        json!(0),
        json!("false"),
        json!([]),
        json!({}),
        json!({"item":row()}),
        json!([row()]),
    ];
    for (field, value) in [
        ("ENTITY_TYPE_ID", json!("2")),
        ("ENTITY_ID", json!(316)),
        ("ENTITY_ID", json!(0)),
        ("REQUISITE_ID", json!(0)),
        ("MC_BANK_DETAIL_ID", json!(-1)),
        ("BANK_DETAIL_ID", json!("private-marker")),
        ("MC_REQUISITE_ID", json!(null)),
    ] {
        let mut data = row();
        data[field] = value;
        invalid.push(data);
    }
    let mut seller = row();
    seller["MC_REQUISITE_ID"] = json!("0");
    seller["MC_BANK_DETAIL_ID"] = json!(8);
    invalid.push(seller);
    for name in row().as_object().unwrap().keys() {
        let mut data = row();
        data.as_object_mut().unwrap().remove(name);
        invalid.push(data);
    }
    for data in invalid {
        ok(&server, "get", request(), data).await;
        let err = api.get(key()).await.unwrap_err();
        assert!(matches!(err, Error::Protocol(_)));
        assert!(!format!("{err:?}").contains("private-marker"));
    }
    expect(&server,"get",request(),ResponseTemplate::new(200).set_body_raw(
        r#"{"result":{"ENTITY_ID":14,"ENTITY_ID":315,"ENTITY_TYPE_ID":31,"REQUISITE_ID":0,"BANK_DETAIL_ID":0,"MC_REQUISITE_ID":0,"MC_BANK_DETAIL_ID":0}}"#,"application/json"
    )).await;
    assert!(matches!(api.get(key()).await, Err(Error::Protocol(_))));
}

#[tokio::test]
async fn list_keeps_projection_order_paging_and_zero_selections() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    let params = ListParams {
        select: Some(vec![]),
        order: Order(vec![Sort::desc("ENTITY_TYPE_ID"), Sort::asc("ENTITY_ID")]),
        start: Some(0),
        ..filter(json!({"@ENTITY_TYPE_ID":[2,7,"31"],">ENTITY_ID":0,"!@REQUISITE_ID":[9,11]}))
    };
    expect(
        &server,
        "list",
        json!({"select":[],"order":{"ENTITY_TYPE_ID":"DESC","ENTITY_ID":"ASC"},
        "filter":{"@ENTITY_TYPE_ID":[2,7,"31"],">ENTITY_ID":0,"!@REQUISITE_ID":[9,11]},"start":0}),
        ResponseTemplate::new(200).set_body_json(json!({"result":[row(),{
            "ENTITY_TYPE_ID":"7","ENTITY_ID":"1","REQUISITE_ID":"0","BANK_DETAIL_ID":"0",
            "MC_REQUISITE_ID":"0","MC_BANK_DETAIL_ID":"0","extra":"private-marker"
        }],"next":"50","total":51})),
    )
    .await;
    let page = api.list(&params).await.unwrap();
    assert_eq!((page.next, page.total), (Some(50), Some(51)));
    assert!(page.links[0].key() == Some(key()));
    let empty = &page.links[1];
    assert!(empty.key() == Some(LinkKey::new(EntityTypeId::QUOTE, Id(1))));
    assert_eq!(empty.requisite_id, Some(Id(0)));
    assert_eq!(empty.mc_bank_detail_id, Some(Id(0)));
    assert!(empty.raw.get().contains("private-marker"));
    assert!(!format!("{page:?}").contains("private-marker"));
    let sent = server.received_requests().await.unwrap();
    assert!(std::str::from_utf8(&sent[0].body)
        .unwrap()
        .contains(r#""order":{"ENTITY_TYPE_ID":"DESC","ENTITY_ID":"ASC"}"#));

    let mut narrow = ListParams::for_key(key()).unwrap();
    narrow.select = Some(vec!["BANK_DETAIL_ID".into()]);
    narrow.start = Some(-1);
    ok(&server,"list",json!({"select":["BANK_DETAIL_ID"],"filter":{"ENTITY_TYPE_ID":31,"ENTITY_ID":315},"start":-1}),
        json!([{"BANK_DETAIL_ID":"24"}])).await;
    let page = api.list(&narrow).await.unwrap();
    assert_eq!((page.next, page.total), (None, None));
    assert!(page.links[0].key().is_none());
    assert_eq!(page.links[0].bank_detail_id, Some(Id(24)));
    expect(
        &server,
        "list",
        json!({}),
        ResponseTemplate::new(200).set_body_json(json!({"result":[],"total":"0","next":0})),
    )
    .await;
    let page = api.list(&Default::default()).await.unwrap();
    assert!(page.links.is_empty());
    assert_eq!((page.next, page.total), (Some(0), Some(0)));
}

#[tokio::test]
async fn list_rejects_invalid_conditions_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    for data in [
        json!({"@ENTITY_TYPO":[2]}),
        json!({"%ENTITY_ID":1}),
        json!({"==ENTITY_ID":1}),
        json!({"ENTITY_ID":0}),
        json!({"ENTITY_TYPE_ID":3}),
        json!({"@ENTITY_TYPE_ID":[2,4]}),
        json!({"@ENTITY_ID":1}),
        json!({"!@BANK_DETAIL_ID":[]}),
        json!({"BANK_DETAIL_ID":[1]}),
        json!({"MC_BANK_DETAIL_ID":false}),
        json!({"ENTITY_ID":null}),
        json!({"ENTITY_ID":"-1"}),
        json!({"ENTITY_ID":1,"=ENTITY_ID":"2"}),
        json!({"REQUISITE_ID":0,"=BANK_DETAIL_ID":2}),
        json!({"MC_REQUISITE_ID":0,"MC_BANK_DETAIL_ID":1}),
        json!({"REQUISITE_ID":0,">BANK_DETAIL_ID":0}),
        json!({"MC_REQUISITE_ID":0,"!=MC_BANK_DETAIL_ID":0}),
        json!({"ENTITY_ID":5,">ENTITY_ID":7}),
    ] {
        assert!(matches!(
            api.list(&filter(data)).await,
            Err(Error::Params(_))
        ));
    }
    for params in [
        ListParams {
            select: Some(vec!["ID".into()]),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::asc("ENTITY")]),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::asc("ENTITY_ID"), Sort::desc("ENTITY_ID")]),
            ..Default::default()
        },
    ] {
        assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn projected_zero_requisite_requires_a_filter_that_allows_zero_bank_id() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    for (parent, bank) in [
        ("REQUISITE_ID", "BANK_DETAIL_ID"),
        ("MC_REQUISITE_ID", "MC_BANK_DETAIL_ID"),
    ] {
        for (op, value, allows_zero) in [
            (">", json!(0), false),
            (">=", json!("1"), false),
            ("!@", json!([0, 7]), false),
            ("@", json!([1, 7]), false),
            (">=", json!(0), true),
            ("@", json!([0, 7]), true),
            ("!=", json!(7), true),
        ] {
            let condition = json!({(format!("{op}{bank}")):value});
            let params = ListParams {
                select: Some(vec![parent.into()]),
                ..filter(condition)
            };
            ok(&server, "list", json!(params), json!([{(parent):0}])).await;
            let result = api.list(&params).await;
            if allows_zero {
                let page = result.unwrap();
                assert!(page.links[0].bank_detail_id.is_none());
                assert!(page.links[0].mc_bank_detail_id.is_none());
            } else {
                assert!(matches!(result, Err(Error::Protocol(_))), "{op}{bank}");
            }
        }
    }
}

#[tokio::test]
async fn list_checks_shape_key_filters_and_pair_consistency_even_on_projections() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    for data in [
        json!({"items":[]}),
        json!(false),
        json!(null),
        json!([[]]),
        json!([{}]),
        json!([row(), row()]),
        json!([{"ENTITY_ID":315,"ENTITY_TYPE_ID":31}]),
    ] {
        ok(&server, "list", json!({}), data).await;
        assert!(matches!(
            api.list(&Default::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    for f in [
        json!({"=ENTITY_TYPE_ID":"2"}),
        json!({"ENTITY_ID":"314"}),
        json!({"@ENTITY_ID":[3,4]}),
        json!({"!@ENTITY_ID":[315]}),
        json!({"!=REQUISITE_ID":60}),
        json!({"!MC_BANK_DETAIL_ID":0}),
        json!({">BANK_DETAIL_ID":24}),
        json!({"<ENTITY_ID":315}),
        json!({">=MC_REQUISITE_ID":3}),
        json!({"<=ENTITY_TYPE_ID":7}),
    ] {
        ok(&server, "list", json!({"filter":f}), json!([row()])).await;
        assert!(matches!(
            api.list(&filter(f)).await,
            Err(Error::Protocol(_))
        ));
    }
    let narrow = ListParams {
        select: Some(vec!["BANK_DETAIL_ID".into()]),
        ..filter(json!({"=REQUISITE_ID":"0","=ENTITY_ID":315}))
    };
    for data in [
        json!({}),
        json!({"BANK_DETAIL_ID":24}),
        json!({"BANK_DETAIL_ID":0,"ENTITY_ID":1}),
        json!({"BANK_DETAIL_ID":0,"ENTITY_ID":null}),
        json!({"BANK_DETAIL_ID":0,"MC_REQUISITE_ID":null,"MC_BANK_DETAIL_ID":7}),
        json!({"BANK_DETAIL_ID":0,"ENTITY_TYPE_ID":8}),
        json!({"BANK_DETAIL_ID":0,"MC_REQUISITE_ID":0,"MC_BANK_DETAIL_ID":7}),
    ] {
        ok(
            &server,
            "list",
            json!({"select":["BANK_DETAIL_ID"],"filter":{"=REQUISITE_ID":"0","=ENTITY_ID":315}}),
            json!([data]),
        )
        .await;
        assert!(matches!(api.list(&narrow).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn partial_keys_use_exact_filters_to_detect_duplicate_links_only() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    let mut params = ListParams {
        select: Some(vec!["ENTITY_ID".into()]),
        ..filter(json!({"=ENTITY_TYPE_ID":"31"}))
    };
    let rows = json!([{"ENTITY_ID":42},{"ENTITY_ID":"42"}]);
    ok(
        &server,
        "list",
        json!({"select":["ENTITY_ID"],"filter":{"=ENTITY_TYPE_ID":"31"}}),
        rows.clone(),
    )
    .await;
    assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
    params.filter = None;
    ok(&server, "list", json!({"select":["ENTITY_ID"]}), rows).await;
    let page = api.list(&params).await.unwrap();
    assert_eq!(page.links.len(), 2);
    assert!(page.links.iter().all(|link| link.key().is_none()));
}

#[tokio::test]
async fn registration_replaces_both_pairs_and_unregistration_uses_the_key_only() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    let fields = LinkFields {
        requisite_id: Id(60),
        bank_detail_id: Id(24),
        mc_requisite_id: Id(2),
        mc_bank_detail_id: Id(2),
    };
    ok(
        &server,
        "register",
        json!({"fields":{"ENTITY_TYPE_ID":31,"ENTITY_ID":315,"REQUISITE_ID":60,
        "BANK_DETAIL_ID":24,"MC_REQUISITE_ID":2,"MC_BANK_DETAIL_ID":2}}),
        json!(true),
    )
    .await;
    assert!(api.register(key(), &fields).await.unwrap());
    for flag in [false, true] {
        ok(&server, "register", reset(), json!(flag)).await;
        assert_eq!(
            api.register(key(), &Default::default()).await.unwrap(),
            flag
        );
        for kind in [
            EntityTypeId::DEAL,
            LEGACY_INVOICE,
            EntityTypeId::QUOTE,
            EntityTypeId::SMART_INVOICE,
            EntityTypeId::new(128),
            EntityTypeId::new(191),
            EntityTypeId::new(1030),
        ] {
            ok(
                &server,
                "unregister",
                json!({"entityTypeId":kind,"entityId":1}),
                json!(flag),
            )
            .await;
            assert_eq!(
                api.unregister(LinkKey::new(kind, Id(1))).await.unwrap(),
                flag
            );
        }
    }
    for result in [
        json!({ "result":true }),
        json!("1"),
        json!(0),
        json!(null),
        json!([]),
    ] {
        ok(&server, "register", reset(), result.clone()).await;
        ok(&server, "unregister", request(), result).await;
        assert!(matches!(
            api.register(key(), &Default::default()).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(
            api.unregister(key()).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn ambiguous_failures_retry_only_reads_and_explicit_limit_rejections_can_retry() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.requisite_links();
    for (op, body) in [
        ("get", request()),
        ("list", json!({})),
        ("fields", json!({})),
        ("register", reset()),
        ("unregister", request()),
    ] {
        expect(&server, op, body, ResponseTemplate::new(502)).await;
    }
    ok(&server, "get", request(), row()).await;
    ok(&server, "list", json!({}), json!([])).await;
    ok(
        &server,
        "fields",
        json!({}),
        json!({"ENTITY_TYPE_ID":{"type":"integer"}}),
    )
    .await;
    api.get(key()).await.unwrap();
    api.list(&Default::default()).await.unwrap();
    api.fields().await.unwrap();
    for err in [
        api.register(key(), &Default::default()).await.unwrap_err(),
        api.unregister(key()).await.unwrap_err(),
    ] {
        assert_eq!(err.api().unwrap().http_status, 502);
        assert_eq!(err.api().unwrap().attempt, 1);
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 8);
    expect(
        &server,
        "register",
        reset(),
        ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
    )
    .await;
    ok(&server, "register", reset(), json!(true)).await;
    assert!(api.register(key(), &Default::default()).await.unwrap());
    assert_eq!(server.received_requests().await.unwrap().len(), 10);
}

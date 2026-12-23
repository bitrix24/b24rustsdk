#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::leads::{LeadFields, UtmInput};
use bitrix24::typed::crm::{items::EntityTypeId, FieldValueInput};
use bitrix24::typed::restv3::{GetParams, ListParams, Order, Pagination, Sort};
use bitrix24::{Client, ClientBuilder, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V3: &str = "/rest/api/1/test/";
const ID: Id = Id(42);

fn builder(server: &MockServer, base: &str) -> ClientBuilder {
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(1),
        })
}

fn client(server: &MockServer, base: &str) -> Client {
    builder(server, base).build().unwrap()
}

async fn respond(server: &MockServer, action: &str, body: Value, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}crm.lead.{action}")))
        .and(body_json(body))
        .respond_with(response)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn reply(server: &MockServer, action: &str, body: Value, result: Value) {
    respond(
        server,
        action,
        body,
        ResponseTemplate::new(200).set_body_json(json!({"result":result})),
    )
    .await;
}

#[tokio::test]
async fn v1_fails_before_http_and_before_field_or_id_checks() {
    let server = MockServer::start().await;
    let client = client(&server, "/rest/1/test/");
    let crm = client.crm();
    let fields = LeadFields::default();
    for (action, err) in [
        (
            "get",
            crm.lead_get(&GetParams::new(Id(0))).await.unwrap_err(),
        ),
        (
            "list",
            crm.lead_list(&ListParams::default()).await.unwrap_err(),
        ),
        ("add", crm.lead_add(&fields).await.unwrap_err()),
        ("update", crm.lead_update(Id(0), &fields).await.unwrap_err()),
        ("delete", crm.lead_delete(Id(0)).await.unwrap_err()),
    ] {
        let expected = format!("crm.lead.{action}");
        assert!(matches!(err, Error::V1Unsupported(name) if name == expected));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn get_preserves_projection_raw_json_and_multifield_types() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    reply(
        &server,
        "get",
        json!({"id":42}),
        json!({"item":{"id":"42"}}),
    )
    .await;
    let minimal = crm.lead_get(&GetParams::new(ID)).await.unwrap();
    assert_eq!(minimal.id, Some(ID));
    assert!(minimal.title.is_none());

    let raw = r#"{"title":"Example", "name":null,"companyId":"7","contactsId":[5,"6"],
        "stageId":"NEW","stageSemanticId":"P","opened":false,"opportunity":0,
        "isManualOpportunity":false,"isReturnCustomer":false,"assignedBy":{"firstName":"private-marker"},
        "phone":[{"id":"9","valueTypeId":"WORK","value":"123"}],"email":[],
        "utm":{"source":"example","medium":null},"ufCrmTest":9007199254740993}"#;
    let select: Vec<String> = [
        "title",
        "name",
        "companyId",
        "contactsId",
        "stageId",
        "stageSemanticId",
        "opened",
        "opportunity",
        "isManualOpportunity",
        "isReturnCustomer",
        "assignedBy.firstName",
        "phone",
        "email",
        "utm",
        "ufCrmTest",
    ]
    .into_iter()
    .map(String::from)
    .collect();
    respond(
        &server,
        "get",
        json!({"id":42,"select":select}),
        ResponseTemplate::new(200).set_body_raw(
            format!(r#"{{"result":{{"item":{raw}}}}}"#),
            "application/json",
        ),
    )
    .await;
    let row = crm
        .lead_get(&GetParams {
            id: ID,
            select: Some(select),
        })
        .await
        .unwrap();
    assert_eq!(row.raw.get(), raw);
    assert!(!format!("{row:?}").contains("private-marker"));
    assert!(row.id.is_none() && row.name.is_none());
    assert_eq!(row.title.as_deref(), Some("Example"));
    assert_eq!(row.company_id, Some(Id(7)));
    assert_eq!(row.contacts_id, Some(vec![Id(5), Id(6)]));
    assert_eq!(row.stage_id.as_deref(), Some("NEW"));
    assert_eq!(row.stage_semantic_id.as_deref(), Some("P"));
    assert_eq!(row.opened, Some(false));
    assert_eq!(row.opportunity, Some(0.0));
    assert_eq!(row.is_manual_opportunity, Some(false));
    assert_eq!(row.is_return_customer, Some(false));
    let phone = row.phone.unwrap();
    assert_eq!(phone[0].id, Some(Id(9)));
    assert_eq!(phone[0].value_type_id.as_deref(), Some("WORK"));
    assert_eq!(phone[0].value.as_deref(), Some("123"));
    assert!(row.email.unwrap().is_empty() && row.web.is_none());
    let tags = row.utm.unwrap();
    assert_eq!(tags.source.as_deref(), Some("example"));
    assert!(tags.medium.is_none());
}

#[tokio::test]
async fn list_sends_v3_filters_order_and_pagination_and_allows_empty_projections() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    let mut params = ListParams {
        select: Some(vec!["id".into(), "entityTypeId".into(), "sourceId".into()]),
        filter: Some(vec![
            json!(["stageId", "=", "NEW"]),
            json!(["opened", "=", false]),
        ]),
        order: Order(vec![Sort::desc("title"), Sort::asc("id")]),
        pagination: Some(Pagination {
            page: Some(2),
            limit: Some(3),
            ..Default::default()
        }),
    };
    reply(
        &server,
        "list",
        json!({
            "select":["id","entityTypeId","sourceId"],
            "filter":[["stageId","=","NEW"],["opened","=",false]],
            "order":{"title":"DESC","id":"ASC"},
            "pagination":{"page":2,"limit":3}
        }),
        json!({"items":[
            {"id":42,"entityTypeId":1,"sourceId":"CALL"},
            {"id":"8","entityTypeId":"1","sourceId":null}
        ]}),
    )
    .await;
    let rows = crm.lead_list(&params).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].id, Some(ID));
    assert_eq!(rows[0].entity_type_id, Some(EntityTypeId::LEAD));
    assert_eq!(rows[0].source_id.as_deref(), Some("CALL"));
    assert_eq!(rows[1].id, Some(Id(8)));
    assert!(rows[1].source_id.is_none());
    params.order.0.push(Sort::asc("id"));
    assert!(matches!(
        crm.lead_list(&params).await,
        Err(Error::Params(_))
    ));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    let sent = std::str::from_utf8(&requests[0].body).unwrap();
    assert!(sent.contains(r#""order":{"title":"DESC","id":"ASC"}"#));

    reply(
        &server,
        "list",
        json!({"select":[],"pagination":{"offset":6,"limit":3}}),
        json!({"items":[[],{}]}),
    )
    .await;
    let rows = crm
        .lead_list(&ListParams {
            select: Some(vec![]),
            pagination: Some(Pagination {
                offset: Some(6),
                limit: Some(3),
                page: None,
            }),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(rows[0].raw.get(), "[]");
    assert_eq!(rows[1].raw.get(), "{}");
    assert!(rows.iter().all(|lead| lead.id.is_none()));
    reply(&server, "list", json!({}), json!({"items":[]})).await;
    assert!(crm
        .lead_list(&ListParams::default())
        .await
        .unwrap()
        .is_empty());
}

fn address_search(field: &str, mask: &str) -> ListParams {
    ListParams {
        select: Some(vec!["id".into()]),
        filter: Some(vec![
            json!(["id", "in", [42, 8, 9]]),
            json!([field, "like", mask]),
        ]),
        ..Default::default()
    }
}

#[tokio::test]
async fn list_sends_address_masks_unchanged_and_reads_ids() {
    let masks = [
        "Бор%",
        "%бор%",
        "Б_р",
        r"100\%",
        r"Бор\_1",
        r"a\\b",
        "Ростов-на-Дону",
        "O'Fallon \"East\"",
        " ",
        "",
    ];
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for mask in masks {
        reply(
            &server,
            "list",
            json!({
                "select":["id"],
                "filter":[["id","in",[42,8,9]],["address.city","like",mask]]
            }),
            json!({"items":[{"id":42},{"id":"8"}]}),
        )
        .await;
        let rows = client
            .crm()
            .lead_list(&address_search("address.city", mask))
            .await
            .unwrap();
        let ids: Vec<_> = rows.iter().map(|lead| lead.id).collect();
        assert_eq!(ids, [Some(ID), Some(Id(8))], "{mask}");
    }
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), masks.len());
}

#[tokio::test]
async fn a_rejected_mask_keeps_the_portal_error_and_is_not_sent_again() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let code = "BITRIX_REST_V3_EXCEPTION_UNKNOWNFILTEROPERATOREXCEPTION";
    respond(
        &server,
        "list",
        json!({"select":["id"],"filter":[["id","in",[42,8,9]],["title","like","Бор%"]]}),
        ResponseTemplate::new(400).set_body_json(json!({"error":{
            "code":code,"message":"private-marker"
        }})),
    )
    .await;
    let err = client
        .crm()
        .lead_list(&address_search("title", "Бор%"))
        .await
        .unwrap_err();
    let error = err.api().unwrap();
    assert_eq!(error.code, code);
    assert_eq!(error.description, "private-marker");
    assert_eq!((error.http_status, error.attempt), (400, 1));
    assert!(!format!("{err:?} {err}").contains("private-marker"));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn add_sends_typed_camel_case_and_returns_a_positive_id() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let fields = LeadFields {
        company_title: Some("Example".into()),
        company_id: Some(Id(3)),
        contacts_id: Some(vec![Id(4), Id(5)]),
        observers_id: Some(vec![Id(7)]),
        assigned_by_id: Some(Id(8)),
        stage_id: Some("NEW".into()),
        status_description: Some("Initial".into()),
        source_id: Some("CALL".into()),
        source_description: Some("Referral".into()),
        birthday_time: Some("1990-01-15".into()),
        opened: Some(false),
        opportunity: Some(0.0),
        is_manual_opportunity: Some(true),
        currency_id: Some("RUB".into()),
        phone: Some(vec![FieldValueInput {
            value_type_id: Some("WORK".into()),
            value: "123".into(),
        }]),
        email: Some(vec![FieldValueInput {
            value_type_id: None,
            value: "test@example.invalid".into(),
        }]),
        utm: Some(UtmInput {
            source: Some("example".into()),
            medium: Some("cpc".into()),
            ..Default::default()
        }),
        extra: [
            ("title".into(), json!("ignored")),
            ("ufCrmTest".into(), json!(9007199254740993u64)),
        ]
        .into_iter()
        .collect(),
        ..LeadFields::new("Request")
    };
    reply(
        &server,
        "add",
        json!({"fields":{
            "title":"Request","companyTitle":"Example","companyId":3,
            "contactsId":[4,5],"observersId":[7],"assignedById":8,
            "stageId":"NEW","statusDescription":"Initial","sourceId":"CALL",
            "sourceDescription":"Referral","birthdayTime":"1990-01-15",
            "opened":false,"opportunity":0.0,"isManualOpportunity":true,"currencyId":"RUB",
            "phone":[{"valueTypeId":"WORK","value":"123"}],
            "email":[{"value":"test@example.invalid"}],
            "utm":{"source":"example","medium":"cpc"},"ufCrmTest":9007199254740993u64
        }}),
        json!({"id":"42"}),
    )
    .await;
    assert_eq!(client.crm().lead_add(&fields).await.unwrap(), ID);
    assert_eq!(fields.extra["title"], "ignored");
}

#[tokio::test]
async fn partial_update_and_delete_preserve_nested_boolean_results() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    let fields = LeadFields {
        opened: Some(false),
        contacts_id: Some(vec![]),
        phone: Some(vec![]),
        comments: Some(String::new()),
        extra: [("companyId".into(), Value::Null)].into_iter().collect(),
        ..Default::default()
    };
    for expected in [true, false] {
        reply(
            &server,"update",
            json!({"id":42,"fields":{"opened":false,"contactsId":[],"phone":[],"comments":"","companyId":null}}),
            json!({"result":expected}),
        ).await;
        assert_eq!(crm.lead_update(ID, &fields).await.unwrap(), expected);
        reply(
            &server,
            "delete",
            json!({"id":42}),
            json!({"result":expected}),
        )
        .await;
        assert_eq!(crm.lead_delete(ID).await.unwrap(), expected);
    }
}

#[tokio::test]
async fn bad_ids_titles_and_amounts_fail_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    assert!(matches!(
        crm.lead_get(&GetParams::new(Id(0))).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        crm.lead_update(Id(0), &LeadFields::default()).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        crm.lead_delete(Id(0)).await,
        Err(Error::Params(_))
    ));
    for fields in [
        LeadFields::default(),
        LeadFields::new(" "),
        LeadFields::new("Ж".repeat(256)),
        LeadFields {
            extra: [("title".into(), Value::Null)].into_iter().collect(),
            ..Default::default()
        },
    ] {
        assert!(matches!(crm.lead_add(&fields).await, Err(Error::Params(_))));
    }
    for amount in [-1.0, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
        let fields = LeadFields {
            opportunity: Some(amount),
            ..LeadFields::new("Example")
        };
        assert!(matches!(crm.lead_add(&fields).await, Err(Error::Params(_))));
        assert!(matches!(
            crm.lead_update(ID, &fields).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
    let title = "Ж".repeat(255);
    reply(
        &server,
        "add",
        json!({"fields":{"title":title}}),
        json!({"id":42}),
    )
    .await;
    assert_eq!(crm.lead_add(&LeadFields::new(title)).await.unwrap(), ID);
}

#[tokio::test]
async fn get_rejects_wrong_identity_and_invalid_records_without_leaking_data() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    for result in [
        json!({"id":42}),
        json!([{"id":42}]),
        json!({"item":null}),
        json!({"item":{}}),
        json!({"item":[]}),
        json!({"item":[42]}),
        json!({"item":{"id":0}}),
        json!({"item":{"id":41}}),
        json!({"item":{"id":"private-marker"}}),
        json!({"item":{"id":42,"entityTypeId":2}}),
        json!({"item":{"id":42,"opened":"Y"}}),
        json!({"item":{"id":42,"phone":[[4,"WORK","private-marker"]]}}),
        json!({"item":{"id":42,"utm":["private-marker"]}}),
    ] {
        reply(&server, "get", json!({"id":42}), result).await;
        let err = crm.lead_get(&GetParams::new(ID)).await.unwrap_err();
        assert!(matches!(err, Error::Protocol(_)));
        assert!(!format!("{err:?}").contains("private-marker"));
    }
    reply(
        &server,
        "get",
        json!({"id":42,"select":["title"]}),
        json!({"item":{"id":41}}),
    )
    .await;
    let params = GetParams {
        id: ID,
        select: Some(vec!["title".into()]),
    };
    assert!(matches!(
        crm.lead_get(&params).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn malformed_lists_do_not_look_like_empty_pages() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let params = ListParams {
        select: Some(vec!["id".into()]),
        ..Default::default()
    };
    for result in [
        json!([]),
        json!([[]]),
        json!({"item":[]}),
        json!({"items":null}),
        json!({"items":[null]}),
        json!({"items":[[42]]}),
        json!({"items":[{}]}),
        json!({"items":[{"id":"0"}]}),
        json!({"items":[{"id":42},{"id":43,"entityTypeId":2}]}),
    ] {
        reply(&server, "list", json!({"select":["id"]}), result).await;
        assert!(matches!(
            client.crm().lead_list(&params).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn wrong_wrappers_and_ambiguous_writes_are_not_confirmed_or_replayed() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    let fields = LeadFields::new("Request");
    let add = json!({"fields":{"title":"Request"}});
    let update = json!({"id":42,"fields":{"title":"Request"}});
    let mut expected = 0;
    for raw in [
        "{}",
        r#"{"result":null}"#,
        r#"{"result":42}"#,
        r#"{"result":[42]}"#,
        r#"{"result":{"item":{"id":42}}}"#,
        r#"{"result":{"id":"0"}}"#,
        r#"{"result":{"id":0}}"#,
        r#"{"result":{"id":41,"id":42}}"#,
        r#"{"result":{"id":42,"result":false}}"#,
        r#"{"result":{"id":42},"error":"QUERY_LIMIT_EXCEEDED"}"#,
    ] {
        respond(
            &server,
            "add",
            add.clone(),
            ResponseTemplate::new(200).set_body_raw(raw, "application/json"),
        )
        .await;
        assert!(matches!(
            crm.lead_add(&fields).await,
            Err(Error::Protocol(_))
        ));
        expected += 1;
    }
    for raw in [
        "{}",
        r#"{"result":true}"#,
        r#"{"result":null}"#,
        r#"{"result":[true]}"#,
        r#"{"result":{"id":42}}"#,
        r#"{"result":{"result":1}}"#,
        r#"{"result":{"result":null}}"#,
        r#"{"result":{"result":"true"}}"#,
        r#"{"result":{"result":false,"result":true}}"#,
        r#"{"result":{"result":true},"error":{"code":"QUERY_LIMIT_EXCEEDED"}}"#,
    ] {
        let response = ResponseTemplate::new(200).set_body_raw(raw, "application/json");
        respond(&server, "update", update.clone(), response.clone()).await;
        respond(&server, "delete", json!({"id":42}), response).await;
        assert!(matches!(
            crm.lead_update(ID, &fields).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(crm.lead_delete(ID).await, Err(Error::Protocol(_))));
        expected += 2;
    }
    assert_eq!(server.received_requests().await.unwrap().len(), expected);
}

#[tokio::test]
async fn only_reads_retry_a_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    let calls = [
        ("get", 2),
        ("list", 2),
        ("add", 1),
        ("update", 1),
        ("delete", 1),
    ];
    for (action, attempts) in calls {
        Mock::given(method("POST"))
            .and(path(format!("{V3}crm.lead.{action}")))
            .respond_with(ResponseTemplate::new(502))
            .expect(u64::from(attempts))
            .mount(&server)
            .await;
    }
    let fields = LeadFields::new("Example");
    let errors = [
        crm.lead_get(&GetParams::new(ID)).await.unwrap_err(),
        crm.lead_list(&ListParams::default()).await.unwrap_err(),
        crm.lead_add(&fields).await.unwrap_err(),
        crm.lead_update(ID, &fields).await.unwrap_err(),
        crm.lead_delete(ID).await.unwrap_err(),
    ];
    for (err, (action, attempts)) in errors.into_iter().zip(calls) {
        let error = err.api().unwrap();
        assert_eq!(error.method, format!("crm.lead.{action}"));
        assert_eq!((error.http_status, error.attempt), (502, attempts));
    }
}

#[tokio::test]
async fn a_timeout_after_sending_add_does_not_create_a_second_request() {
    let server = MockServer::start().await;
    let client = builder(&server, V3)
        .timeout(Duration::from_millis(300))
        .build()
        .unwrap();
    Mock::given(method("POST"))
        .and(path(format!("{V3}crm.lead.add")))
        .and(body_json(json!({"fields":{"title":"Example"}})))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(3)))
        .expect(1)
        .mount(&server)
        .await;
    let error = client
        .crm()
        .lead_add(&LeadFields::new("Example"))
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Transport { source, .. } if source.is_timeout()));
}

#[tokio::test]
async fn rate_limit_can_replay_a_refused_write_but_validation_errors_are_final() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    let body = json!({"fields":{"title":"Example"}});
    respond(
        &server,
        "add",
        body.clone(),
        ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
    )
    .await;
    reply(&server, "add", body, json!({"id":42})).await;
    assert_eq!(crm.lead_add(&LeadFields::new("Example")).await.unwrap(), ID);
    let fields = LeadFields {
        stage_id: Some("UNKNOWN".into()),
        ..Default::default()
    };
    respond(
        &server,
        "update",
        json!({"id":42,"fields":{"stageId":"UNKNOWN"}}),
        ResponseTemplate::new(400).set_body_json(json!({"error":{
            "code":"BITRIX_REST_V3_EXCEPTION_VALIDATION_DTOVALIDATIONEXCEPTION",
            "message":"private-marker",
            "validation":[{"field":"stageId","message":"unknown stage"}]
        }})),
    )
    .await;
    let err = crm.lead_update(ID, &fields).await.unwrap_err();
    let error = err.api().unwrap();
    assert_eq!((error.http_status, error.attempt), (400, 1));
    assert_eq!(error.validation[0].field, "stageId");
    assert!(!format!("{err:?} {err}").contains("private-marker"));
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

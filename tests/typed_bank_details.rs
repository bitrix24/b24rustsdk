#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::bank_details::{
    BankDetailFields, EntityTypeId, ListParams, Order, Sort, SortIndex, YesNo,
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
    format!("/rest/1/test/crm.requisite.bankdetail.{action}.json")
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

fn new_fields() -> BankDetailFields {
    BankDetailFields::new(Id(21), "Office")
}

fn add_body() -> Value {
    json!({"fields":{"ENTITY_ID":21,"NAME":"Office"}})
}

fn patch() -> BankDetailFields {
    BankDetailFields {
        name: Some("Branch".into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn fields_returns_a_direct_map_and_preserves_unknown_metadata() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    reply(
        &server,
        "fields",
        json!({}),
        json!({"result":{
            "ID":{"type":"integer","isReadOnly":true,"title":"ID"},
            "ENTITY_ID":{"type":"integer","isRequired":true,"isImmutable":true},
            "RQ_ACC_NUM":{"type":"string","isMultiple":false,"isDynamic":false,
                "settings":{"extra":"private-marker"}}
        }}),
    )
    .await;
    let fields = client.bank_details().fields().await.unwrap();
    assert_eq!(fields["ID"].is_read_only, Some(true));
    assert_eq!(fields["ENTITY_ID"].is_required, Some(true));
    assert_eq!(fields["ENTITY_ID"].is_immutable, Some(true));
    let account = &fields["RQ_ACC_NUM"];
    assert_eq!(account.field_type.as_deref(), Some("string"));
    assert_eq!(account.is_multiple, Some(false));
    assert!(account.raw.get().contains("private-marker"));
    assert!(!format!("{fields:?}").contains("private-marker"));
}

#[tokio::test]
async fn get_keeps_leading_zeroes_flags_optional_fields_and_raw_json() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let record = json!({
        "ID":"31","ENTITY_TYPE_ID":"8","ENTITY_ID":21,"COUNTRY_ID":"1",
        "CREATED_BY_ID":"9","MODIFY_BY_ID":null,"DATE_CREATE":"2025-10-09T12:00:00+02:00",
        "DATE_MODIFY":"","NAME":"Office","CODE":null,"XML_ID":"external-31",
        "ACTIVE":"Y","SORT":"500","RQ_BANK_NAME":"Example","RQ_BIK":"00123",
        "RQ_BIC":"00TEST","RQ_ACC_NUM":"000456","RQ_COR_ACC_NUM":"000789",
        "RQ_BANK_ROUTE_NUM":"000012","RQ_CODEB":"01234","RQ_CODEG":"05678","RQ_RIB":"09",
        "FUTURE":{"custom":"private-marker"}
    });
    reply(&server, "get", json!({"id":31}), json!({"result":record})).await;
    let row = client.bank_details().get(Id(31)).await.unwrap();
    assert_eq!(row.id, Some(Id(31)));
    assert_eq!(row.entity_type_id, Some(EntityTypeId::new(8)));
    assert_eq!(row.entity_id, Some(Id(21)));
    assert_eq!(row.country_id, Some(Id(1)));
    assert_eq!(row.created_by_id, Some(Id(9)));
    assert_eq!(row.date_modify.as_deref(), Some(""));
    assert!(row.modify_by_id.is_none() && row.code.is_none() && row.rq_iban.is_none());
    assert_eq!(row.active, Some(YesNo::Yes));
    assert_eq!(row.sort, Some(SortIndex(500)));
    assert_eq!(row.rq_bik.as_deref(), Some("00123"));
    assert_eq!(row.rq_bic.as_deref(), Some("00TEST"));
    assert_eq!(row.rq_acc_num.as_deref(), Some("000456"));
    assert_eq!(row.rq_cor_acc_num.as_deref(), Some("000789"));
    assert_eq!(row.rq_bank_route_num.as_deref(), Some("000012"));
    assert_eq!(row.rq_codeb.as_deref(), Some("01234"));
    assert_eq!(row.rq_codeg.as_deref(), Some("05678"));
    assert_eq!(row.rq_rib.as_deref(), Some("09"));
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
    let api = client.bank_details();
    let mut params = ListParams {
        select: Some(vec!["ID".into(), "ENTITY_ID".into(), "SORT".into()]),
        filter: Some(
            [
                ("@ENTITY_ID".into(), json!([21, 22])),
                ("=COUNTRY_ID".into(), json!("1")),
            ]
            .into_iter()
            .collect(),
        ),
        order: Order(vec![Sort::desc("SORT"), Sort::asc("ID")]),
        start: None,
    };
    let mut body = json!({
        "filter":{"@ENTITY_ID":[21,22],"=COUNTRY_ID":"1"},
        "order":{"SORT":"DESC","ID":"ASC"},"select":["ID","ENTITY_ID","SORT"]
    });
    let rows: Vec<_> = (1..=50)
        .map(|id| json!({"ID":id,"ENTITY_ID":21,"SORT":0}))
        .collect();
    reply(
        &server,
        "list",
        body.clone(),
        json!({"result":rows,"next":"50","total":"51"}),
    )
    .await;
    let page = api.list(&params).await.unwrap();
    assert_eq!(page.bank_details.len(), 50);
    assert_eq!(page.bank_details[0].entity_id, Some(Id(21)));
    assert_eq!(page.bank_details[0].sort, Some(SortIndex(0)));
    assert_eq!(page.bank_details[49].id, Some(Id(50)));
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
        json!({"result":[{"ID":"51","ENTITY_ID":"22","SORT":null}],"total":51}),
    )
    .await;
    let last = api.list(&params).await.unwrap();
    assert_eq!(last.bank_details[0].id, Some(Id(51)));
    assert_eq!(last.bank_details[0].sort, None);
    assert_eq!((last.next, last.total), (None, Some(51)));
}

#[tokio::test]
async fn list_allows_a_projection_without_id_and_distinguishes_zero_from_missing() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.bank_details();
    let params = ListParams {
        select: Some(vec!["FUTURE".into()]),
        ..Default::default()
    };
    reply(
        &server,
        "list",
        json!({"select":["FUTURE"]}),
        json!({"result":[{"FUTURE":"45"}]}),
    )
    .await;
    let page = api.list(&params).await.unwrap();
    assert_eq!(page.total, None);
    assert_eq!(page.bank_details[0].id, None);
    assert_eq!(page.bank_details[0].raw.get(), r#"{"FUTURE":"45"}"#);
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
    assert!(page.bank_details.is_empty());
    assert_eq!((page.next, page.total), (None, Some(0)));
}

#[tokio::test]
async fn writes_merge_extra_preserve_nulls_and_decode_scalar_results() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.bank_details();
    let mut fields = new_fields();
    fields.country_id = Some(Id(1));
    fields.rq_acc_num = Some("00123".into());
    fields.active = Some(YesNo::Yes);
    fields.extra.insert("NAME".into(), Value::Null);
    fields.extra.insert("FUTURE".into(), json!(["A", "B"]));
    reply(
        &server,
        "add",
        json!({"fields":{
            "NAME":"Office","ENTITY_ID":21,"COUNTRY_ID":1,
            "RQ_ACC_NUM":"00123","ACTIVE":"Y","FUTURE":["A","B"]
        }}),
        json!({"result":"31"}),
    )
    .await;
    let id = api.add(&fields).await.unwrap();
    assert_eq!(id, Id(31));
    let mut changes = BankDetailFields {
        sort: Some(0),
        active: Some(YesNo::No),
        ..Default::default()
    };
    changes.extra.insert("COMMENTS".into(), Value::Null);
    reply(
        &server,
        "update",
        json!({"id":31,"fields":{"SORT":0,"ACTIVE":"N","COMMENTS":null}}),
        json!({"result":true}),
    )
    .await;
    assert!(api.update(id, &changes).await.unwrap());
    reply(&server, "delete", json!({"id":31}), json!({"result":true})).await;
    assert!(api.delete(id).await.unwrap());

    let from_extra = BankDetailFields {
        extra: [
            ("ENTITY_ID".into(), json!("22")),
            ("NAME".into(), json!("Personal")),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    reply(
        &server,
        "add",
        json!({"fields":from_extra.extra}),
        json!({"result":32}),
    )
    .await;
    let id = api.add(&from_extra).await.unwrap();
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
    let api = client.bank_details();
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
            matches!(error, Error::V3Unsupported(name) if name == format!("crm.requisite.bankdetail.{action}"))
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_params_stop_before_http_even_through_extra() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.bank_details();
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
        BankDetailFields::default(),
        BankDetailFields {
            entity_id: Some(Id(0)),
            ..new_fields()
        },
        BankDetailFields {
            entity_id: None,
            ..new_fields()
        },
        BankDetailFields {
            country_id: Some(Id(0)),
            ..new_fields()
        },
        BankDetailFields {
            name: Some("  ".into()),
            ..new_fields()
        },
        BankDetailFields {
            entity_id: None,
            extra: [("ENTITY_ID".into(), json!("0"))].into_iter().collect(),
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
        ("COUNTRY_ID", json!(1)),
        ("ENTITY_ID", Value::Null),
        (" id ", Value::Null),
        ("MODIFY_BY_ID", json!(1)),
        ("DATE_MODIFY", json!("")),
        ("name", json!("extension")),
        ("NAME", json!(" ")),
        ("NAME", Value::Null),
        ("ACTIVE", json!(true)),
        ("ACTIVE", json!("X")),
        ("SORT", json!(0.5)),
        ("RQ_ACC_NUM", json!(123)),
        ("RQ_IBAN", json!("0".repeat(35))),
        ("RQ_RIB", json!("123")),
        (" ", json!(1)),
    ] {
        let fields = BankDetailFields {
            extra: [(key.into(), value)].into_iter().collect(),
            ..Default::default()
        };
        assert!(matches!(
            api.update(Id(1), &fields).await,
            Err(Error::Params(_))
        ));
    }
    for (key, value) in [
        ("ID", json!("9")),
        ("ENTITY_TYPE_ID", json!(8)),
        ("COUNTRY_ID", json!("0")),
        ("COUNTRY_ID", json!(-1)),
        ("RQ_BIC", json!(false)),
    ] {
        let mut fields = new_fields();
        fields.extra.insert(key.into(), value);
        assert!(matches!(api.add(&fields).await, Err(Error::Params(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn wrong_envelopes_and_invalid_projections_are_protocol_errors() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.bank_details();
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
        json!({"bankDetail":{"ID":7}}),
        json!({"ID":"8"}),
        json!({"ID":7,"SORT":"1.2"}),
        json!({"ID":7,"ACTIVE":true}),
        json!({"ID":7,"ENTITY_TYPE_ID":"2"}),
        json!({"ID":7,"ENTITY_ID":0}),
        json!({"ID":7,"COUNTRY_ID":0}),
        json!({"ID":7,"RQ_ACC_NUM":123}),
    ] {
        reply(&server, "get", json!({"id":7}), json!({"result":result})).await;
        assert!(matches!(api.get(Id(7)).await, Err(Error::Protocol(_))));
    }
    for envelope in [
        json!({}),
        json!({"result":null}),
        json!({"result":{"items":[]}}),
        json!({"result":{"bank_details":[]}}),
        json!({"result":[null]}),
        json!({"result":[[]]}),
        json!({"result":[{"ID":"0"}]}),
        json!({"result":[{"NAME":"No ID"}]}),
        json!({"result":[{"ID":4,"COUNTRY_ID":"bad"}]}),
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
            r#"{"result":{"NAME":{"type":"string"},"NAME":{"type":"integer"}}}"#,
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
        client.bank_details().fields().await,
        Err(Error::Protocol(_))
    ));
    assert!(matches!(
        client.bank_details().get(Id(7)).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn malformed_or_conflicting_write_results_neither_confirm_nor_replay() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.bank_details();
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
    let api = client.bank_details();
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
        .bank_details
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
    let api = client.bank_details();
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
async fn write_limits_count_characters_and_cover_typed_and_extra_values() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.bank_details();
    let mut fields = BankDetailFields::new(Id(21), "Я".repeat(255));
    fields.rq_bank_route_num = Some("0".repeat(9));
    fields.extra.insert("RQ_RIB".into(), json!("01"));
    reply(
        &server,
        "add",
        json!({"fields":{
            "ENTITY_ID":21, "NAME":"Я".repeat(255), "RQ_BANK_ROUTE_NUM":"000000000","RQ_RIB":"01"
        }}),
        json!({"result":7}),
    )
    .await;
    assert_eq!(api.add(&fields).await.unwrap(), Id(7));
    fields.name = Some("Я".repeat(256));
    assert!(matches!(api.add(&fields).await, Err(Error::Params(_))));
    fields.name = Some("Office".into());
    fields.rq_bank_route_num = Some("0".repeat(10));
    assert!(matches!(api.add(&fields).await, Err(Error::Params(_))));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

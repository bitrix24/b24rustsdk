#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::currencies::{
    AddFields, Count, DecimalPlaces, ListParams, LocalizationFields, Order, Rate, Sort, SortIndex,
    ThousandsVariant, UpdateFields, YesNo,
};
use bitrix24::{Client, Error, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, body_string, method, path};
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
    format!("/rest/1/test/crm.currency.{action}.json")
}

async fn raw_reply(server: &MockServer, action: &str, body: Value, envelope: &str) {
    Mock::given(method("POST"))
        .and(path(route(action)))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_raw(envelope, "application/json"))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn reply(server: &MockServer, action: &str, body: Value, envelope: Value) {
    raw_reply(server, action, body, &envelope.to_string()).await;
}

fn add_fields() -> AddFields {
    AddFields::new("CNY", 1, "12.2251".parse().unwrap())
}

fn changes() -> UpdateFields {
    UpdateFields {
        sort: Some(0),
        ..Default::default()
    }
}

fn duplicate_order() -> ListParams {
    ListParams {
        order: Order(vec![Sort::asc("name"), Sort::desc("name")]),
    }
}

#[tokio::test]
async fn version_check_precedes_validation_and_http_for_every_route() {
    let server = MockServer::start().await;
    let client = client(&server, true);
    let api = client.currencies();
    let invalid = AddFields {
        amount_cnt: 0,
        ..add_fields()
    };
    for (action, error) in [
        ("fields", api.fields().await.unwrap_err()),
        ("get", api.get("").await.unwrap_err()),
        ("list", api.list(&duplicate_order()).await.unwrap_err()),
        ("add", api.add(&invalid).await.unwrap_err()),
        (
            "update",
            api.update("", &Default::default()).await.unwrap_err(),
        ),
        ("delete", api.delete("").await.unwrap_err()),
        ("base.get", api.base_get().await.unwrap_err()),
        ("base.set", api.base_set("").await.unwrap_err()),
    ] {
        assert!(
            matches!(error, Error::V3Unsupported(name) if name == format!("crm.currency.{action}"))
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_parameters_stop_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    let no_format = LocalizationFields {
        decimals: Some(2),
        ..Default::default()
    };
    for error in [
        api.get("U2D").await.unwrap_err(),
        api.list(&duplicate_order()).await.unwrap_err(),
        api.add(&AddFields {
            currency: " US".into(),
            ..add_fields()
        })
        .await
        .unwrap_err(),
        api.add(&AddFields {
            amount_cnt: 0,
            ..add_fields()
        })
        .await
        .unwrap_err(),
        api.add(&AddFields {
            lang: [("en".into(), no_format)].into(),
            ..add_fields()
        })
        .await
        .unwrap_err(),
        api.update("USD", &UpdateFields::default())
            .await
            .unwrap_err(),
        api.update(
            "USD",
            &UpdateFields {
                base: Some(YesNo::Yes),
                ..Default::default()
            },
        )
        .await
        .unwrap_err(),
        api.update(
            "USD",
            &UpdateFields {
                amount_cnt: Some(0),
                ..changes()
            },
        )
        .await
        .unwrap_err(),
        api.update(
            "USD",
            &UpdateFields {
                lang: [("en".into(), LocalizationFields::new("USD"))].into(),
                ..changes()
            },
        )
        .await
        .unwrap_err(),
        api.update("", &changes()).await.unwrap_err(),
        api.delete("EURO").await.unwrap_err(),
        api.base_set("  ").await.unwrap_err(),
    ] {
        assert!(matches!(error, Error::Params(_)));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn rate_is_one_positive_json_number() {
    for bad in [
        "",
        " ",
        "NaN",
        "inf",
        "true",
        "null",
        "[]",
        "{}",
        "0",
        "0.00e4",
        "-1",
        "1.",
        "1,25",
        "1 2",
        "1e",
        "1, \"other\": 2",
        "\"1\"",
    ] {
        assert!(matches!(bad.parse::<Rate>(), Err(Error::Params(_))));
    }
    for text in [
        "1",
        "0.0000100",
        "4.500e-7",
        "123456789012345678901234567890.456789",
    ] {
        let rate = text.parse::<Rate>().unwrap();
        assert_eq!(rate.as_str(), text);
        assert_eq!(serde_json::to_string(&rate).unwrap(), text);
    }
}

#[tokio::test]
async fn fields_are_a_direct_map_including_unrecognized_descriptions() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    reply(
        &server,
        "fields",
        json!({}),
        json!({"result":{
            "LANG":{"type":"currency_localization","isRequired":false,"isReadOnly":false,
                "isImmutable":false,"isMultiple":true,"isDynamic":false,"title":"Languages"},
            "FUTURE":{"type":"custom","private":"field-marker"}
        }}),
    )
    .await;
    let map = api.fields().await.unwrap();
    let lang = &map["LANG"];
    assert_eq!(lang.field_type.as_deref(), Some("currency_localization"));
    assert_eq!(lang.is_multiple, Some(true));
    assert_eq!(lang.is_required, Some(false));
    assert_eq!(lang.title.as_deref(), Some("Languages"));
    assert!(map["FUTURE"].raw.get().contains("field-marker"));
    assert!(!format!("{map:?}").contains("field-marker"));
    reply(&server, "fields", json!({}), json!({"result":{}})).await;
    assert!(api.fields().await.unwrap().is_empty());
}

#[tokio::test]
async fn get_preserves_exact_amount_and_localized_records_including_nulls_and_raw() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    reply(&server, "get", json!({"id":"usd"}), json!({"result":{
        "CURRENCY":"USD","AMOUNT_CNT":"10","AMOUNT":"912.3400","SORT":"0","BASE":"N",
        "LID":"en","FORMAT_STRING":"$#","DEC_POINT":".","DECIMALS":"2","THOUSANDS_SEP":null,
        "FULL_NAME":"Dollar","DATE_UPDATE":"2025-06-01T09:30:00+02:00","future":"row-marker",
        "LANG":{"en":{"DECIMALS":0,"HIDE_ZERO":"Y","THOUSANDS_VARIANT":"C","THOUSANDS_SEP":null,
                "FULL_NAME":"Dollar","DEC_POINT":".","FORMAT_STRING":"$#","extra":"lang-marker"},
            "de":{"DECIMALS":"2","HIDE_ZERO":"N"}}
    }})).await;
    let row = api.get("usd").await.unwrap();
    assert_eq!(row.currency.as_deref(), Some("USD"));
    assert_eq!(row.amount.as_ref().unwrap().as_str(), "912.3400");
    assert_eq!(row.amount_cnt, Some(Count(10)));
    assert_eq!(row.sort, Some(SortIndex(0)));
    assert_eq!(row.decimals, Some(DecimalPlaces(2)));
    assert_eq!(row.base, Some(YesNo::No));
    assert_eq!(row.lid.as_deref(), Some("en"));
    assert_eq!(row.format_string.as_deref(), Some("$#"));
    assert!(row.thousands_sep.is_none());
    let langs = &row.lang.as_ref().unwrap().0;
    assert_eq!(langs["en"].decimals, Some(DecimalPlaces(0)));
    assert_eq!(langs["en"].hide_zero, Some(YesNo::Yes));
    assert_eq!(langs["en"].thousands_variant.as_deref(), Some("C"));
    assert_eq!(langs["de"].decimals, Some(DecimalPlaces(2)));
    assert!(langs["en"].thousands_sep.is_none());
    assert!(langs["en"].raw.get().contains("lang-marker"));
    assert!(row.raw.get().contains("row-marker"));
    assert!(!format!("{row:?} {langs:?}").contains("marker"));
    for empty in [json!([]), json!({})] {
        reply(
            &server,
            "get",
            json!({"id":"XTS"}),
            json!({"result":{"CURRENCY":"XTS","LANG":empty}}),
        )
        .await;
        let row = api.get("XTS").await.unwrap();
        assert!(row.lang.unwrap().0.is_empty());
        assert!(row.amount.is_none());
    }
}

#[tokio::test]
async fn list_retains_order_numeric_lexemes_and_outer_total() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    raw_reply(&server, "list", json!({"order":{"sort":"asc","currency":"desc"}}),
        r#"{"result":[{"CURRENCY":"RUB","BASE":"Y","SORT":0,"AMOUNT_CNT":1,"AMOUNT":1.0000},
            {"CURRENCY":"XTS","AMOUNT":12345678901234567890.1234567800,"DECIMALS":null}],"total":"0"}"#).await;
    let list = api
        .list(&ListParams {
            order: Order(vec![Sort::asc("sort"), Sort::desc("currency")]),
        })
        .await
        .unwrap();
    let requests = server.received_requests().await.unwrap();
    assert!(std::str::from_utf8(&requests[0].body)
        .unwrap()
        .contains(r#""order":{"sort":"asc","currency":"desc"}"#));
    assert_eq!(list.total, Some(0));
    let first = &list.currencies[0];
    assert_eq!(first.currency.as_deref(), Some("RUB"));
    assert_eq!(first.base, Some(YesNo::Yes));
    assert_eq!(first.amount_cnt, Some(Count(1)));
    assert_eq!(first.amount.as_ref().unwrap().as_str(), "1.0000");
    assert!(first.lang.is_none());
    let second = &list.currencies[1];
    assert_eq!(
        second.amount.as_ref().unwrap().as_str(),
        "12345678901234567890.1234567800"
    );
    assert!(second.decimals.is_none());
    reply(&server, "list", json!({}), json!({"result":[]})).await;
    let empty = api.list(&Default::default()).await.unwrap();
    assert!(empty.currencies.is_empty() && empty.total.is_none());
}

#[tokio::test]
async fn add_and_partial_updates_send_only_supplied_fields() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    let en = LocalizationFields {
        decimals: Some(0),
        dec_point: Some(".".into()),
        full_name: Some("Example".into()),
        hide_zero: Some(YesNo::Yes),
        thousands_variant: Some(ThousandsVariant::Custom),
        thousands_sep: Some("&#8239;".into()),
        ..LocalizationFields::new("# XTS")
    };
    let fields = AddFields {
        base: Some(YesNo::No),
        sort: Some(0),
        lang: [
            ("en".into(), en),
            ("de".into(), LocalizationFields::new("#")),
        ]
        .into(),
        ..AddFields::new("xts", 7, "123.125000".parse().unwrap())
    };
    reply(&server, "add", json!({"fields":{
        "CURRENCY":"xts","AMOUNT_CNT":7,"AMOUNT":123.125,"BASE":"N","SORT":0,
        "LANG":{"en":{"DECIMALS":0,"DEC_POINT":".","FORMAT_STRING":"# XTS","FULL_NAME":"Example",
            "HIDE_ZERO":"Y","THOUSANDS_VARIANT":"","THOUSANDS_SEP":"&#8239;"},"de":{"FORMAT_STRING":"#"}}
    }}),json!({"result":"XTS"})).await;
    let code = api.add(&fields).await.unwrap();
    assert_eq!(code, "XTS");
    let rate_only = UpdateFields {
        amount: Some("15.3400".parse().unwrap()),
        ..Default::default()
    };
    reply(
        &server,
        "update",
        json!({"ID":"XTS","fields":{"AMOUNT":15.34}}),
        json!({"result":true}),
    )
    .await;
    assert!(api.update(&code, &rate_only).await.unwrap());
    let patch = LocalizationFields {
        hide_zero: Some(YesNo::No),
        ..Default::default()
    };
    let lang_only = UpdateFields {
        lang: [("en".into(), patch)].into(),
        ..Default::default()
    };
    reply(
        &server,
        "update",
        json!({"ID":"XTS","fields":{"LANG":{"en":{"HIDE_ZERO":"N"}}}}),
        json!({"result":false}),
    )
    .await;
    assert!(!api.update(&code, &lang_only).await.unwrap());
}

#[tokio::test]
async fn numeric_rate_round_trips_through_reads_and_writes_byte_for_byte() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    raw_reply(
        &server,
        "get",
        json!({"id":"CNY"}),
        r#"{"result":{"CURRENCY":"CNY","AMOUNT":1234567890123456.123400}}"#,
    )
    .await;
    let rate = api.get("CNY").await.unwrap().amount.unwrap();
    assert!(!format!("{rate:?}").contains("1234"));

    // Matching parsed JSON numbers could hide rounding in either write.
    for (action, body, result) in [
        (
            "add",
            r#"{"fields":{"CURRENCY":"XTS","AMOUNT_CNT":1,"AMOUNT":1234567890123456.123400}}"#,
            json!("XTS"),
        ),
        (
            "update",
            r#"{"ID":"CNY","fields":{"AMOUNT":1234567890123456.123400}}"#,
            json!(true),
        ),
    ] {
        Mock::given(method("POST"))
            .and(path(route(action)))
            .and(body_string(body))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
            .expect(1)
            .mount(&server)
            .await;
    }
    let add = AddFields::new("XTS", 1, rate.clone());
    assert_eq!(api.add(&add).await.unwrap(), "XTS");
    let update = UpdateFields {
        amount: Some(rate),
        ..Default::default()
    };
    assert!(api.update("CNY", &update).await.unwrap());
}

#[tokio::test]
async fn base_and_delete_use_lowercase_id_and_preserve_false() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    reply(&server, "base.get", json!({}), json!({"result":"RUB"})).await;
    assert_eq!(api.base_get().await.unwrap(), "RUB");
    for value in [false, true] {
        reply(
            &server,
            "base.set",
            json!({"id":"CNY"}),
            json!({"result":value}),
        )
        .await;
        assert_eq!(api.base_set("CNY").await.unwrap(), value);
        reply(
            &server,
            "delete",
            json!({"id":"USD"}),
            json!({"result":value}),
        )
        .await;
        assert_eq!(api.delete("USD").await.unwrap(), value);
    }
}

#[tokio::test]
async fn malformed_results_and_duplicate_keys_fail_closed() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    for envelope in [
        r#"{"result":null}"#,
        r#"{"result":[]}"#,
        r#"{"result":{"fields":{"AMOUNT":{"type":"double"}}}}"#,
        r#"{"result":{"BASE":{"type":"char","isRequired":"N"}}}"#,
        r#"{"result":{"A":{"type":"int"},"A":{"type":"double"}}}"#,
    ] {
        raw_reply(&server, "fields", json!({}), envelope).await;
        assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    }
    for envelope in [
        r#"{"result":[]}"#,
        r#"{"result":{}}"#,
        r#"{"result":{"CURRENCY":"EUR"}}"#,
        r#"{"result":{"CURRENCY":"EUR","CURRENCY":"USD"}}"#,
        r#"{"result":{"CURRENCY":"USD","AMOUNT":"not a rate"}}"#,
        r#"{"result":{"CURRENCY":"USD","AMOUNT_CNT":1.5}}"#,
        r#"{"result":{"CURRENCY":"USD","AMOUNT_CNT":"0"}}"#,
        r#"{"result":{"CURRENCY":"USD","AMOUNT_CNT":0}}"#,
        r#"{"result":{"CURRENCY":"USD","BASE":{"Y":null}}}"#,
        r#"{"result":{"CURRENCY":"USD","LANG":[{}]}}"#,
        r#"{"result":{"CURRENCY":"USD","LANG":{"3a":{}}}}"#,
        r#"{"result":{"CURRENCY":"USD","LANG":{"en":{},"EN":{}}}}"#,
        r#"{"result":{"CURRENCY":"USD","LANG":{"en":{"DECIMALS":"+2"}}}}"#,
        r#"{"result":{"CURRENCY":"USD","DECIMALS":" 2 "}}"#,
        r#"{"result":{"CURRENCY":"USD","LANG":{"en":[]}}}"#,
        r#"{"result":{"CURRENCY":"USD","LANG":{"en":{},"en":{}}}}"#,
        r#"{"result":{"CURRENCY":"USD","LANG":{"en":{"HIDE_ZERO":true}}}}"#,
    ] {
        raw_reply(&server, "get", json!({"id":"USD"}), envelope).await;
        assert!(matches!(api.get("USD").await, Err(Error::Protocol(_))));
    }
    for result in [
        json!(null),
        json!({}),
        json!([null]),
        json!([[]]),
        json!([{}]),
        json!([{"CURRENCY":"US"}]),
        json!([{"CURRENCY":"USD","AMOUNT_CNT":"0"}]),
        json!([{"CURRENCY":"USD","BASE":"Y"},{"CURRENCY":"EUR","BASE":"Y"}]),
        json!([{"CURRENCY":"EUR"},{"CURRENCY":"eur"}]),
    ] {
        reply(&server, "list", json!({}), json!({"result":result})).await;
        assert!(matches!(
            api.list(&Default::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!(null),
        json!(false),
        json!(123),
        json!(""),
        json!("A1B"),
        json!({"CURRENCY":"RUB"}),
    ] {
        reply(&server, "base.get", json!({}), json!({"result":result})).await;
        assert!(matches!(api.base_get().await, Err(Error::Protocol(_))));
    }
}

fn add_body() -> Value {
    json!({"fields":{"CURRENCY":"CNY","AMOUNT_CNT":1,"AMOUNT":12.2251}})
}

#[tokio::test]
async fn invalid_or_conflicting_results_never_confirm_or_replay_writes() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    let mut expected = 0;
    for envelope in [
        r#"{}"#,
        r#"{"result":null}"#,
        r#"{"result":true}"#,
        r#"{"result":1}"#,
        r#"{"result":"USD"}"#,
        r#"{"result":{"CURRENCY":"CNY"}}"#,
        r#"{"result":"USD","result":"CNY"}"#,
        r#"{"result":"CNY","error":"QUERY_LIMIT_EXCEEDED"}"#,
        r#"{"result":"CNY","error_description":"Access denied."}"#,
    ] {
        raw_reply(&server, "add", add_body(), envelope).await;
        assert!(matches!(
            api.add(&add_fields()).await,
            Err(Error::Protocol(_))
        ));
        expected += 1;
    }
    for envelope in [
        r#"{}"#,
        r#"{"result":null}"#,
        r#"{"result":"true"}"#,
        r#"{"result":1}"#,
        r#"{"result":{}}"#,
        r#"{"result":[]}"#,
        r#"{"result":false,"result":true}"#,
        r#"{"result":true,"error":"QUERY_LIMIT_EXCEEDED"}"#,
        r#"{"result":true,"error":"","error_description":"Access denied."}"#,
    ] {
        raw_reply(
            &server,
            "update",
            json!({"ID":"CNY","fields":{"SORT":0}}),
            envelope,
        )
        .await;
        for action in ["delete", "base.set"] {
            raw_reply(&server, action, json!({"id":"CNY"}), envelope).await;
        }
        assert!(matches!(
            api.update("CNY", &changes()).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(api.delete("CNY").await, Err(Error::Protocol(_))));
        assert!(matches!(api.base_set("CNY").await, Err(Error::Protocol(_))));
        expected += 3;
    }
    assert_eq!(server.received_requests().await.unwrap().len(), expected);
}

#[tokio::test]
async fn only_reads_retry_on_bad_gateway() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    for (action, attempts) in [
        ("fields", 2),
        ("get", 2),
        ("list", 2),
        ("base.get", 2),
        ("add", 1),
        ("update", 1),
        ("delete", 1),
        ("base.set", 1),
    ] {
        Mock::given(method("POST"))
            .and(path(route(action)))
            .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
            .expect(attempts)
            .mount(&server)
            .await;
    }
    for error in [
        api.fields().await.unwrap_err(),
        api.get("CNY").await.unwrap_err(),
        api.list(&Default::default()).await.unwrap_err(),
        api.base_get().await.unwrap_err(),
        api.add(&add_fields()).await.unwrap_err(),
        api.update("CNY", &changes()).await.unwrap_err(),
        api.delete("CNY").await.unwrap_err(),
        api.base_set("CNY").await.unwrap_err(),
    ] {
        assert_eq!(error.api().unwrap().http_status, 502);
    }
}

#[tokio::test]
async fn explicit_limiter_rejection_allows_retry_and_empty_error_code_keeps_description() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.currencies();
    Mock::given(method("POST"))
        .and(path(route("add")))
        .and(body_json(add_body()))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    reply(&server, "add", add_body(), json!({"result":"CNY"})).await;
    assert_eq!(api.add(&add_fields()).await.unwrap(), "CNY");
    Mock::given(method("POST"))
        .and(path(route("delete")))
        .and(body_json(json!({"id":"CNY"})))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({"error":"","error_description":"Access denied."})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let error = api.delete("CNY").await.unwrap_err();
    let rejected = error.api().unwrap();
    assert_eq!(rejected.http_status, 400);
    assert!(rejected.code.is_empty());
    assert_eq!(rejected.description, "Access denied.");
}

#[tokio::test]
async fn nested_localizations_validate_all_language_keys_before_writing() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    for lid in ["EN", "3a", " en", "eng"] {
        let settings = LocalizationFields::new("#");
        let lang = [
            ("en".to_string(), settings.clone()),
            (lid.to_string(), settings),
        ]
        .into_iter()
        .collect::<std::collections::BTreeMap<_, _>>();
        let add = AddFields {
            lang: lang.clone(),
            ..add_fields()
        };
        let patch = UpdateFields {
            lang,
            ..Default::default()
        };
        assert!(matches!(
            client.currencies().add(&add).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            client.currencies().update("EUR", &patch).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

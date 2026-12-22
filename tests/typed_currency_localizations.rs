#![cfg(feature = "typed")]

use std::{collections::BTreeMap, time::Duration};

use bitrix24::typed::currency_localizations::{
    DecimalPlaces, LocalizationFields, ThousandsVariant, YesNo,
};
use bitrix24::{Client, Error, Retry};
use serde_json::{json, value::RawValue, Value};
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

async fn respond(server: &MockServer, action: &str, params: Value, reply: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(format!(
            "/rest/1/test/crm.currency.localizations.{action}.json"
        )))
        .and(body_json(params))
        .respond_with(reply)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn raw(server: &MockServer, action: &str, params: Value, reply: &str) {
    respond(
        server,
        action,
        params,
        ResponseTemplate::new(200).set_body_raw(reply, "application/json"),
    )
    .await;
}

fn patch() -> BTreeMap<String, LocalizationFields> {
    BTreeMap::from([(
        "en".into(),
        LocalizationFields {
            decimals: Some(0),
            ..Default::default()
        },
    )])
}

fn set_body() -> Value {
    json!({"id":"CLF","localizations":{"en":{"DECIMALS":0}}})
}

fn delete_body() -> Value {
    json!({"id":"CLF","lids":["en"]})
}

#[tokio::test]
async fn fields_returns_direct_metadata_including_unknown_codes_and_settings() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    raw(
        &s,
        "fields",
        json!({}),
        r#"{"result":{
        "DECIMALS":{"type":"int","title":"Digits","isRequired":false,"isReadOnly":false,
            "isImmutable":false,"isMultiple":false,"isDynamic":false},
        "FUTURE":{"type":"string","upperName":"FUTURE","settings":{"value":"private-marker"}}
    }}"#,
    )
    .await;
    let fields = c.currency_localizations().fields().await.unwrap();
    let digits = &fields["DECIMALS"];
    assert_eq!(digits.field_type.as_deref(), Some("int"));
    assert_eq!(digits.title.as_deref(), Some("Digits"));
    assert_eq!(digits.is_required, Some(false));
    assert_eq!(digits.is_read_only, Some(false));
    assert_eq!(digits.is_immutable, Some(false));
    assert_eq!(digits.is_multiple, Some(false));
    assert_eq!(digits.is_dynamic, Some(false));
    assert_eq!(fields["FUTURE"].upper_name.as_deref(), Some("FUTURE"));
    assert!(fields["FUTURE"].raw.get().contains("private-marker"));
    assert!(!format!("{fields:?}").contains("private-marker"));
}

#[tokio::test]
async fn get_preserves_language_keys_nulls_unknown_json_and_exact_counts() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.currency_localizations();
    raw(
        &s,
        "get",
        json!({"id":"RUB"}),
        r##"{"result":{
        "en":{"FORMAT_STRING":"&#8381;#","FULL_NAME":"private-marker","DEC_POINT":".",
            "THOUSANDS_SEP":null,"THOUSANDS_VARIANT":"C","DECIMALS":"02","HIDE_ZERO":"Y",
            "EXTRA":{"amount":12345678901234567890.12345678901234567890}},
        "ru":{"THOUSANDS_SEP":"&nbsp;","DECIMALS":0,"HIDE_ZERO":"N"},
        "zz":{"DECIMALS":9007199254740993},
        "br":{"DECIMALS":null,"FULL_NAME":""}
    }}"##,
    )
    .await;
    let rows = api.get("RUB").await.unwrap();
    let en = &rows["en"];
    assert_eq!(en.full_name.as_deref(), Some("private-marker"));
    assert_eq!(en.format_string.as_deref(), Some("&#8381;#"));
    assert_eq!(en.dec_point.as_deref(), Some("."));
    assert_eq!(en.thousands_variant.as_deref(), Some("C"));
    assert_eq!(en.thousands_sep, None);
    assert_eq!(en.decimals, Some(DecimalPlaces(2)));
    assert_eq!(en.hide_zero, Some(YesNo::Yes));
    assert!(en.raw.get().contains(r#""THOUSANDS_SEP":null"#));
    assert!(en.raw.get().contains(r#""DECIMALS":"02""#));
    assert!(en
        .raw
        .get()
        .contains("12345678901234567890.12345678901234567890"));
    assert!(!format!("{rows:?}").contains("private-marker"));
    assert_eq!(rows["ru"].thousands_sep.as_deref(), Some("&nbsp;"));
    assert_eq!(rows["ru"].decimals, Some(DecimalPlaces(0)));
    assert_eq!(rows["ru"].hide_zero, Some(YesNo::No));
    assert_eq!(rows["ru"].full_name, None);
    assert_eq!(rows["zz"].decimals, Some(DecimalPlaces(9007199254740993)));
    assert_eq!(rows["br"].decimals, None);
    assert_eq!(rows["br"].full_name.as_deref(), Some(""));

    raw(&s, "get", json!({"id":"CLF"}), r#"{"result":{}}"#).await;
    assert!(api.get("CLF").await.unwrap().is_empty());
}

#[tokio::test]
async fn set_sends_one_language_map_and_delete_sends_an_ordered_array() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.currency_localizations();
    let en = LocalizationFields {
        full_name: Some("Unit".into()),
        format_string: Some("CLF#VALUE#".into()),
        dec_point: Some(".".into()),
        thousands_variant: Some(ThousandsVariant::Comma),
        decimals: Some(4),
        hide_zero: Some(YesNo::No),
        ..Default::default()
    };
    let exact = "0.123456789012345678901234567890";
    let ru = LocalizationFields {
        format_string: Some("# CLF".into()),
        thousands_variant: Some(ThousandsVariant::Custom),
        thousands_sep: Some("&#8239;".into()),
        hide_zero: Some(YesNo::Yes),
        extra: BTreeMap::from([(
            "FUTURE".into(),
            RawValue::from_string(exact.into()).unwrap(),
        )]),
        ..Default::default()
    };
    let input = BTreeMap::from([("en".into(), en), ("ru".into(), ru)]);
    let body = json!({"id":"CLF","localizations":{
        "en":{"FULL_NAME":"Unit","FORMAT_STRING":"CLF#VALUE#","DEC_POINT":".",
            "THOUSANDS_VARIANT":"C","DECIMALS":4,"HIDE_ZERO":"N"},
        "ru":{"FORMAT_STRING":"# CLF","THOUSANDS_VARIANT":"","THOUSANDS_SEP":"&#8239;",
            "HIDE_ZERO":"Y","FUTURE":serde_json::from_str::<Value>(exact).unwrap()}
    }});
    raw(&s, "set", body, r#"{"result":true}"#).await;
    assert!(api.set("CLF", &input).await.unwrap());
    let calls = s.received_requests().await.unwrap();
    assert!(std::str::from_utf8(&calls[0].body).unwrap().contains(exact));
    raw(
        &s,
        "delete",
        json!({"id":"CLF","lids":["ru","en"]}),
        r#"{"result":true}"#,
    )
    .await;
    assert!(api.delete("CLF", &["ru", "en"]).await.unwrap());
}

#[tokio::test]
async fn false_is_a_result_even_for_empty_collections() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.currency_localizations();
    let no_change = r#"{"result":false}"#;
    raw(&s, "set", set_body(), no_change).await;
    assert!(!api.set("CLF", &patch()).await.unwrap());
    raw(&s, "delete", delete_body(), no_change).await;
    assert!(!api.delete("CLF", &["en"]).await.unwrap());
    raw(&s, "set", json!({"id":"CLF","localizations":{}}), no_change).await;
    assert!(!api.set("CLF", &BTreeMap::new()).await.unwrap());
    raw(&s, "delete", json!({"id":"CLF","lids":[]}), no_change).await;
    assert!(!api.delete("CLF", &[]).await.unwrap());
}

#[tokio::test]
async fn rejects_v3_before_validation_or_http() {
    let s = MockServer::start().await;
    let c = client(&s, true);
    let api = c.currency_localizations();
    for (action, error) in [
        ("fields", api.fields().await.unwrap_err()),
        ("get", api.get("").await.unwrap_err()),
        ("set", api.set("", &patch()).await.unwrap_err()),
        ("delete", api.delete("", &[""]).await.unwrap_err()),
    ] {
        assert!(
            matches!(error, Error::V3Unsupported(name) if name == format!("crm.currency.localizations.{action}"))
        );
    }
    assert!(s.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_params_never_send_even_a_partial_write() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.currency_localizations();
    for id in ["", "   ", "CL", "C1F", "CLF "] {
        assert!(matches!(api.get(id).await, Err(Error::Params(_))));
        assert!(matches!(api.set(id, &patch()).await, Err(Error::Params(_))));
        assert!(matches!(
            api.delete(id, &["en"]).await,
            Err(Error::Params(_))
        ));
    }
    for lid in ["", "ru ", "  ", "3a", "EN"] {
        let mut rows = patch();
        rows.insert(lid.into(), rows["en"].clone());
        assert!(matches!(api.set("CLF", &rows).await, Err(Error::Params(_))));
        assert!(matches!(
            api.delete("CLF", &["en", lid]).await,
            Err(Error::Params(_))
        ));
    }
    for invalid in [
        LocalizationFields {
            format_string: Some("CLF".into()),
            ..Default::default()
        },
        LocalizationFields {
            thousands_sep: Some(String::new()),
            ..Default::default()
        },
        LocalizationFields {
            decimals: Some(4),
            extra: BTreeMap::from([(
                "decimals".into(),
                RawValue::from_string("3".into()).unwrap(),
            )]),
            ..Default::default()
        },
    ] {
        let mut rows = patch();
        rows.insert("ru".into(), invalid);
        assert!(matches!(api.set("CLF", &rows).await, Err(Error::Params(_))));
    }
    assert!(s.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn malformed_or_duplicate_map_entries_are_protocol_errors() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.currency_localizations();
    for result in [
        r#"[]"#,
        r#"null"#,
        r#"{"fields":{"DECIMALS":{"type":"int"}}}"#,
        r#"{"DECIMALS":[]}"#,
        r#"{"DECIMALS":{"title":"Digits"}}"#,
        r#"{"DECIMALS":{"type":"int","isMultiple":"N"}}"#,
        r#"{"DECIMALS":{"type":"int"},"DECIMALS":{"type":"string"}}"#,
    ] {
        raw(
            &s,
            "fields",
            json!({}),
            &format!(r#"{{"result":{result}}}"#),
        )
        .await;
        assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    }
    for result in [
        r#"false"#,
        r#"null"#,
        r#"[{"DECIMALS":2}]"#,
        r#"{"localizations":{"ru":{}}}"#,
        r#"{"ru":null}"#,
        r#"{"ru":[]}"#,
        r#"{"":{}}"#,
        r#"{"ru":{},"ru":{}}"#,
        r#"{"ru":{},"RU":{}}"#,
        r#"[]"#,
        r#"{"ru":{"DECIMALS":3,"DECIMALS":4}}"#,
        r#"{"ru":{"DECIMALS":"3.5"}}"#,
        r#"{"ru":{"DECIMALS":2.5}}"#,
        r#"{"ru":{"DECIMALS":-1}}"#,
        r#"{"ru":{"DECIMALS":"18446744073709551616"}}"#,
        r#"{"ru":{"HIDE_ZERO":true}}"#,
        r#"{"ru":{"THOUSANDS_SEP":false}}"#,
    ] {
        raw(
            &s,
            "get",
            json!({"id":"CLF"}),
            &format!(r#"{{"result":{result}}}"#),
        )
        .await;
        assert!(matches!(api.get("CLF").await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn writes_require_one_unambiguous_boolean_without_replay() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.currency_localizations();
    let replies = [
        r#"{"result":1}"#,
        r#"{"result":"true"}"#,
        r#"{"result":null}"#,
        r#"{"result":{"result":true}}"#,
        r#"{"result":[false]}"#,
        r#"{}"#,
        r#"{"result":false,"result":true}"#,
        r#"{"result":true,"error":"QUERY_LIMIT_EXCEEDED"}"#,
    ];
    for reply in replies {
        raw(&s, "set", set_body(), reply).await;
        assert!(matches!(
            api.set("CLF", &patch()).await,
            Err(Error::Protocol(_))
        ));
        raw(&s, "delete", delete_body(), reply).await;
        assert!(matches!(
            api.delete("CLF", &["en"]).await,
            Err(Error::Protocol(_))
        ));
    }
    assert_eq!(
        s.received_requests().await.unwrap().len(),
        2 * replies.len()
    );
}

#[tokio::test]
async fn only_reads_retry_a_gateway_failure() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.currency_localizations();
    for (action, params) in [
        ("fields", json!({})),
        ("get", json!({"id":"CLF"})),
        ("set", set_body()),
        ("delete", delete_body()),
    ] {
        respond(&s, action, params, ResponseTemplate::new(502)).await;
    }
    raw(
        &s,
        "fields",
        json!({}),
        r#"{"result":{"FULL_NAME":{"type":"string"}}}"#,
    )
    .await;
    raw(
        &s,
        "get",
        json!({"id":"CLF"}),
        r#"{"result":{"en":{"DECIMALS":"4"}}}"#,
    )
    .await;
    api.fields().await.unwrap();
    api.get("CLF").await.unwrap();
    for error in [
        api.set("CLF", &patch()).await.unwrap_err(),
        api.delete("CLF", &["en"]).await.unwrap_err(),
    ] {
        let info = error.api().unwrap();
        assert_eq!((info.http_status, info.attempt), (502, 1));
    }
    assert_eq!(s.received_requests().await.unwrap().len(), 6);
}

#[tokio::test]
async fn explicit_rejection_follows_the_client_retry_and_redaction_policy() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.currency_localizations();
    respond(
        &s,
        "set",
        set_body(),
        ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
    )
    .await;
    raw(&s, "set", set_body(), r#"{"result":true}"#).await;
    assert!(api.set("CLF", &patch()).await.unwrap());
    raw(
        &s,
        "delete",
        delete_body(),
        r#"{"error":"","error_description":"private-marker"}"#,
    )
    .await;
    let error = api.delete("CLF", &["en"]).await.unwrap_err();
    let info = error.api().unwrap();
    assert_eq!(info.code, "");
    assert_eq!(info.description, "private-marker");
    assert!(!format!("{error:?} {error}").contains("private-marker"));
    assert_eq!(s.received_requests().await.unwrap().len(), 3);
}

#![cfg(all(feature = "typed", feature = "oauth"))]

use bitrix24::typed::events::{
    AvailableParams, BindParams, EventType, Handler, Subscription, TestParams,
};
use bitrix24::{Client, Error, Id};
use serde_json::json;
use wiremock::MockServer;

#[tokio::test]
async fn v3_and_webhook_clients_are_rejected_before_http() {
    let server = MockServer::start().await;
    let params = BindParams::new(Subscription::online(
        "ONAPPTEST",
        "https://example.invalid/notify",
    ));
    for (base, v3) in [("/rest/api/1/test/", true), ("/rest/1/test/", false)] {
        let client = Client::builder(format!("{}{base}", server.uri()))
            .allow_http_loopback()
            .build()
            .unwrap();
        let events = client.events();
        for (name, error) in [
            ("event.bind", events.bind(&params).await.unwrap_err()),
            (
                "event.unbind",
                events.unbind(&params.subscription).await.unwrap_err(),
            ),
            ("event.get", events.get().await.unwrap_err()),
            (
                "events",
                events
                    .available(&AvailableParams::default())
                    .await
                    .unwrap_err(),
            ),
            (
                "event.test",
                events.test(&TestParams::marker("run")).await.unwrap_err(),
            ),
        ] {
            if v3 {
                assert!(matches!(error, Error::V3Unsupported(method) if method == name));
            } else {
                assert!(
                    matches!(error, Error::Params(msg) if msg.contains(name) && msg.contains("OAuth"))
                );
            }
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn handler_preserves_missing_fields_zero_ids_and_raw_data() {
    let input = r#"{"event":"ONAPPTEST","handler":null,"offline":0,"auth_type":"0","extra":{"key":"private-marker"}}"#;
    let row: Handler = serde_json::from_str(input).unwrap();
    assert_eq!(row.event.as_deref(), Some("ONAPPTEST"));
    assert_eq!(row.handler, None);
    assert_eq!(row.auth_type, Some(Id(0)));
    assert_eq!(row.connector_id, None);
    assert_eq!(row.event_type, Some(EventType::Online));
    assert_eq!(row.raw.get(), input);
    assert!(!format!("{row:?}").contains("private-marker"));

    let row: Handler = serde_json::from_str(r#"{"auth_type":"15","offline":null}"#).unwrap();
    assert_eq!(row.auth_type, Some(Id(15)));
    assert_eq!(row.event_type, None);
    assert_eq!(row.event, None);
    let row: Handler = serde_json::from_str(r#"{"offline":1,"connector_id":"source"}"#).unwrap();
    assert_eq!(row.event_type, Some(EventType::Offline));
    assert_eq!(row.connector_id.as_deref(), Some("source"));
    assert_eq!(row.auth_type, None);
}

#[test]
fn an_unknown_delivery_mode_does_not_hide_the_rest_of_the_list() {
    let rows: Vec<Handler> = serde_json::from_str(
        r#"[{"event":"ONAPPTEST","offline":2},{"event":"ONAPPTEST","offline":300},{"event":"ONCRMDEALADD","offline":1}]"#,
    )
    .unwrap();
    assert_eq!(rows[0].event_type, Some(EventType::Unknown));
    assert_eq!(rows[0].event.as_deref(), Some("ONAPPTEST"));
    assert!(rows[0].raw.get().contains(r#""offline":2"#));
    assert_eq!(rows[1].event_type, Some(EventType::Unknown));
    assert_eq!(rows[2].event_type, Some(EventType::Offline));
}

#[test]
fn handler_rejects_positional_rows_and_malformed_modes() {
    for invalid in [
        "null",
        "[]",
        r#"["ONAPPTEST"]"#,
        r#"{"event":false}"#,
        r#"{"offline":"1"}"#,
        r#"{"offline":true}"#,
        r#"{"offline":-1}"#,
        r#"{"offline":"offline"}"#,
        r#"{"auth_type":false}"#,
    ] {
        assert!(
            serde_json::from_str::<Handler>(invalid).is_err(),
            "{invalid}"
        );
    }
}

#[test]
fn online_unbind_serializes_zero_as_an_explicit_filter() {
    let url = "https://example.invalid/notify";
    let omitted = json!(Subscription::online("ONAPPTEST", url));
    assert!(omitted.get("auth_type").is_none());
    let explicit = json!(Subscription::online_for_user("ONAPPTEST", url, Id(0)));
    assert_eq!(explicit.get("auth_type"), Some(&json!(0)));
}

#[test]
fn omitted_parameters_stay_absent_and_ids_are_numeric() {
    let online =
        Subscription::online_for_user("ONAPPTEST", "https://example.invalid/notify", Id(15));
    assert_eq!(
        json!(BindParams::new(online)),
        json!({
            "event":"ONAPPTEST", "handler":"https://example.invalid/notify", "auth_type":15, "event_type":"online"
        })
    );
    let offline = Subscription::offline("ONCRMDEALADD");
    assert_eq!(
        json!(offline),
        json!({"event":"ONCRMDEALADD","event_type":"offline"})
    );
    assert_eq!(json!(AvailableParams::default()), json!({}));
    assert_eq!(json!(TestParams::marker("r21")), json!({"marker":"r21"}));
}

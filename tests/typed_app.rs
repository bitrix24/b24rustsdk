#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::application::{Days, Flag, MethodInfo};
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

async fn reply(server: &MockServer, name: &str, body: Value, result: Value) {
    Mock::given(method("POST"))
        .and(path(format!("/rest/1/test/{name}.json")))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "result": result })))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn info_reads_application_and_webhook_shapes() {
    let server = MockServer::start().await;
    let api = client(&server, false);
    let api = api.application();
    reply(
        &server,
        "app.info",
        json!({}),
        json!({"ID":"7","CODE":"local.app","VERSION":1,"STATUS":"L","INSTALLED":true,
               "PAYMENT_EXPIRED":"N","DAYS":null,"LANGUAGE_ID":"ru","LICENSE":"ru_project",
               "LICENSE_TYPE":"project","LICENSE_FAMILY":"project"}),
    )
    .await;
    let app = api.info().await.unwrap();
    assert_eq!(app.id, Some(Id(7)));
    assert_eq!(app.version, Some(Id(1)));
    assert_eq!(app.installed, Some(Flag(true)));
    assert_eq!(app.payment_expired, Some(Flag(false)));
    assert_eq!(app.days, None);
    assert_eq!(app.scope, None);
    reply(
        &server,
        "app.info",
        json!({}),
        json!({"SCOPE":["crm","user"],"LICENSE":"ru_project"}),
    )
    .await;
    let hook = api.info().await.unwrap();
    assert_eq!(
        hook.scope.as_deref(),
        Some(&["crm".into(), "user".into()][..])
    );
    assert_eq!(hook.code, None);
    for value in [
        json!([]),
        json!("x"),
        Value::Null,
        json!({"INSTALLED":"yes"}),
    ] {
        reply(&server, "app.info", json!({}), value).await;
        assert!(api.info().await.is_err());
    }
}

#[tokio::test]
async fn info_reads_portal_number_and_flag_forms() {
    let server = MockServer::start().await;
    let api = client(&server, false);
    let api = api.application();
    let cases = [
        (json!(-3), json!("Y"), -3, true),
        (json!("-3"), json!(1), -3, true),
        (json!(12.0), json!("0"), 12, false),
        (json!(" 14 "), json!(0), 14, false),
        (json!("12.0"), json!("1"), 12, true),
        (json!(0), json!(false), 0, false),
    ];
    for (days, expired, want_days, want_expired) in cases {
        reply(
            &server,
            "app.info",
            json!({}),
            json!({"ID":"7","VERSION":"2","STATUS":"P","DAYS":days,"PAYMENT_EXPIRED":expired}),
        )
        .await;
        let app = api.info().await.unwrap();
        assert_eq!(app.days, Some(Days(want_days)));
        assert_eq!(app.payment_expired, Some(Flag(want_expired)));
        assert_eq!(app.version, Some(Id(2)));
    }
    for days in [
        json!(1.5),
        json!("1.5"),
        json!("x"),
        json!(""),
        json!(true),
        json!([]),
    ] {
        reply(&server, "app.info", json!({}), json!({"DAYS": days})).await;
        assert!(api.info().await.is_err());
    }
    for flag in [json!(2), json!("yes"), json!(-1), json!("y")] {
        reply(&server, "app.info", json!({}), json!({"INSTALLED": flag})).await;
        assert!(api.info().await.is_err());
    }
}

#[tokio::test]
async fn scope_method_and_feature_send_documented_parameters() {
    let server = MockServer::start().await;
    let api = client(&server, false);
    let api = api.application();
    reply(&server, "scope", json!({}), json!(["crm"])).await;
    reply(
        &server,
        "scope",
        json!({"full":true}),
        json!(["crm", "task"]),
    )
    .await;
    assert_eq!(api.scopes(false).await.unwrap(), ["crm"]);
    assert_eq!(api.scopes(true).await.unwrap(), ["crm", "task"]);
    reply(
        &server,
        "method.get",
        json!({"name":"crm.item.list"}),
        json!({"isExisting":true,"isAvailable":false}),
    )
    .await;
    assert_eq!(
        api.method("crm.item.list").await.unwrap(),
        MethodInfo {
            exists: true,
            available: false
        }
    );
    reply(
        &server,
        "feature.get",
        json!({"CODE":"rest_auth_connector"}),
        json!({"value":"Y"}),
    )
    .await;
    reply(
        &server,
        "feature.get",
        json!({"CODE":"other"}),
        json!({"value":"N","lang_selfhosted":"ru"}),
    )
    .await;
    assert!(api.feature("rest_auth_connector").await.unwrap());
    assert!(!api.feature("other").await.unwrap());
}

#[tokio::test]
async fn ambiguous_flags_are_protocol_errors() {
    let server = MockServer::start().await;
    let api = client(&server, false);
    let api = api.application();
    let body = json!({"name":"x.y"});
    for value in [
        json!({"isExisting":false,"isAvailable":true}),
        json!({"isExisting":true}),
        json!({"isExisting":"Y","isAvailable":true}),
        json!([true, true]),
        Value::Null,
    ] {
        reply(&server, "method.get", body.clone(), value).await;
        assert!(matches!(api.method("x.y").await, Err(Error::Protocol(_))));
    }
    for value in [
        json!({"value":true}),
        json!({"value":"y"}),
        json!({}),
        json!(["Y"]),
        json!("Y"),
    ] {
        reply(&server, "feature.get", json!({"CODE":"f"}), value).await;
        assert!(matches!(api.feature("f").await, Err(Error::Protocol(_))));
    }
    for value in [json!({}), json!("crm"), json!([1]), Value::Null] {
        reply(&server, "scope", json!({}), value).await;
        assert!(api.scopes(false).await.is_err());
    }
}

#[tokio::test]
async fn reads_replay_after_an_ambiguous_502() {
    let server = MockServer::start().await;
    let api = client(&server, false);
    let api = api.application();
    for name in ["app.info", "scope", "method.get", "feature.get"] {
        Mock::given(method("POST"))
            .and(path(format!("/rest/1/test/{name}.json")))
            .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
    }
    reply(
        &server,
        "app.info",
        json!({}),
        json!({"LICENSE":"ru_project"}),
    )
    .await;
    reply(&server, "scope", json!({}), json!([])).await;
    reply(
        &server,
        "method.get",
        json!({"name":"profile"}),
        json!({"isExisting":true,"isAvailable":true}),
    )
    .await;
    reply(
        &server,
        "feature.get",
        json!({"CODE":"f"}),
        json!({"value":"N"}),
    )
    .await;
    assert!(api.info().await.unwrap().license.is_some());
    assert!(api.scopes(false).await.unwrap().is_empty());
    assert!(api.method("profile").await.unwrap().available);
    assert!(!api.feature("f").await.unwrap());
    assert_eq!(server.received_requests().await.unwrap().len(), 8);
}

#[tokio::test]
async fn version_and_names_are_checked_before_http() {
    let server = MockServer::start().await;
    let v3 = client(&server, true);
    let api = v3.application();
    for (name, error) in [
        ("app.info", api.info().await.unwrap_err()),
        ("scope", api.scopes(true).await.unwrap_err()),
        ("method.get", api.method("").await.unwrap_err()),
        ("feature.get", api.feature("").await.unwrap_err()),
    ] {
        assert!(matches!(error, Error::V3Unsupported(method) if method == name));
    }
    let v1 = client(&server, false);
    let api = v1.application();
    for error in [
        api.method(" ").await.unwrap_err(),
        api.feature("").await.unwrap_err(),
    ] {
        assert!(matches!(error, Error::Params(_)));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[cfg(feature = "oauth")]
#[tokio::test]
async fn options_and_placements_need_an_oauth_session_before_http() {
    use bitrix24::typed::options::Options;
    use bitrix24::typed::placements::{BindParams, ListParams, UnbindParams};

    let server = MockServer::start().await;
    let options = Options::from_iter([("mode".into(), json!("daily"))]);
    let bind = BindParams::new("CRM_DEAL_DETAIL_TAB", "https://example.invalid/tab");
    let unbind = UnbindParams::handler("CRM_DEAL_DETAIL_TAB", "https://example.invalid/tab");
    for v3 in [true, false] {
        let client = client(&server, v3);
        let store = client.options();
        let placements = client.placements();
        for (name, error) in [
            ("app.option.get", store.app_get(None).await.unwrap_err()),
            ("app.option.set", store.app_set(&options).await.unwrap_err()),
            (
                "user.option.get",
                store.user_get(Some("mode")).await.unwrap_err(),
            ),
            (
                "user.option.set",
                store.user_set(&options).await.unwrap_err(),
            ),
            (
                "placement.list",
                placements.list(&ListParams::default()).await.unwrap_err(),
            ),
            ("placement.get", placements.get().await.unwrap_err()),
            ("placement.bind", placements.bind(&bind).await.unwrap_err()),
            (
                "placement.unbind",
                placements.unbind(&unbind).await.unwrap_err(),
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

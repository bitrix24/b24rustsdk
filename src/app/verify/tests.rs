use super::*;
use serde_json::{json, Value};
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

async fn setup() -> (Verifier, MockServer, MockServer) {
    let ru = MockServer::start().await;
    let global = MockServer::start().await;
    let mut verifier = Verifier::new("app").unwrap();
    assert_eq!(
        verifier.origins,
        [Region::Ru.origin(), Region::Global.origin()]
    );
    verifier.origins = [ru.uri(), global.uri()];
    (verifier, ru, global)
}

fn success() -> Value {
    json!({"result": {
        "client_id": "app", "user_id": 42, "scope":"crm,user",
        "install": {
            "member_id": "member", "client_endpoint":"https://Portal.Example/rest/",
            "installed":"Y", "status":"L"
        }
    }})
}

async fn respond(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/rest/app.info"))
        .respond_with(response)
        .mount(server)
        .await;
}

fn page() -> AppRequest {
    AppRequest::parse(
        "DOMAIN=portal.example&LANG=en",
        "application/x-www-form-urlencoded",
        b"AUTH_ID=access%2Bmarker%26value&REFRESH_ID=refresh-marker&member_id=member&APPLICATION_TOKEN=event-marker",
    ).unwrap()
}

fn event(name: &str, token: &str) -> AppEvent {
    let body = json!({"event":name,"auth":{
        "domain":"portal.example", "member_id":"member", "access_token":"access-marker",
        "application_token":token, "user_id":"42", "client_endpoint":"https://portal.example/rest"
    }});
    AppEvent::parse("application/json", &serde_json::to_vec(&body).unwrap()).unwrap()
}

#[tokio::test]
async fn page_uses_only_trusted_regions_and_only_posts_access_token() {
    for (hint, global_first, code) in [
        ("https://OAUTH.BITRIX.INFO/rest", true, "NO_AUTH_FOUND"),
        (
            "https://oauth.bitrix.info/rest/?x=y",
            false,
            "invalid_token",
        ),
        ("https://untrusted.example/rest/", false, "invalid_token"),
    ] {
        let (verifier, ru, global) = setup().await;
        let (first, second) = if global_first {
            (&global, &ru)
        } else {
            (&ru, &global)
        };
        respond(
            first,
            ResponseTemplate::new(401).set_body_json(json!({"error":code})),
        )
        .await;
        respond(second, ResponseTemplate::new(200).set_body_json(success())).await;
        let mut page = page();
        page.auth.server_endpoint = hint.into();
        let verified = verifier.verify_page(page).await.unwrap();
        let info = verified.info().unwrap();
        assert_eq!(info.client_id, "app");
        assert_eq!(info.user_id, Some(Id(42)));
        assert_eq!(info.domain, "Portal.Example");
        assert!(info.installed);
        assert_eq!(matches!(info.region, Region::Ru), global_first);
        assert!(!format!("{verified:?} {info:?}").contains("marker"));
        for server in [&ru, &global] {
            let requests = server.received_requests().await.unwrap();
            assert_eq!(requests.len(), 1);
            let request = &requests[0];
            assert_eq!(request.url.path(), "/rest/app.info");
            assert!(request.url.query().is_none());
            assert_eq!(request.body, b"auth=access%2Bmarker%26value");
        }
    }
}

#[tokio::test]
async fn only_an_explicit_unknown_token_allows_a_second_attempt() {
    for (status, code) in [
        (401, "expired_token"),
        (401, "denied"),
        (401, ""),
        (403, "insufficient_scope"),
        (429, "QUERY_LIMIT_EXCEEDED"),
        (503, "NO_AUTH_FOUND"),
        (200, "response-marker"),
        (307, "invalid_token"),
    ] {
        let (verifier, ru, global) = setup().await;
        respond(
            &ru,
            ResponseTemplate::new(status)
                .insert_header("Location", global.uri().as_str())
                .set_body_json(json!({"error":code,"error_description":"response-marker"})),
        )
        .await;
        let err = verifier.verify_page(page()).await.unwrap_err();
        if code == "expired_token" {
            assert_eq!(err, AppError::ExpiredToken);
        }
        assert!(!format!("{err} {err:?}").contains("marker"));
        assert_eq!(ru.received_requests().await.unwrap().len(), 1);
        assert!(global.received_requests().await.unwrap().is_empty());
    }

    let (verifier, ru, global) = setup().await;
    for server in [&ru, &global] {
        respond(
            server,
            ResponseTemplate::new(200).set_body_json(json!({"error":"invalid_token"})),
        )
        .await;
    }
    assert_eq!(
        verifier.verify_page(page()).await.unwrap_err(),
        AppError::UnknownToken
    );
    for server in [&ru, &global] {
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn app_info_must_identify_the_expected_portal_and_app() {
    for (pointer, wrong) in [
        ("/result/client_id", json!("another")),
        ("/result/user_id", json!(0)),
        ("/result/install/member_id", json!("another")),
        (
            "/result/install/client_endpoint",
            json!("https://other.example/rest/"),
        ),
        (
            "/result/install/client_endpoint",
            json!("https://portal.example:443/rest/"),
        ),
        (
            "/result/install/client_endpoint",
            json!("https://portal.example/custom/rest/"),
        ),
        ("/result/install/client_endpoint", Value::Null),
    ] {
        let (verifier, ru, global) = setup().await;
        let mut result = success();
        *result.pointer_mut(pointer).unwrap() = wrong;
        respond(&ru, ResponseTemplate::new(200).set_body_json(result)).await;
        let mut page = page();
        page.auth.client_endpoint = "https://portal.example/rest".into();
        assert!(verifier.verify_page(page).await.is_err(), "{pointer}");
        assert_eq!(ru.received_requests().await.unwrap().len(), 1);
        assert!(global.received_requests().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn malformed_or_oversized_app_info_never_switches_regions() {
    for body in [
        "invalid".to_owned(),
        "{}".to_owned(),
        format!("{}{}", success(), " ".repeat(MAX_BODY_BYTES)),
        json!({"result":{"client_id":"app","install":{"member_id":"member"}}}).to_string(),
    ] {
        let (verifier, ru, global) = setup().await;
        respond(&ru, ResponseTemplate::new(200).set_body_string(body)).await;
        assert_eq!(
            verifier.verify_page(page()).await.unwrap_err(),
            AppError::InvalidInfo
        );
        assert_eq!(ru.received_requests().await.unwrap().len(), 1);
        assert!(global.received_requests().await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn install_reinstall_and_rotate_only_after_app_info() {
    let (verifier, ru, global) = setup().await;
    respond(&ru, ResponseTemplate::new(200).set_body_json(success())).await;
    let install = verifier
        .verify_event(event("ONAPPINSTALL", "initial"), None)
        .await
        .unwrap();
    let first = install.replacement().unwrap();
    assert_eq!(first.application_token, "initial");
    assert_eq!(first.client_endpoint, "https://Portal.Example/rest/");

    let reinstalled = verifier
        .verify_event(event("ONAPPINSTALL", "second"), Some(&first))
        .await
        .unwrap()
        .replacement()
        .unwrap();
    let rotated = verifier
        .verify_event(event("ONAPPUPDATE", "third"), Some(&reinstalled))
        .await
        .unwrap()
        .replacement()
        .unwrap();
    assert_eq!(reinstalled.application_token, "second");
    assert_eq!(rotated.application_token, "third");
    assert!(verifier
        .verify_event(event("ONCRMDEALUPDATE", "second"), Some(&rotated))
        .await
        .is_err());
    let uninstall = AppEvent::parse(
        "application/x-www-form-urlencoded",
        b"event=ONAPPUNINSTALL&auth[member_id]=member&auth[application_token]=third&data[CLEAN]=1",
    )
    .unwrap();
    let verified = verifier
        .verify_event(uninstall, Some(&rotated))
        .await
        .unwrap();
    assert_eq!(verified.get().kind(), EventKind::Uninstall);
    assert!(verified.replacement().is_none());
    assert_eq!(ru.received_requests().await.unwrap().len(), 3);
    assert!(global.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn incomplete_or_unconfirmed_rotation_preserves_the_current_record() {
    let (verifier, ru, global) = setup().await;
    let mut result = success();
    result["result"]["install"]["member_id"] = json!("other");
    respond(&ru, ResponseTemplate::new(200).set_body_json(result)).await;
    let saved = Installation {
        client_id: "app".into(),
        member_id: "member".into(),
        domain: "portal.example".into(),
        client_endpoint: "https://portal.example/rest/".into(),
        application_token: "initial".into(),
    };
    let update = || event("ONAPPUPDATE", "replacement");
    assert_eq!(
        verifier.verify_event(update(), None).await.unwrap_err(),
        AppError::NoInstallation
    );
    for field in [
        "domain",
        "access_token",
        "client_endpoint",
        "member_id",
        "application_token",
        "client_id",
    ] {
        let mut event = update();
        match field {
            "domain" => event.auth.domain.clear(),
            "access_token" => event.auth.access_token.clear(),
            "client_endpoint" => event.auth.client_endpoint.clear(),
            "member_id" => event.auth.member_id = "other".into(),
            "client_id" => event.auth.client_id = "other".into(),
            _ => event.auth.application_token.clear(),
        }
        assert!(verifier.verify_event(event, Some(&saved)).await.is_err());
    }
    assert!(ru.received_requests().await.unwrap().is_empty());
    assert_eq!(
        verifier
            .verify_event(update(), Some(&saved))
            .await
            .unwrap_err(),
        AppError::Mismatch("member_id")
    );
    assert_eq!(saved.application_token, "initial");
    assert_eq!(ru.received_requests().await.unwrap().len(), 1);
    assert!(global.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn transport_failure_and_invalid_endpoint_never_fall_back() {
    let (mut verifier, ru, global) = setup().await;
    for endpoint in [
        "http://portal.example/rest/",
        "https://portal.example/rest/?x=1",
        "https://portal.example/rest/#note",
        "https://user@portal.example/rest/",
        "https://portal.example/../rest/",
        "https://portal.example/rest/api/",
        "https://another.example/rest/",
    ] {
        let mut page = page();
        page.auth.client_endpoint = endpoint.into();
        assert!(verifier.verify_page(page).await.is_err());
    }
    assert!(ru.received_requests().await.unwrap().is_empty());
    // A closed loopback listener causes a real local connection failure.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    verifier.origins[0] = format!("http://{}", listener.local_addr().unwrap());
    drop(listener);
    assert_eq!(
        verifier.verify_page(page()).await.unwrap_err(),
        AppError::Unavailable
    );
    assert!(global.received_requests().await.unwrap().is_empty());
}

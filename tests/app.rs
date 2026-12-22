#![cfg(feature = "app")]

use bitrix24::app::{
    AppError, AppEvent, AppRequest, EventKind, Installation, Verifier, MAX_BODY_BYTES,
};
use serde_json::json;

const FORM: &str = "application/x-www-form-urlencoded; charset=UTF-8";
const JSON: &str = "application/json";

fn saved() -> Installation {
    Installation {
        client_id: "test-app".into(),
        member_id: "member".into(),
        domain: "portal.example".into(),
        client_endpoint: "https://portal.example/rest/".into(),
        application_token: "event-marker".into(),
    }
}

#[test]
fn page_reads_only_four_query_fields_and_body_wins() {
    let query = "DOMAIN=portal.example&PROTOCOL=1&LANG=en&APP_SID=sid-marker&member_id=ignored&\
        AUTH_ID=ignored&REFRESH_ID=ignored&SERVER_ENDPOINT=ignored&APPLICATION_TOKEN=ignored&\
        CLIENT_ENDPOINT=ignored&PLACEMENT=ignored";
    let page = AppRequest::parse(
        query,
        FORM,
        b"LANG=de&AUTH_ID=access%2Bmarker&AUTH_EXPIRES=3600",
    )
    .unwrap();
    assert_eq!(page.auth.domain, "portal.example");
    assert_eq!(page.protocol, "1");
    assert_eq!(page.lang, "de");
    assert_eq!(page.app_sid, "sid-marker");
    assert_eq!(page.auth.access_token, "access+marker");
    assert_eq!(page.auth.expires_in, "3600");
    assert!(page.auth.refresh_token.is_empty());
    assert!(page.auth.application_token.is_empty());
    assert!(page.auth.server_endpoint.is_empty());
    assert!(page.auth.client_endpoint.is_empty());
    assert!(page.auth.member_id.is_empty());
    assert!(page.placement.is_empty());
    assert!(!format!("{page:?} {:?}", page.auth).contains("marker"));
    assert!(AppRequest::parse(query, FORM, b"member_id=member").is_err());
    let page = AppRequest::parse(query, JSON, br#"{"DOMAIN":"body.example:443","AUTH_ID":"body","REFRESH_ID":"refresh","member_id":"member"}"#).unwrap();
    assert_eq!(page.auth.domain, "body.example:443");
    assert_eq!(page.auth.refresh_token, "refresh");
    assert_eq!(page.auth.member_id, "member");
}

#[test]
fn invalid_domain_and_ambiguous_fields_fail_without_echoing_values() {
    for domain in [
        "",
        "http://portal.example",
        "host/a",
        "user@host",
        "host?x",
        "host:0",
        "host:65536",
        "two..labels",
        "host%23fragment",
    ] {
        assert!(AppRequest::parse(&format!("DOMAIN={domain}"), FORM, b"AUTH_ID=access").is_err());
    }
    for body in [
        "event=x&auth[application_token]=marker&auth[application_token]=again",
        "event=x&auth=marker&auth[domain]=y",
        "event=x&auth[member_id]=marker&auth[member_id][sub]=test",
        "event=x&auth[member_id]=marker&data[bad=1",
    ] {
        let error = AppEvent::parse(FORM, body.as_bytes()).unwrap_err();
        assert!(!format!("{error} {error:?}").contains("marker"));
    }
    assert!(AppEvent::parse(
        JSON,
        br#"{"event":"x","auth":{"member_id":"a","member_id":"b"}}"#
    )
    .is_err());
    assert!(AppEvent::parse("text/plain", b"event=x").is_err());
}

#[test]
fn one_mib_limit_applies_before_decoding_either_format() {
    let mut body = br#"{"event":"x","auth":{}}"#.to_vec();
    body.resize(MAX_BODY_BYTES, b' ');
    assert!(AppEvent::parse(JSON, &body).is_ok());
    body.push(b' ');
    for media in [JSON, FORM] {
        assert_eq!(
            AppEvent::parse(media, &body).unwrap_err(),
            AppError::TooLarge
        );
        assert_eq!(
            AppRequest::parse("", media, &body).unwrap_err(),
            AppError::TooLarge
        );
    }
}

#[test]
fn php_form_and_json_keep_payloads_and_auth_separate() {
    let event = AppEvent::parse(
        FORM,
        b"event=ONCRMDEALADD&event_handler_id=5&ts=12&\
        auth%5Bmember_id%5D=member&auth[application_token]=event%2Bmarker&\
        data[FIELDS][ID]=9&data[tags][]=A%26B&data[tags][]=C+D&data[auth][member_id]=other",
    )
    .unwrap();
    assert_eq!(event.kind(), EventKind::Other);
    assert_eq!(event.auth.member_id, "member");
    assert_eq!(event.auth.application_token, "event+marker");
    assert_eq!(event.data["FIELDS"]["ID"], "9");
    assert_eq!(event.data["tags"], json!(["A&B", "C D"]));
    assert!(!format!("{event:?} {:?}", event.auth).contains("marker"));

    let json = br#"{"event":"ONAPPINSTALL","ts":12,"event_handler_id":5,
        "auth":{"member_id":"member","access_token":"marker","expires_in":3600,"user_id":"7"},
        "data":{"VERSION":3,"ACTIVE":"Y"}}"#;
    let install = AppEvent::parse("Application/vendor+json; charset=utf-8", json).unwrap();
    assert_eq!(install.kind(), EventKind::Install);
    assert_eq!(install.ts, "12");
    assert_eq!(install.event_handler_id, "5");
    assert_eq!(install.auth.expires_in, "3600");
    assert_eq!(install.auth.user_id, Some(bitrix24::Id(7)));
    assert_eq!(install.data["VERSION"], 3);
}

fn event(name: &str, token: &str) -> AppEvent {
    let body = json!({"event":name, "auth":{"member_id":"member","application_token":token}});
    AppEvent::parse(JSON, &serde_json::to_vec(&body).unwrap()).unwrap()
}

#[tokio::test]
async fn ordinary_events_and_uninstall_need_only_the_correct_saved_identity_and_token() {
    let verifier = Verifier::new("test-app").unwrap();
    let current = saved();
    for name in ["ONCRMDEALADD", "ONAPPUNINSTALL"] {
        let result = verifier
            .verify_event(event(name, "event-marker"), Some(&current))
            .await
            .unwrap();
        assert_eq!(result.get().event, name);
        assert!(result.info().is_none());
        assert!(result.replacement().is_none());
        assert!(!format!("{current:?} {result:?}").contains("marker"));
        for token in ["", " ", "event-markex", "event-marker-extra"] {
            assert!(verifier
                .verify_event(event(name, token), Some(&current))
                .await
                .is_err());
        }
        assert_eq!(
            verifier
                .verify_event(event(name, "event-marker"), None)
                .await
                .unwrap_err(),
            AppError::NoInstallation
        );
    }
    for wrong in [
        Installation {
            member_id: "other".into(),
            ..saved()
        },
        Installation {
            client_id: "other".into(),
            ..saved()
        },
        Installation {
            application_token: "".into(),
            ..saved()
        },
    ] {
        assert!(verifier
            .verify_event(event("ONAPPUNINSTALL", "event-marker"), Some(&wrong))
            .await
            .is_err());
    }
    for field in ["domain", "client_endpoint", "client_id"] {
        let mut callback = event("ONCRMDEALADD", "event-marker");
        match field {
            "domain" => callback.auth.domain = "other.example".into(),
            "client_endpoint" => {
                callback.auth.client_endpoint = "https://other.example/rest/".into()
            }
            _ => callback.auth.client_id = "other".into(),
        }
        assert!(verifier
            .verify_event(callback, Some(&current))
            .await
            .is_err());
    }
}

#[tokio::test]
async fn lifecycle_events_cannot_use_the_ordinary_event_path() {
    let current = saved();
    let verifier = Verifier::new("test-app").unwrap();
    for name in ["ONAPPINSTALL", "onappinstall", "ONAPPUPDATE", "onappupdate"] {
        assert!(verifier
            .verify_event(event(name, "event-marker"), Some(&current))
            .await
            .is_err());
    }
    assert!(Verifier::new(" ").is_err());
}

#[test]
fn indexed_form_data_preserves_lists_and_sparse_keys() {
    let event = AppEvent::parse(
        FORM,
        b"event=x&auth[member_id]=member&data[items][1][ID]=b&\
        data[items][0][ID]=a&data[by_id][99999999999]=value",
    )
    .unwrap();
    assert_eq!(event.data["items"], json!([{"ID":"a"}, {"ID":"b"}]));
    assert_eq!(event.data["by_id"]["99999999999"], "value");
    assert!(AppEvent::parse(JSON, br#"{"event":"x","auth":[]}"#).is_err());
    assert!(AppEvent::parse(JSON, br#"["x",{},null,"",""]"#).is_err());
}

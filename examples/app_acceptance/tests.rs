use super::*;
use bitrix24::oauth::{StoreError, TokenStore};
use serde_json::json;
use std::path::PathBuf;

struct File(PathBuf);
impl Drop for File {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
fn fixture() -> (App, File) {
    let cfg = Config {
        host: "test.example".into(),
        origin: "https://handler.example".into(),
        id: "app".into(),
        secret: "fixture".into(),
        region: Region::Ru,
    };
    let file = File(env::temp_dir().join(format!(
        "b24-{}.sealed",
        URL_SAFE_NO_PAD.encode(random::<16>().unwrap())
    )));
    let vault = Arc::new(Vault::open(file.0.clone(), &cfg, &[1; 32]).unwrap());
    vault
        .change(|s| {
            s.member = "member".into();
            s.ready = true;
            s.event_token = "synthetic-event".into();
            Ok(())
        })
        .unwrap();
    (
        App {
            cfg,
            vault,
            login: None,
            blocked: false,
        },
        file,
    )
}
fn pair() -> TokenSet {
    TokenSet {
        access_token: "fixture-access".into(),
        refresh_token: "fixture-refresh".into(),
        client_endpoint: "https://test.example/rest/".into(),
        member_id: "member".into(),
        user_id: bitrix24::Id(1),
        expires_in: None,
        expires: None,
        scope: "user_brief".into(),
    }
}
#[test]
fn trusted_origins_are_distinct_and_do_not_include_paths_or_credentials() {
    let (mut app, _file) = fixture();
    app.cfg.validate().unwrap();
    for input in [
        "http://handler.example",
        "https://handler.example/a",
        "https://handler.example?x",
        "https://user@handler.example",
        "https://test.example",
    ] {
        app.cfg.origin = input.into();
        assert!(app.cfg.validate().is_err());
    }
    app.cfg.origin = "https://handler.example".into();
    for bad in [
        "bitrix24.team",
        "sub.bitrix24.team",
        "test.example/",
        "test.example:1234",
        "bad?x",
        "site@host.example",
    ] {
        app.cfg.host = bad.into();
        assert!(app.cfg.validate().is_err());
    }
}
#[test]
fn one_time_callback_is_scoped_and_expires() {
    let (mut app, _file) = fixture();
    let url = app.begin().unwrap();
    let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;
    let query = format!("domain=test.example&member_id=member&state={state}&code=fake");
    for invalid in [
        query.replace("test.example", "other.example"),
        query.replace("=member", "=other"),
        query.replace(state.as_ref(), "wrong"),
        format!("{query}&code=other"),
    ] {
        assert!(app.consume_code(&invalid).is_err());
    }
    assert_eq!(app.consume_code(&query).unwrap(), "fake");
    assert!(app.consume_code(&query).is_err());
    app.login = Some((
        state.into_owned(),
        Instant::now() - Duration::from_secs(301),
    ));
    assert!(app.consume_code(&query).is_err());
}

#[tokio::test]
async fn vault_reloads_only_for_the_same_client_region_portal_and_key() {
    let (mut app, file) = fixture();
    app.vault
        .change(|s| {
            s.grant = Some(pair());
            Ok(())
        })
        .unwrap();
    app.vault.before_refresh(0).await.unwrap();
    assert!(app.session().await.is_err());
    let blocked = Vault::open(file.0.clone(), &app.cfg, &[1; 32]).unwrap();
    assert!(blocked.load().await.is_err());
    assert_eq!(blocked.before_refresh(0).await, Err(StoreError::Conflict));
    let mut next = pair();
    next.refresh_token = "rotated-fixture".into();
    app.vault.save(0, &next).await.unwrap();
    assert_eq!(app.vault.save(0, &next).await, Err(StoreError::Conflict));
    let raw = std::fs::read(&file.0).unwrap();
    assert!(!String::from_utf8_lossy(&raw).contains("rotated-fixture"));
    let load = |cfg: &Config, key: u8| Vault::open(file.0.clone(), cfg, &[key; 32]);
    let reopened = load(&app.cfg, 1).unwrap();
    let (version, restored) = reopened.load().await.unwrap();
    assert_eq!(version, 1);
    assert_eq!(restored.refresh_token, next.refresh_token);
    assert!(!reopened.read().unwrap().rotating);
    assert!(load(&app.cfg, 2).is_err());
    app.cfg.region = Region::Global;
    assert!(load(&app.cfg, 1).is_err());
    app.cfg.region = Region::Ru;
    app.cfg.id = "other".into();
    assert!(load(&app.cfg, 1).is_err());
    app.cfg.id = "app".into();
    app.cfg.host = "other.example".into();
    assert!(load(&app.cfg, 1).is_err());
}
fn event(name: &str, token: &str, marker: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({"event":name,"auth":{"domain":"test.example","member_id":"member","application_token":token},"data":{"QUERY":{"marker":marker}}})).unwrap()
}

#[tokio::test]
async fn only_a_verified_matching_delivery_consumes_a_pending_marker() {
    let (mut app, _file) = fixture();
    app.vault
        .change(|s| {
            s.pending = Some("pending".into());
            Ok(())
        })
        .unwrap();
    let mime = "application/json";
    for invalid in [
        event("ONAPPTEST", "wrong", "pending"),
        event("ONOTHER", "synthetic-event", "pending"),
        event("ONAPPTEST", "synthetic-event", "wrong"),
    ] {
        assert!(app.event(mime, &invalid).await.is_err());
        assert!(app.vault.read().unwrap().pending.is_some());
    }
    let body=b"event=ONAPPTEST&auth[domain]=test.example&auth[member_id]=member&auth[application_token]=synthetic-event&data[QUERY][marker]=pending";
    let form = "application/x-www-form-urlencoded";
    app.event(form, body).await.unwrap();
    assert!(app.vault.read().unwrap().pending.is_none());
    assert!(app.event(form, body).await.is_err());
}

#[tokio::test]
async fn verified_uninstall_deactivates_the_grant_across_restart() {
    let (mut app, file) = fixture();
    app.vault
        .change(|s| {
            s.grant = Some(pair());
            s.owned.push("ONAPPTEST".into());
            Ok(())
        })
        .unwrap();
    let mime = "application/json";
    assert!(app
        .event(mime, &event("ONAPPUNINSTALL", "other", ""))
        .await
        .is_err());
    assert!(app.vault.load().await.is_ok());
    // Uninstall carries the installation token, no access or refresh tokens.
    app.event("application/x-www-form-urlencoded",
        b"event=ONAPPUNINSTALL&event_handler_id=2&data%5BCLEAN%5D=1&auth%5Bdomain%5D=test.example&auth%5Bmember_id%5D=member&auth%5Bapplication_token%5D=synthetic-event")
        .await
        .unwrap();
    assert!(app.session().await.is_err());
    let vault = Vault::open(file.0.clone(), &app.cfg, &[1; 32]).unwrap();
    assert!(vault.load().await.is_err());
    let s = vault.read().unwrap();
    assert!(s.removed && s.event_token.is_empty() && s.member.is_empty() && s.owned.is_empty());
}

#[tokio::test]
async fn loopback_http_routes_and_confirms_delivery_before_removal() {
    let (app, _file) = fixture();
    app.vault
        .change(|s| {
            s.pending = Some("tag".into());
            Ok(())
        })
        .unwrap();
    let vault = app.vault.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let server = tokio::spawn(async move {
        let shared = Arc::new(tokio::sync::Mutex::new(app));
        for _ in 0..5 {
            let (tcp, _) = listener.accept().await.unwrap();
            server::connection(shared.clone(), tcp).await;
        }
    });
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let begin = || http.get(format!("{base}/begin"));
    assert_eq!(
        begin()
            .header("Host", "handler.example")
            .send()
            .await
            .unwrap()
            .status(),
        404
    );
    let login = begin().header("Host", BIND).send().await.unwrap();
    assert_eq!(login.status(), 302);
    assert_eq!(login.headers()["cache-control"], "no-store");
    let post = |name, token| {
        http.post(format!("{base}/events"))
            .header("Host", "handler.example")
            .header("Content-Type", "application/json")
            .body(event(name, token, "tag"))
    };
    assert_eq!(
        post("ONAPPTEST", "other").send().await.unwrap().status(),
        403
    );
    assert!(vault.read().unwrap().pending.is_some());
    assert_eq!(
        post("ONAPPTEST", "synthetic-event")
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert!(vault.read().unwrap().pending.is_none());
    assert_eq!(
        post("ONAPPUNINSTALL", "synthetic-event")
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert!(vault.read().unwrap().removed);
    server.await.unwrap();
}

#[tokio::test]
async fn equivalent_portal_addresses_survive_restart_but_other_endpoints_do_not() {
    let (mut app, _file) = fixture();
    let url = app.begin().unwrap();
    let state = url.query_pairs().find(|(k, _)| k == "state").unwrap().1;
    let query = format!("domain=Test.Example&member_id=member&state={state}&code=fake");
    app.consume_code(&query).unwrap();
    let mut grant = pair();
    grant.client_endpoint = "https://Test.Example/rest".into();
    app.vault
        .change(|s| {
            s.grant = Some(grant);
            Ok(())
        })
        .unwrap();
    app.session().await.unwrap();
    for other in [
        "http://test.example/rest/",
        "https://other.example/rest",
        "https://test.example/rest/api/",
        "https://test.example/REST",
        "https://test.example/rest?a=1",
        "https://user@test.example/rest",
    ] {
        assert!(!app.cfg.matches_endpoint(other));
    }
}

#[tokio::test]
async fn incomplete_install_and_pending_delivery_prevent_early_actions() {
    let (mut app, _file) = fixture();
    app.vault
        .change(|s| {
            s.ready = false;
            Ok(())
        })
        .unwrap();
    assert!(app.begin().is_err());
    app.vault
        .change(|s| {
            s.ready = true;
            s.pending = Some("waiting".into());
            Ok(())
        })
        .unwrap();
    for cmd in ["unbind", "unbind-test"] {
        assert_eq!(app.command(cmd).await, Err("test delivery still pending"));
        assert!(!selected_event(cmd, "ONAPPUNINSTALL"));
        assert!(selected_event(cmd, "ONAPPTEST"));
    }
    assert!(selected_event("unbind", "ONAPPUPDATE"));
    assert!(!selected_event("unbind-test", "ONAPPUPDATE"));
}

#[test]
fn uninstall_checkpoint_requires_both_owned_online_handlers_and_no_test() {
    let url = "https://handler.example/events";
    let rows: Vec<Handler> = serde_json::from_value(json!([
        {"event":"ONAPPUPDATE","handler":url,"auth_type":1,"offline":0},
        {"event":"onappuninstall","handler":url,"auth_type":"1","offline":0}
    ]))
    .unwrap();
    let owned = ["ONAPPUPDATE".into(), "ONAPPUNINSTALL".into()];
    let check = |rows: &[Handler]| check_uninstall(rows, &owned, url, bitrix24::Id(1));
    check(&rows).unwrap();
    assert!(check(&rows[..1]).is_err());
    assert!(check_uninstall(&rows, &owned[..1], url, bitrix24::Id(1)).is_err());
    assert!(check_uninstall(&rows, &owned, url, bitrix24::Id(2)).is_err());
    assert!(check_uninstall(&rows, &owned, "other", bitrix24::Id(1)).is_err());
    let mut changed = rows.clone();
    changed[1].event_type = Some(EventType::Offline);
    assert!(check(&changed).is_err());
    let mut extra = rows.clone();
    extra.push(rows[1].clone());
    assert!(check(&extra).is_err());
    extra[2].event = None;
    assert!(check(&extra).is_err());
    extra[2].event = Some("ONAPPTEST".into());
    assert!(check(&extra).is_err());
}

#[tokio::test]
async fn explicit_v3_probe_only_selects_one_id() {
    use wiremock::{
        matchers::{body_json, method, path},
        Mock, MockServer, ResponseTemplate,
    };
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/api/1/test/", server.uri()))
        .http_builder(reqwest::Client::builder().no_proxy())
        .allow_http_loopback()
        .build()
        .unwrap();
    for (items, valid) in [
        (json!([]), true),
        (json!([{"id":"24"}]), true),
        (json!([{"id":0}]), false),
        (json!([{}]), false),
        (json!([{"id":1},{"id":2}]), false),
    ] {
        server.reset().await;
        Mock::given(method("POST"))
            .and(path("/rest/api/1/test/crm.deal.list"))
            .and(body_json(
                json!({"select":["id"],"pagination":{"page":1,"limit":1}}),
            ))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({"result":{"items":items}})),
            )
            .expect(1)
            .mount(&server)
            .await;
        assert_eq!(probe_v3(&client).await.is_ok(), valid);
        server.verify().await;
    }
}

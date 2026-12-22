use super::*;
use serde_json::json;
use std::sync::{
    atomic::{AtomicBool, AtomicUsize, Ordering},
    Arc, Mutex,
};
use wiremock::{
    matchers::{body_partial_json, path, query_param},
    Mock, MockServer, ResponseTemplate,
};

struct Store {
    saved: Mutex<(u64, TokenSet)>,
    fail: AtomicBool,
    saves: AtomicUsize,
    reject_rotation: AtomicBool,
    attempts: AtomicUsize,
}
impl TokenStore for Store {
    fn load(&self) -> StoreFuture<'_, (u64, TokenSet)> {
        Box::pin(async { Ok(self.saved.lock().unwrap().clone()) })
    }
    fn before_refresh(&self, expected: u64) -> StoreFuture<'_, ()> {
        Box::pin(async move {
            self.attempts.fetch_add(1, Ordering::Relaxed);
            if self.reject_rotation.load(Ordering::Relaxed) {
                return Err(StoreError::Unavailable);
            }
            assert_eq!(expected, self.saved.lock().unwrap().0);
            Ok(())
        })
    }
    fn save<'a>(&'a self, expected: u64, pair: &'a TokenSet) -> StoreFuture<'a, ()> {
        self.saves.fetch_add(1, Ordering::Relaxed);
        Box::pin(async move {
            if self.fail.load(Ordering::Relaxed) {
                return Err(StoreError::Unavailable);
            }
            let mut saved = self.saved.lock().unwrap();
            if saved.0 != expected {
                return Err(StoreError::Conflict);
            }
            *saved = (expected + 1, pair.clone());
            Ok(())
        })
    }
}
fn pair(server: &MockServer, n: u64) -> TokenSet {
    TokenSet {
        member_id: "portal".into(),
        user_id: Id(3),
        client_endpoint: format!("{}/rest/", server.uri()),
        access_token: format!("access{n}"),
        refresh_token: format!("renew{n}"),
        expires: None,
        expires_in: Some(3600),
        scope: "user_brief".into(),
    }
}
fn auth(server: &MockServer) -> Client {
    let mut c = Client::new(Region::Ru, "example", "private-marker").unwrap();
    c.service = format!("{}/oauth/token/", server.uri());
    c.local = true;
    c
}
async fn setup(server: &MockServer) -> (Session, Arc<Store>) {
    let store = Arc::new(Store {
        saved: Mutex::new((0, pair(server, 0))),
        fail: AtomicBool::new(false),
        saves: AtomicUsize::new(0),
        reject_rotation: AtomicBool::new(false),
        attempts: AtomicUsize::new(0),
    });
    (
        Session::load(auth(server), store.clone()).await.unwrap(),
        store,
    )
}
fn expired() -> ResponseTemplate {
    ResponseTemplate::new(401).set_body_json(json!({"error":"expired_token"}))
}
async fn rotation(server: &MockServer, n: u64, response: ResponseTemplate) {
    Mock::given(path("/oauth/token/"))
        .and(query_param("grant_type", "refresh_token"))
        .and(query_param("refresh_token", format!("renew{n}")))
        .respond_with(response)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn authorize_and_exchange() {
    let server = MockServer::start().await;
    let c = auth(&server);
    let url = c
        .authorize_url("https://portal.example", "test-state", None)
        .unwrap();
    assert_eq!(
        url.as_str(),
        "https://portal.example/oauth/authorize/?client_id=example&state=test-state"
    );
    assert!(c.authorize_url("https://portal.example", "", None).is_err());
    Mock::given(path("/oauth/token/"))
        .and(query_param("grant_type", "authorization_code"))
        .and(query_param("code", "ok"))
        .respond_with(ResponseTemplate::new(200).set_body_json(pair(&server, 1)))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/oauth/token/"))
        .and(query_param("code", "empty"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"access_token":"partial"})))
        .expect(1)
        .mount(&server)
        .await;
    let tokens = c.exchange_code("ok").await.unwrap();
    assert!(!format!("{tokens:?}").contains("renew1"));
    assert!(matches!(
        c.exchange_code("empty").await,
        Err(OAuthError::Invalid)
    ));
}

// Use the original bytes on the wire so duplicate fields survive the fixture.
async fn assert_grant_rejected(server: &MockServer, body: String, expected: OAuthError) {
    let response = ResponseTemplate::new(200).set_body_raw(body, "application/json");
    Mock::given(path("/oauth/token/"))
        .and(query_param("grant_type", "authorization_code"))
        .respond_with(response.clone())
        .expect(1)
        .mount(server)
        .await;
    assert_eq!(
        auth(server).exchange_code("test").await.unwrap_err(),
        expected
    );

    let (session, store) = setup(server).await;
    let (generation, original) = session.snapshot().await.unwrap();
    rotation(server, generation, response).await;
    assert_eq!(session.refresh(generation).await, Err(expected));
    assert_eq!(session.snapshot().await.unwrap_err(), expected);
    assert_eq!(session.retry_save().await, Err(expected));
    assert_eq!(store.saves.load(Ordering::Relaxed), 0);

    let (version, saved) = store.load().await.unwrap();
    assert_eq!(version, generation);
    assert!(*saved.access_token == *original && saved.refresh_token == "renew0");
    let reloaded = Session::load(auth(server), store).await.unwrap();
    assert_eq!(reloaded.snapshot().await.unwrap().0, generation);
    server.verify().await;
}

#[tokio::test]
async fn positional_grant_is_not_a_token_object() {
    let server = MockServer::start().await;
    let body = format!(
        r#"["access1","renew1","{}/rest/","portal",3,3600,null,"user_brief"]"#,
        server.uri()
    );
    assert_grant_rejected(&server, body, OAuthError::Invalid).await;
}

#[tokio::test]
async fn duplicate_grant_keys_are_invalid_even_when_the_last_value_is_valid() {
    let server = MockServer::start().await;
    let valid = serde_json::to_string(&pair(&server, 1)).unwrap();
    for key in [
        "refresh_token",
        "access_token",
        r"refresh_\u0074oken",
        "member_id",
    ] {
        let body = format!(r#"{{"{key}":"other",{}"#, &valid[1..]);
        assert_grant_rejected(&server, body, OAuthError::Invalid).await;
        server.reset().await;
    }
}

#[tokio::test]
async fn error_member_rejects_even_a_complete_pair() {
    let server = MockServer::start().await;
    let valid = serde_json::to_string(&pair(&server, 1)).unwrap();
    for body in [
        r#"{"error":"invalid_grant"}"#.to_owned(),
        format!(r#"{{"error":"invalid_grant",{}"#, &valid[1..]),
        format!(r#"{{"error":null,{}"#, &valid[1..]),
    ] {
        assert_grant_rejected(&server, body, OAuthError::Rejected).await;
        server.reset().await;
    }
}

#[tokio::test]
async fn invalid_pair_is_never_persisted() {
    let server = MockServer::start().await;
    let mut invalid = pair(&server, 1);
    invalid.refresh_token = " ".into();
    let body = serde_json::to_string(&invalid).unwrap();
    assert_grant_rejected(&server, body, OAuthError::Invalid).await;
}

#[tokio::test]
async fn ten_callers_share_one_rotation_and_one_failure() {
    for success in [true, false] {
        let server = MockServer::start().await;
        let (session, store) = setup(&server).await;
        let response = if success {
            ResponseTemplate::new(200).set_body_json(pair(&server, 1))
        } else {
            ResponseTemplate::new(400)
        };
        rotation(&server, 0, response.set_delay(Duration::from_millis(30))).await;
        Mock::given(path("/rest/user.current.json"))
            .and(body_partial_json(json!({"auth":"access0"})))
            .respond_with(expired())
            .mount(&server)
            .await;
        Mock::given(path("/rest/user.current.json"))
            .and(body_partial_json(json!({"auth":"access1"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":"3"})))
            .mount(&server)
            .await;
        let client = crate::Client::from_session(session).unwrap();
        let mut tasks = vec![];
        for _ in 0..10 {
            let c = client.clone();
            tasks.push(tokio::spawn(async move {
                c.call_json::<Id, _>("user.current", &()).await
            }));
        }
        for task in tasks {
            let result = task.await.unwrap();
            if success {
                assert_eq!(result.unwrap(), Id(3));
            } else {
                assert!(matches!(
                    result,
                    Err(crate::Error::OAuth(OAuthError::Rejected))
                ))
            }
        }
        assert_eq!(store.load().await.unwrap().0, u64::from(success));
    }
}

#[tokio::test]
async fn failed_save_retries_only_persistence_and_session_restarts() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    store.fail.store(true, Ordering::Relaxed);
    for n in 0..2 {
        rotation(
            &server,
            n,
            ResponseTemplate::new(200).set_body_json(pair(&server, n + 1)),
        )
        .await;
    }
    assert_eq!(session.refresh(0).await, Err(OAuthError::Storage));
    assert_eq!(session.snapshot().await.unwrap_err(), OAuthError::Storage);
    store.fail.store(false, Ordering::Relaxed);
    session.retry_save().await.unwrap();
    assert_eq!(session.snapshot().await.unwrap().0, 1);
    let restarted = Session::load(auth(&server), store).await.unwrap();
    restarted.refresh(1).await.unwrap();
    assert_eq!(restarted.snapshot().await.unwrap(), (2, "access2".into()));
}

#[tokio::test]
async fn refresh_survives_waiter_cancellation() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    rotation(
        &server,
        0,
        ResponseTemplate::new(200)
            .set_delay(Duration::from_millis(100))
            .set_body_json(pair(&server, 1)),
    )
    .await;
    let task = tokio::spawn(async move { session.refresh(0).await });
    tokio::time::timeout(Duration::from_secs(5), async {
        while server.received_requests().await.unwrap().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        task.abort();
        while store.load().await.unwrap().0 == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}
#[tokio::test]
async fn second_expiry_never_rotates_twice() {
    let server = MockServer::start().await;
    let (session, _) = setup(&server).await;
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    Mock::given(path("/rest/profile.json"))
        .respond_with(expired())
        .expect(2)
        .mount(&server)
        .await;
    let client = crate::Client::from_session(session).unwrap();
    assert!(client
        .call("profile", &json!({"auth":"other"}))
        .await
        .is_err());
    assert!(client
        .call("profile", &())
        .await
        .unwrap_err()
        .is_code(crate::codes::EXPIRED_TOKEN));
}
#[tokio::test]
async fn batch_rebuilds_credentials_and_preserves_command_order() {
    let server = MockServer::start().await;
    let (session, _) = setup(&server).await;
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    Mock::given(path("/rest/batch.json"))
        .and(body_partial_json(json!({"auth":"access0"})))
        .respond_with(expired())
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/rest/batch.json"))
        .and(body_partial_json(json!({"auth":"access1"})))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"result":{"result":{"z":1,"a":2}}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let mut batch = crate::Batch::new();
    for key in ["z", "a"] {
        batch.add_as(key, "profile", &()).unwrap();
    }
    let result = crate::Client::from_session(session)
        .unwrap()
        .call_batch(&batch)
        .await
        .unwrap();
    assert!(!result.has_errors());
    for r in server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path() == "/rest/batch.json")
    {
        let s = std::str::from_utf8(&r.body).unwrap();
        assert!(s.find("\"z\"").unwrap() < s.find("\"a\"").unwrap());
    }
}

#[tokio::test]
async fn changed_identity_is_not_saved_or_used() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    let mut other = pair(&server, 1);
    other.member_id = "unrelated".into();
    rotation(&server, 0, ResponseTemplate::new(200).set_body_json(other)).await;
    assert_eq!(session.refresh(0).await, Err(OAuthError::Identity));
    assert_eq!(session.snapshot().await, Err(OAuthError::Identity));
    assert_eq!(store.load().await.unwrap().0, 0);
}

#[tokio::test]
async fn pager_keeps_offset_and_budget_through_refresh() {
    let server = MockServer::start().await;
    let (session, _) = setup(&server).await;
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    for (start, auth, response) in [
        (
            0,
            "access0",
            ResponseTemplate::new(200).set_body_json(json!({"result":[1],"next":1})),
        ),
        (1, "access0", expired()),
        (1, "access1", ResponseTemplate::new(502)),
    ] {
        Mock::given(path("/rest/user.get.json"))
            .and(body_partial_json(json!({"start":start,"auth":auth})))
            .respond_with(response)
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = crate::Client::session_builder(session)
        .retry(crate::Retry {
            max_attempts: 2,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        })
        .build()
        .unwrap();
    let mut pager = client.pages("user.get", &()).unwrap();
    assert_eq!(
        pager.take(2).await.unwrap_err().api().unwrap().http_status,
        502
    );
    assert_eq!(pager.take(1).await.unwrap()[0].get(), "1");
}

#[cfg(feature = "multipart")]
#[tokio::test]
async fn multipart_replays_the_same_file_with_the_new_access_token() {
    let server = MockServer::start().await;
    let (session, _) = setup(&server).await;
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    let data = vec![0, 255, 3, 0, 17, 42];
    for (auth, response) in [
        ("access0", expired()),
        (
            "access1",
            ResponseTemplate::new(200).set_body_json(json!({"result":true})),
        ),
    ] {
        let bytes = data.clone();
        Mock::given(path("/rest/disk.file.uploadversion.json"))
            .and(move |req: &wiremock::Request| {
                let body = String::from_utf8_lossy(&req.body);
                body.contains(&format!("name=\"auth\"\r\n\r\n{auth}\r\n"))
                    && body.matches("name=\"auth\"").count() == 1
                    && body.contains("filename=\"sample.bin\"")
                    && req.body.windows(bytes.len()).any(|w| w == bytes)
            })
            .respond_with(response)
            .expect(1)
            .mount(&server)
            .await;
    }
    let client = crate::Client::from_session(session).unwrap();
    let upload = crate::Upload::new()
        .field("id", "45")
        .file("file", "sample.bin", data);
    let result = client
        .call_multipart("disk.file.uploadversion", upload)
        .await
        .unwrap();
    assert!(result.decode::<bool>().unwrap());
}

#[tokio::test]
async fn batch_with_unavailable_grant_is_unsent() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    store.fail.store(true, Ordering::Relaxed);
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    assert_eq!(session.refresh(0).await, Err(OAuthError::Storage));
    let mut batch = crate::Batch::new();
    let id = batch.add("profile", &()).unwrap();
    let client = crate::Client::from_session(session).unwrap();
    let crate::Error::Chunked { partial, .. } = client.call_batch(&batch).await.unwrap_err() else {
        panic!("missing batch state");
    };
    assert_eq!(partial.state(&id), Some(crate::CmdState::NotSent));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn canonical_portal_identity_allows_default_port_and_host_case() {
    let server = MockServer::start().await;
    let (_, store) = setup(&server).await;
    store.saved.lock().unwrap().1.client_endpoint = "https://EXAMPLE.test:443/rest/".into();
    let mut next = pair(&server, 1);
    next.client_endpoint = "https://example.test/rest".into();
    rotation(&server, 0, ResponseTemplate::new(200).set_body_json(next)).await;
    let session = Session::load(auth(&server), store).await.unwrap();
    session.refresh(0).await.unwrap();
    assert_eq!(session.snapshot().await.unwrap().0, 1);
}

#[tokio::test]
async fn refresh_does_not_bypass_retry_after() {
    let server = MockServer::start().await;
    let (session, _) = setup(&server).await;
    Mock::given(path("/rest/profile.json"))
        .respond_with(expired().insert_header("Retry-After", "99"))
        .expect(1)
        .mount(&server)
        .await;
    let client = crate::Client::from_session(session).unwrap();
    let err = client.call("profile", &()).await.unwrap_err();
    let api = err.api().unwrap();
    assert_eq!(api.retry_after, Some(99));
    assert_eq!((api.method.as_str(), api.attempt), ("profile", 1));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn explicit_rotation_persists_before_a_session_restart() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    session.refresh_now().await.unwrap();
    drop(session);
    let reloaded = Session::load(auth(&server), store.clone()).await.unwrap();
    assert_eq!(reloaded.snapshot().await.unwrap(), (1, "access1".into()));
    assert_eq!(store.saves.load(Ordering::Relaxed), 1);
}

#[tokio::test]
async fn automatic_and_explicit_refresh_stop_before_exchange_when_store_refuses() {
    for automatic in [true, false] {
        let server = MockServer::start().await;
        let (session, store) = setup(&server).await;
        store.reject_rotation.store(true, Ordering::Relaxed);
        Mock::given(path("/oauth/token/"))
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        if automatic {
            Mock::given(path("/rest/profile.json"))
                .respond_with(expired())
                .expect(1)
                .mount(&server)
                .await;
            let client = crate::Client::from_session(session.clone()).unwrap();
            assert!(client.call("profile", &()).await.is_err());
        } else {
            assert_eq!(session.refresh_now().await, Err(OAuthError::Storage));
        }
        assert_eq!(session.snapshot().await.unwrap_err(), OAuthError::Storage);
        assert_eq!(store.attempts.load(Ordering::Relaxed), 1);
        assert_eq!(store.saves.load(Ordering::Relaxed), 0);
        server.verify().await;
    }
}

#[cfg(feature = "blocking")]
mod blocking;
mod perf;
mod shared;
mod v3;

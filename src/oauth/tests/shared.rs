//! Scenarios that cross API versions and exercise the same grant.
use super::*;
use crate::{Client as Rest, Error};
use tokio::{sync::Notify, time::timeout};

fn local(builder: crate::ClientBuilder) -> Rest {
    builder
        .http_builder(reqwest::Client::builder().no_proxy())
        .build()
        .unwrap()
}

#[tokio::test]
async fn zero_timeout_still_rejects_manual_auth_on_both_versions() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    for (builder, method) in [
        (Rest::session_builder(session.clone()), "profile"),
        (Rest::session_v3_builder(session), "crm.deal.get"),
    ] {
        let client = local(builder).with_call_timeout(Duration::ZERO);
        for key in ["auth", "AuTh"] {
            let params = json!({(key): "synthetic", "id": 7});
            assert!(matches!(
                client.call(method, &params).await,
                Err(Error::Params(_))
            ));
        }
        let nested = json!({"fields": {"auth": "synthetic"}});
        assert!(matches!(
            client.call(method, &nested).await,
            Err(Error::CallTimeout { attempts: 0, .. })
        ));
    }
    assert_eq!(store.attempts.load(Ordering::Relaxed), 0);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[cfg(feature = "typed")]
#[tokio::test]
async fn oauth_contracts_match_go() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    let v1 = local(Rest::session_builder(session.clone()).retry(crate::parity_tests::retry()));
    let v3 = local(Rest::session_v3_builder(session).retry(crate::parity_tests::retry()));
    crate::parity_tests::check(&server, &v1, &v3, true).await;
    assert_eq!(store.attempts.load(Ordering::Relaxed), 0);
}

struct Held {
    inner: Arc<Store>,
    entered: Notify,
    release: Notify,
}
impl TokenStore for Held {
    fn load(&self) -> StoreFuture<'_, (u64, TokenSet)> {
        self.inner.load()
    }
    fn before_refresh(&self, expected: u64) -> StoreFuture<'_, ()> {
        self.inner.before_refresh(expected)
    }
    fn save<'a>(&'a self, expected: u64, pair: &'a TokenSet) -> StoreFuture<'a, ()> {
        Box::pin(async move {
            self.entered.notify_one();
            self.release.notified().await;
            self.inner.save(expected, pair).await
        })
    }
}

#[tokio::test]
async fn timeout_during_save_does_not_abandon_shared_rotation() {
    let server = MockServer::start().await;
    let (_, inner) = setup(&server).await;
    let store = Arc::new(Held {
        inner,
        entered: Notify::new(),
        release: Notify::new(),
    });
    let session = Session::load(auth(&server), store.clone()).await.unwrap();
    let v3 = local(Rest::session_v3_builder(session.clone()));
    let v1 = local(Rest::session_builder(session));
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    for route in ["/rest/profile.json", "/rest/api/crm.deal.list"] {
        Mock::given(path(route))
            .and(body_partial_json(json!({"auth":"access0"})))
            .respond_with(expired())
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path(route))
            .and(body_partial_json(json!({"auth":"access1"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":true})))
            .expect(1)
            .mount(&server)
            .await;
    }
    timeout(Duration::from_secs(10), async {
        let short = v3.with_call_timeout(Duration::from_secs(1));
        let first = tokio::spawn(async move { short.call("crm.deal.list", &()).await });
        store.entered.notified().await;
        let other = tokio::spawn(async move { v1.call("profile", &()).await });
        while server.received_requests().await.unwrap().len() < 3 {
            tokio::task::yield_now().await;
        }
        assert!(matches!(
            first.await.unwrap(),
            Err(Error::CallTimeout { attempts: 1, .. })
        ));
        assert!(!other.is_finished());
        store.release.notify_one();
        other.await.unwrap().unwrap();
        // Only an explicit new call may use the new pair for v3.
        v3.call("crm.deal.list", &()).await.unwrap();
        assert_eq!(store.inner.attempts.load(Ordering::Relaxed), 1);
        assert_eq!(store.inner.saves.load(Ordering::Relaxed), 1);
        assert_eq!(server.received_requests().await.unwrap().len(), 5);
    })
    .await
    .expect("neither client should block the shared session");
}

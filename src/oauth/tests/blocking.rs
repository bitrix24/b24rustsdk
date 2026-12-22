//! The blocking client keeps a rotation running after its call gives up.
use super::*;
use crate::Error;
use std::time::Instant;

/// The mock portal runs on its own runtime; the test thread stays outside any
/// runtime context, as a synchronous program would.
fn portal() -> (tokio::runtime::Runtime, MockServer, Session, Arc<Store>) {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(MockServer::start());
    let (session, store) = rt.block_on(setup(&server));
    rt.block_on(async {
        Mock::given(path("/rest/profile.json"))
            .and(body_partial_json(json!({"auth": "access0"})))
            .respond_with(expired())
            .expect(1)
            .mount(&server)
            .await;
        // The portal issues the new pair only after the call has timed out.
        let slow = ResponseTemplate::new(200)
            .set_body_json(pair(&server, 1))
            .set_delay(Duration::from_millis(500));
        rotation(&server, 0, slow).await;
    });
    (rt, server, session, store)
}

fn timed_out_call(session: Session) -> crate::blocking::Client {
    let client = crate::blocking::Client::session_builder(session)
        .http_builder(reqwest::Client::builder().no_proxy())
        .build()
        .unwrap();
    let short = client.with_call_timeout(Duration::from_millis(200));
    let error = short.call("profile", &()).unwrap_err();
    assert!(matches!(error, Error::CallTimeout { .. }), "{error:?}");
    client
}

fn wait_for_save(store: &Store) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while store.saves.load(Ordering::Relaxed) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    let (version, saved) = store.saved.lock().unwrap().clone();
    assert_eq!(version, 1);
    assert_eq!(saved.access_token, "access1");
    assert_eq!(saved.refresh_token, "renew1");
}

#[test]
fn rotation_is_saved_after_the_call_times_out() {
    let (rt, server, session, store) = portal();
    let client = timed_out_call(session.clone());
    wait_for_save(&store);
    // Another client of the same session sees the new pair and does not wait.
    let (generation, access) = rt
        .block_on(async { tokio::time::timeout(Duration::from_secs(5), session.snapshot()).await })
        .unwrap()
        .unwrap();
    assert_eq!((generation, &*access), (1, "access1"));
    drop(client);
    rt.block_on(server.verify());
}

#[test]
fn rotation_is_saved_after_the_last_client_is_dropped() {
    let (rt, server, session, store) = portal();
    drop(timed_out_call(session));
    wait_for_save(&store);
    rt.block_on(server.verify());
}

#[test]
fn dropping_inside_an_async_task_keeps_the_rotation() {
    let (rt, server, session, store) = portal();
    let client = timed_out_call(session);
    rt.block_on(async move { drop(client) });
    wait_for_save(&store);
    rt.block_on(server.verify());
}

#[test]
fn session_v3_builder_addresses_rest_v3() {
    let rt = tokio::runtime::Runtime::new().unwrap();
    let server = rt.block_on(MockServer::start());
    let (session, _) = rt.block_on(setup(&server));
    rt.block_on(
        Mock::given(path("/rest/api/crm.deal.list"))
            .and(body_partial_json(json!({"auth": "access0"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": true})))
            .expect(1)
            .mount(&server),
    );
    let client = crate::blocking::Client::session_v3_builder(session)
        .http_builder(reqwest::Client::builder().no_proxy())
        .build()
        .unwrap();
    assert!(client.is_v3());
    client.call("crm.deal.list", &()).unwrap();
    rt.block_on(server.verify());
}

use super::*;
use crate::{Client as RestClient, Error};
use wiremock::matchers::{body_json, header, method};

const GET: &str = "/rest/api/crm.deal.get";
const PROFILE: &str = "/rest/profile.json";

async fn post(server: &MockServer, route: &str, body: serde_json::Value, reply: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(route))
        .and(header("content-type", "application/json"))
        .and(body_json(body))
        .and(|req: &wiremock::Request| {
            req.url.query().is_none()
                && !req.headers.contains_key("authorization")
                && String::from_utf8_lossy(&req.body)
                    .matches(r#""auth":"#)
                    .count()
                    == 1
        })
        .respond_with(reply)
        .expect(1)
        .mount(server)
        .await;
}

fn ok(result: serde_json::Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"result":result}))
}

fn v3_error(code: &str) -> ResponseTemplate {
    ResponseTemplate::new(401).set_body_json(json!({"error":{"code":code}}))
}

#[tokio::test]
async fn only_the_request_path_changes() {
    let server = MockServer::start().await;
    let (_, store) = setup(&server).await;
    let base = "https://example.test:8443/site%2Fa/rest/tenant/rest";
    store.saved.lock().unwrap().1.client_endpoint = base.into();
    let session = Session::load(auth(&server), store.clone()).await.unwrap();
    let builder: crate::ClientBuilder = RestClient::session_v3_builder(session.clone());
    let v3 = builder
        .http_builder(reqwest::Client::builder())
        .connect_timeout(Duration::from_secs(2))
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let v1 = RestClient::from_session(session.clone()).unwrap();
    assert!(v3.is_v3());
    assert!(!v1.is_v3());
    assert_eq!(
        v3.inner.endpoint.method("crm.deal.get").unwrap().as_str(),
        format!("{base}/api/crm.deal.get")
    );
    assert_eq!(
        v1.inner.endpoint.method("profile").unwrap().as_str(),
        format!("{base}/profile.json")
    );
    assert_eq!(session.endpoint(), base);
    assert_eq!(store.load().await.unwrap().1.client_endpoint, base);
}

#[tokio::test]
async fn v3_endpoint_is_still_invalid_in_grants_and_storage() {
    let server = MockServer::start().await;
    let mut invalid = pair(&server, 1);
    invalid.client_endpoint.push_str("api/");
    assert_grant_rejected(
        &server,
        serde_json::to_string(&invalid).unwrap(),
        OAuthError::Invalid,
    )
    .await;
    let (_, store) = setup(&server).await;
    store.saved.lock().unwrap().1 = invalid;
    assert!(matches!(
        Session::load(auth(&server), store).await,
        Err(OAuthError::Invalid)
    ));
}

#[cfg(feature = "typed")]
#[tokio::test]
async fn deal_list_preserves_sort_on_refresh_and_get_uses_the_new_token() {
    use crate::typed::restv3::{GetParams, ListParams, Order, Pagination, Sort};
    let server = MockServer::start().await;
    let (_, store) = setup(&server).await;
    let endpoint = format!("{}/site/rest/", server.uri());
    store.saved.lock().unwrap().1.client_endpoint = endpoint.clone();
    let session = Session::load(auth(&server), store.clone()).await.unwrap();
    let client = RestClient::from_session_v3(session).unwrap();
    let mut next = pair(&server, 1);
    next.client_endpoint = endpoint.clone();
    rotation(&server, 0, ResponseTemplate::new(200).set_body_json(next)).await;
    for (token, reply) in [
        ("access0", v3_error("expired_token")),
        ("access1", ok(json!({"items":[{"id":7}]}))),
    ] {
        post(
            &server,
            "/site/rest/api/crm.deal.list",
            json!({
                "auth":token, "select":["id"], "order":{"title":"DESC","id":"ASC"},
                "pagination":{"page":2,"limit":1}
            }),
            reply,
        )
        .await;
    }
    post(
        &server,
        "/site/rest/api/crm.deal.get",
        json!({"auth":"access1","id":7}),
        ok(json!({"item":{"id":7,"title":"Example"}})),
    )
    .await;

    let deals = client
        .crm()
        .deal_list(&ListParams {
            select: Some(vec!["id".into()]),
            order: Order(vec![Sort::desc("title"), Sort::asc("id")]),
            pagination: Some(Pagination {
                page: Some(2),
                limit: Some(1),
                offset: None,
            }),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(deals.len(), 1);
    let id = deals[0].id.unwrap();
    assert_eq!(id, Id(7));
    let deal = client.crm().deal_get(&GetParams::new(id)).await.unwrap();
    assert_eq!(deal.title.as_deref(), Some("Example"));
    assert_eq!(store.load().await.unwrap().1.client_endpoint, endpoint);
    for req in server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| r.url.path().ends_with("crm.deal.list"))
    {
        // JSON object equality alone does not check sort priority.
        assert!(std::str::from_utf8(&req.body)
            .unwrap()
            .contains(r#""order":{"title":"DESC","id":"ASC"}"#));
    }
}

#[tokio::test]
async fn unsupported_calls_and_caller_supplied_auth_never_reach_http() {
    let server = MockServer::start().await;
    let (session, _) = setup(&server).await;
    let client = RestClient::from_session_v3(session).unwrap();
    for key in ["auth", "AuTh"] {
        assert!(matches!(
            client
                .call("crm.deal.get", &json!({key:"stale","id":7}))
                .await,
            Err(Error::Params(_))
        ));
    }
    assert!(matches!(
        client.call("crm.deal.get.json", &()).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        client.call("BaTcH", &()).await,
        Err(Error::V3Unsupported("batch"))
    ));
    let mut batch = crate::Batch::new();
    batch.add("profile", &()).unwrap();
    assert!(matches!(
        client.call_batch(&batch).await,
        Err(Error::V3Unsupported("call_batch"))
    ));
    assert!(matches!(
        client.call_batch_chunked(&batch).await,
        Err(Error::V3Unsupported("call_batch_chunked"))
    ));
    assert!(matches!(
        client.pages("crm.deal.list", &()),
        Err(Error::V3Unsupported("pages"))
    ));
    assert!(matches!(
        client.scan("crm.deal.list", &(), crate::ScanOptions::asc()),
        Err(Error::V3Unsupported("scan"))
    ));
    #[cfg(feature = "typed")]
    assert!(matches!(
        client.user().current().await,
        Err(Error::V3Unsupported("user.current"))
    ));
    #[cfg(feature = "multipart")]
    assert!(matches!(
        client
            .call_multipart("disk.file.uploadversion", crate::Upload::new())
            .await,
        Err(Error::V3Unsupported("call_multipart"))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

async fn expect_new_pair(server: &MockServer) {
    post(
        server,
        GET,
        json!({"auth":"access1","id":7}),
        ok(json!({"item":{"id":7}})),
    )
    .await;
    post(
        server,
        PROFILE,
        json!({"auth":"access1"}),
        ok(json!({"ID":"3"})),
    )
    .await;
}

#[tokio::test]
async fn concurrent_v1_and_v3_expiry_share_one_exchange_and_save() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    let v1 = RestClient::from_session(session.clone()).unwrap();
    let v3 = RestClient::from_session_v3(session).unwrap();
    post(&server, PROFILE, json!({"auth":"access0"}), expired()).await;
    post(
        &server,
        GET,
        json!({"auth":"access0","id":7}),
        v3_error("expired_token"),
    )
    .await;
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    expect_new_pair(&server).await;

    let params = json!({"id":7});
    let (profile, deal) = tokio::join!(v1.call("profile", &()), v3.call("crm.deal.get", &params));
    profile.unwrap();
    deal.unwrap();
    assert_eq!(store.attempts.load(Ordering::Relaxed), 1);
    assert_eq!(store.saves.load(Ordering::Relaxed), 1);
    let (version, saved) = store.load().await.unwrap();
    assert_eq!(version, 1);
    assert!(saved.access_token == "access1" && saved.refresh_token == "renew1");
    assert_eq!(saved.client_endpoint, format!("{}/rest/", server.uri()));
}

#[tokio::test]
async fn failed_v3_save_blocks_both_clients_until_retry_save() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    let v1 = RestClient::from_session(session.clone()).unwrap();
    let v3 = RestClient::from_session_v3(session.clone()).unwrap();
    store.fail.store(true, Ordering::Relaxed);
    post(&server, GET, json!({"auth":"access0","id":7}), expired()).await;
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    let params = json!({"id":7});
    for result in [
        v3.call("crm.deal.get", &params).await,
        v1.call("profile", &()).await,
        v3.call("crm.deal.get", &params).await,
    ] {
        assert!(matches!(result, Err(Error::OAuth(OAuthError::Storage))));
    }
    assert_eq!(store.load().await.unwrap().0, 0);
    assert_eq!(server.received_requests().await.unwrap().len(), 2);

    store.fail.store(false, Ordering::Relaxed);
    session.retry_save().await.unwrap();
    expect_new_pair(&server).await;
    v3.call("crm.deal.get", &params).await.unwrap();
    v1.call("profile", &()).await.unwrap();
    assert_eq!(store.attempts.load(Ordering::Relaxed), 1);
    assert_eq!(store.saves.load(Ordering::Relaxed), 2);
    assert_eq!(store.load().await.unwrap().0, 1);
}

#[tokio::test]
async fn changed_origin_prefix_or_identity_on_refresh_blocks_both_versions() {
    for change in ["origin", "prefix", "member", "user"] {
        let server = MockServer::start().await;
        let (session, store) = setup(&server).await;
        let v1 = RestClient::from_session(session.clone()).unwrap();
        let v3 = RestClient::from_session_v3(session).unwrap();
        let mut next = pair(&server, 1);
        match change {
            "origin" => next.client_endpoint = "https://other.example.test/rest/".into(),
            "prefix" => next.client_endpoint = format!("{}/other/rest/", server.uri()),
            "member" => next.member_id = "other".into(),
            "user" => next.user_id = Id(4),
            _ => unreachable!(),
        }
        post(&server, GET, json!({"auth":"access0","id":7}), expired()).await;
        rotation(&server, 0, ResponseTemplate::new(200).set_body_json(next)).await;
        assert!(matches!(
            v3.call("crm.deal.get", &json!({"id":7})).await,
            Err(Error::OAuth(OAuthError::Identity))
        ));
        assert!(matches!(
            v1.call("profile", &()).await,
            Err(Error::OAuth(OAuthError::Identity))
        ));
        assert_eq!(store.saves.load(Ordering::Relaxed), 0);
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn invalid_token_and_exhausted_attempts_do_not_refresh() {
    for (code, max_attempts) in [("invalid_token", 3), ("expired_token", 1)] {
        let server = MockServer::start().await;
        let (session, store) = setup(&server).await;
        let client = RestClient::session_v3_builder(session)
            .retry(crate::Retry {
                max_attempts,
                ..Default::default()
            })
            .build()
            .unwrap();
        post(
            &server,
            GET,
            json!({"auth":"access0","id":7}),
            v3_error(code),
        )
        .await;
        let error = client
            .call("crm.deal.get", &json!({"id":7}))
            .await
            .unwrap_err();
        assert!(error.is_code(code));
        assert_eq!(error.api().unwrap().attempt, 1);
        assert_eq!(store.attempts.load(Ordering::Relaxed), 0);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[cfg(feature = "typed")]
#[tokio::test]
async fn requisite_reads_share_rotation_across_versions() {
    use crate::typed::crm::requisites::{records::ListParams, Owner};
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    let v1 = RestClient::from_session(session.clone()).unwrap();
    let v3 = RestClient::from_session_v3(session).unwrap();
    let list = "/rest/api/crm.contact.requisite.list";
    for (access, reply) in [
        ("access0", v3_error("expired_token")),
        ("access1", ok(json!({"items":[{"id":"549"}]}))),
    ] {
        post(
            &server,
            list,
            json!({"auth":access,"filter":[["contactId","=",14]]}),
            reply,
        )
        .await;
    }
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    post(
        &server,
        "/rest/api/crm.contact.requisite.bankrequisite.list",
        json!({"auth":"access1","filter":["requisiteId","=",549]}),
        ok(json!({"items":[{"id":"23","requisiteId":549}]})),
    )
    .await;
    post(
        &server,
        "/rest/api/crm.contact.requisite.address.list",
        json!({"auth":"access1","filter":[["requisiteId","=",549]]}),
        ok(json!({"items":[{"requisiteId":"549","typeId":6}]})),
    )
    .await;
    post(
        &server,
        "/rest/crm.requisite.get.json",
        json!({"auth":"access1","id":549}),
        ok(json!({"ID":"549","ENTITY_TYPE_ID":3,"ENTITY_ID":"14"})),
    )
    .await;
    let api = v3.crm().requisites(Owner::Contact);
    let id = api.list(&ListParams::new(Id(14))).await.unwrap()[0]
        .id
        .unwrap();
    let banks = api.bank_list(id, &Default::default()).await.unwrap();
    assert_eq!(banks[0].id, Some(Id(23)));
    let addresses = api.address_list(id, &Default::default()).await.unwrap();
    assert_eq!(addresses[0].type_id, Some(Id(6)));
    assert_eq!(
        v1.requisites().get(id).await.unwrap().entity_id,
        Some(Id(14))
    );
    assert_eq!(store.attempts.load(Ordering::Relaxed), 1);
    assert_eq!(store.saves.load(Ordering::Relaxed), 1);
}

async fn batch_route(
    server: &MockServer,
    token: &str,
    body: &serde_json::Value,
    reply: ResponseTemplate,
) {
    Mock::given(method("POST"))
        .and(path("/rest/api/batch"))
        .and(header("content-type", "application/json"))
        .and(header("authorization", format!("Bearer {token}").as_str()))
        .and(body_json(body.clone()))
        .and(|req: &wiremock::Request| req.url.query().is_none())
        .respond_with(reply)
        .expect(1)
        .mount(server)
        .await;
}

async fn batches_sent(server: &MockServer) -> usize {
    let requests = server.received_requests().await.unwrap();
    requests
        .iter()
        .filter(|r| r.url.path() == "/rest/api/batch")
        .count()
}

fn v3_batch() -> (crate::BatchV3, crate::BatchV3Slot, serde_json::Value) {
    let mut batch = crate::BatchV3::new();
    let first = batch.add("crm.deal.get", &json!({"id":7})).unwrap();
    batch.add("profile", &()).unwrap();
    let body = json!([
        {"method":"crm.deal.get","query":{"id":7}},
        {"method":"profile","query":{}}
    ]);
    (batch, first, body)
}

#[tokio::test]
async fn v3_batch_is_not_resent_after_expiry_and_the_next_call_uses_the_new_token() {
    let server = MockServer::start().await;
    let (session, store) = setup(&server).await;
    let v1 = RestClient::from_session(session.clone()).unwrap();
    let client = RestClient::from_session_v3(session).unwrap();
    let (batch, first, body) = v3_batch();
    assert!(matches!(
        v1.call_batch_v3(&batch).await,
        Err(Error::V1Unsupported("call_batch_v3"))
    ));
    rotation(
        &server,
        0,
        ResponseTemplate::new(200).set_body_json(pair(&server, 1)),
    )
    .await;
    batch_route(&server, "access0", &body, v3_error("expired_token")).await;
    batch_route(
        &server,
        "access1",
        &body,
        ok(json!([{"item":{"id":7}}, {"ID":"3"}])),
    )
    .await;

    let error = client.call_batch_v3(&batch).await.unwrap_err();
    for text in [error.to_string(), format!("{error:?}")] {
        assert!(
            !text.contains("access0") && !text.contains("access1"),
            "{text}"
        );
    }
    let Error::BatchV3 { partial, source } = error else {
        panic!("expected a batch error");
    };
    assert!(source.is_code("expired_token"));
    assert_eq!(partial.state(first).unwrap(), crate::CmdState::Unknown);
    // Rotated before returning, without resending the batch.
    assert_eq!(store.load().await.unwrap().1.access_token, "access1");
    assert_eq!(batches_sent(&server).await, 1);

    let result = client.call_batch_v3(&batch).await.unwrap();
    assert_eq!(
        result.decode::<serde_json::Value>(first).unwrap()["item"]["id"],
        7
    );
    assert_eq!(batches_sent(&server).await, 2);
}

#[tokio::test]
async fn v3_batch_with_an_unusable_token_header_is_not_sent() {
    let server = MockServer::start().await;
    let (_, store) = setup(&server).await;
    store.saved.lock().unwrap().1.access_token = "bad\ntoken".into();
    let session = Session::load(auth(&server), store).await.unwrap();
    let client = RestClient::from_session_v3(session).unwrap();
    let (batch, first, _) = v3_batch();
    let error = client.call_batch_v3(&batch).await.unwrap_err();
    assert!(!format!("{error} {error:?}").contains("bad"));
    let Error::BatchV3 { partial, source } = error else {
        panic!("expected a batch error");
    };
    assert!(matches!(*source, Error::Params(_)));
    assert_eq!(partial.state(first).unwrap(), crate::CmdState::NotSent);
    assert!(server.received_requests().await.unwrap().is_empty());
}

//! REST call deadlines against a loopback server only.
use bitrix24::{Batch, CallOptions, Client, CmdState, Error, Retry, ScanOptions};
use serde_json::{json, Value};
use std::time::Duration;
use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};

const LIMIT: Duration = Duration::from_millis(500);
const SLOW: Duration = Duration::from_secs(3);

fn client(server: &MockServer) -> Client {
    Client::builder(format!("{}/rest/1/test/", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            base_delay: Duration::from_millis(300),
            ..Retry::default()
        })
        .build()
        .unwrap()
}

async fn reply(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .respond_with(response)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn ok(body: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

fn assert_timeout(error: Error, name: &str, count: u32) {
    let Error::CallTimeout { method, attempts } = error else {
        panic!("expected call timeout, got {error:?}");
    };
    assert_eq!((method.as_str(), attempts), (name, count));
}

#[tokio::test]
async fn zero_expires_before_send_and_leaves_the_original_client_unchanged() {
    let server = MockServer::start().await;
    let base = client(&server);
    let local = base.with_call_timeout(Duration::ZERO);
    let opts = CallOptions { idempotent: true };
    let error = local.call_opts("profile", &(), opts).await.unwrap_err();
    assert_timeout(error, "profile", 0);
    // Only an OAuth session reserves this top-level field.
    assert!(matches!(
        local.call("profile", &json!({"auth": null})).await,
        Err(Error::CallTimeout { attempts: 0, .. })
    ));
    assert!(matches!(
        local.call("bad/path", &()).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());

    for c in [base, local.with_call_timeout(Duration::MAX)] {
        reply(&server, ok(json!({"result": true}))).await;
        assert!(c.call_json::<bool, _>("profile", &()).await.unwrap());
    }
}

#[tokio::test]
async fn in_flight_write_is_never_replayed() {
    let server = MockServer::start().await;
    reply(&server, ok(json!({"result": 1})).set_delay(SLOW)).await;
    let client = client(&server).with_call_timeout(LIMIT);
    let error = client.call("crm.deal.add", &()).await.unwrap_err();
    assert_timeout(error, "crm.deal.add", 1);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn shorter_http_timeout_keeps_the_per_attempt_retry_policy() {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .timeout(Duration::from_millis(250))
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::ZERO,
            ..Retry::default()
        })
        .build()
        .unwrap()
        .with_call_timeout(Duration::from_secs(2));
    reply(&server, ok(json!({"result": 1})).set_delay(SLOW)).await;
    assert!(matches!(client.call("crm.deal.add", &()).await,
        Err(Error::Transport { source, .. }) if source.is_timeout()));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);

    reply(&server, ok(json!({"result": 2})).set_delay(SLOW)).await;
    reply(&server, ok(json!({"result": 3}))).await;
    let response = client
        .call_opts("profile", &(), CallOptions::idempotent())
        .await
        .unwrap();
    assert_eq!(response.result.get(), "3");
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn retry_after_does_not_extend_the_call_or_force_an_early_retry() {
    let server = MockServer::start().await;
    reply(
        &server,
        ResponseTemplate::new(503)
            .insert_header("Retry-After", "2")
            .set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
    )
    .await;
    let client = client(&server).with_call_timeout(LIMIT);
    let error = client.call("crm.deal.add", &()).await.unwrap_err();
    assert_timeout(error, "crm.deal.add", 1);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn second_attempt_only_has_the_time_left_after_backoff() {
    let server = MockServer::start().await;
    reply(&server, ResponseTemplate::new(502)).await;
    // Backoff and response would each fit separately.
    reply(
        &server,
        ok(json!({"result": true})).set_delay(Duration::from_millis(350)),
    )
    .await;
    let client = client(&server).with_call_timeout(LIMIT);
    let error = client
        .call_opts("profile", &(), CallOptions::idempotent())
        .await
        .unwrap_err();
    assert_timeout(error, "profile", 2);
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[cfg(feature = "typed")]
#[tokio::test]
async fn typed_read_expires_during_backoff() {
    let server = MockServer::start().await;
    reply(
        &server,
        ResponseTemplate::new(502).set_delay(Duration::from_millis(350)),
    )
    .await;
    let client = client(&server).with_call_timeout(LIMIT);
    assert_timeout(
        client.user().current().await.unwrap_err(),
        "user.current",
        1,
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[cfg(feature = "multipart")]
#[tokio::test]
async fn upload_is_not_replayed_after_the_deadline() {
    let server = MockServer::start().await;
    reply(&server, ok(json!({"result": 1})).set_delay(SLOW)).await;
    let client = client(&server).with_call_timeout(LIMIT);
    let upload = bitrix24::Upload::new().file("file", "example.txt", vec![42]);
    let error = client
        .call_multipart("disk.folder.uploadfile", upload)
        .await
        .unwrap_err();
    assert_timeout(error, "disk.folder.uploadfile", 1);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn take_gives_each_page_a_fresh_limit_and_preserves_buffer_on_timeout() {
    let server = MockServer::start().await;
    for n in 1..=2 {
        reply(
            &server,
            ok(json!({"result":[n], "next":n, "total":3})).set_delay(Duration::from_millis(350)),
        )
        .await;
    }
    reply(
        &server,
        ok(json!({"result":[99], "total":99})).set_delay(SLOW),
    )
    .await;
    let client = client(&server).with_call_timeout(LIMIT);
    let mut pager = client.pages("crm.deal.list", &()).unwrap();
    assert_timeout(pager.take(3).await.unwrap_err(), "crm.deal.list", 1);
    assert_eq!(pager.total(), Some(3));

    let mut pager = pager.with_page_timeout(Duration::ZERO);
    assert_eq!(pager.take(1).await.unwrap()[0].get(), "1");
    assert_timeout(pager.take(2).await.unwrap_err(), "crm.deal.list", 0);
    reply(&server, ok(json!({"result":[3]}))).await;
    let mut pager = pager.with_page_timeout(LIMIT);
    let rows = pager.take(2).await.unwrap();
    assert_eq!([rows[0].get(), rows[1].get()], ["2", "3"]);
    assert!(pager.next_page().await.unwrap().is_none());
    let starts: Vec<_> = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| r.body_json::<Value>().unwrap()["start"].clone())
        .collect();
    assert_eq!(starts, [0, 1, 2, 2]);
}

#[tokio::test]
async fn scan_retries_the_same_boundary_after_timeout() {
    let server = MockServer::start().await;
    reply(&server, ok(json!({"result":[{"ID":5}]}))).await;
    reply(&server, ok(json!({"result":[{"ID":99}]})).set_delay(SLOW)).await;
    reply(&server, ok(json!({"result":[{"ID":6}]}))).await;
    let mut scan = client(&server)
        .with_call_timeout(LIMIT)
        .scan("crm.deal.list", &(), ScanOptions::asc())
        .unwrap();
    assert_timeout(scan.take(2).await.unwrap_err(), "crm.deal.list", 1);
    let rows = scan.take(2).await.unwrap();
    assert_eq!(
        [rows[0].get(), rows[1].get()],
        [r#"{"ID":5}"#, r#"{"ID":6}"#]
    );
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 3);
    assert_eq!(
        requests[1].body_json::<Value>().unwrap()["filter"],
        json!({">ID":5})
    );
    assert_eq!(requests[1].body, requests[2].body);
}

#[tokio::test]
async fn zero_leaves_the_entire_batch_unsent() {
    let server = MockServer::start().await;
    let client = client(&server).with_call_timeout(Duration::ZERO);
    let mut batch = Batch::new();
    let id = batch.add("crm.deal.add", &()).unwrap();
    let Error::Chunked {
        chunk: 0,
        source,
        partial,
    } = client.call_batch(&batch).await.unwrap_err()
    else {
        panic!("missing partial result");
    };
    assert_timeout(*source, "batch", 0);
    assert_eq!(partial.state(&id), Some(CmdState::NotSent));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn each_chunk_gets_its_own_deadline_and_preserves_prior_results() {
    let server = MockServer::start().await;
    let client = client(&server).with_call_timeout(LIMIT);
    let mut batch = Batch::new();
    for _ in 1..=151 {
        batch.add("crm.deal.add", &()).unwrap();
    }
    for start in [1, 51] {
        let mut values = json!({});
        for n in start..start + 50 {
            values[format!("cmd{n}")] = json!(n);
        }
        reply(
            &server,
            ok(json!({"result":{"result":values}})).set_delay(Duration::from_millis(350)),
        )
        .await;
    }
    reply(&server, ok(json!({"result":{}})).set_delay(SLOW)).await;
    let Error::Chunked {
        chunk,
        source,
        partial,
    } = client.call_batch_chunked(&batch).await.unwrap_err()
    else {
        panic!("missing partial result");
    };
    assert_eq!(chunk, 2);
    assert_timeout(*source, "batch", 1);
    assert_eq!(partial.decode::<u32>(&"cmd100".into()).unwrap(), 100);
    assert_eq!(partial.order().len(), 151);
    for (index, id) in partial.order().iter().enumerate() {
        let state = match index {
            0..100 => CmdState::Success,
            100..150 => CmdState::Unknown,
            _ => CmdState::NotSent,
        };
        assert_eq!(partial.state(id), Some(state));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

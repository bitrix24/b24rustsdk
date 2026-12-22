//! Blocking client against a loopback wiremock portal.
#![cfg(feature = "blocking")]

use std::time::Duration;

use bitrix24::blocking::Client;
use bitrix24::{Batch, Error, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V1: &str = "/rest/1/test/";

/// The mock server lives on its own runtime; the test thread stays outside
/// any runtime context, as a synchronous program would.
struct Portal {
    rt: tokio::runtime::Runtime,
    server: MockServer,
}

impl Portal {
    fn start() -> Self {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let server = rt.block_on(MockServer::start());
        Self { rt, server }
    }

    fn expect(&self, method_name: &str, body: Value, status: u16, response: Value) {
        let mock = Mock::given(method("POST")).and(path(format!("{V1}{method_name}.json")));
        // Batch command encoding is covered by batch_contract.rs.
        let mock = if body.is_null() {
            mock
        } else {
            mock.and(body_json(body))
        };
        self.rt.block_on(
            mock.respond_with(ResponseTemplate::new(status).set_body_json(response))
                .up_to_n_times(1)
                .expect(1)
                .mount(&self.server),
        );
    }

    fn slow(&self, method_name: &str, delay: Duration, times: u64) {
        self.rt.block_on(
            Mock::given(method("POST"))
                .and(path(format!("{V1}{method_name}.json")))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({"result": {"ID": "1"}}))
                        .set_delay(delay),
                )
                .expect(times)
                .mount(&self.server),
        );
    }

    fn client(&self) -> Client {
        Client::builder(format!("{}{V1}", self.server.uri()))
            .allow_http_loopback()
            .http_builder(reqwest::Client::builder().no_proxy())
            .retry(Retry {
                max_attempts: 1,
                base_delay: Duration::ZERO,
                max_delay: Duration::ZERO,
            })
            .build()
            .unwrap()
    }
}

#[test]
fn call_and_call_json_return_results() {
    let portal = Portal::start();
    portal.expect("profile", json!({}), 200, json!({"result": {"ID": "1"}}));
    portal.expect(
        "server.time",
        json!({"tz": "UTC"}),
        200,
        json!({"result": "2026-12-18T00:00:00+00:00"}),
    );
    let client = portal.client();
    assert!(!client.is_v3());
    let profile = client.call("profile", &()).unwrap();
    assert_eq!(profile.decode::<Value>().unwrap(), json!({"ID": "1"}));
    let time: String = client
        .call_json("server.time", &json!({"tz": "UTC"}))
        .unwrap();
    assert_eq!(time, "2026-12-18T00:00:00+00:00");
}

#[test]
fn rest_error_is_returned_as_api_error() {
    let portal = Portal::start();
    portal.expect(
        "crm.deal.get",
        json!({"id": 9}),
        400,
        json!({"error": "NOT_FOUND", "error_description": "Not found"}),
    );
    let error = portal
        .client()
        .call("crm.deal.get", &json!({"id": 9}))
        .unwrap_err();
    assert!(error.is_code("NOT_FOUND"), "{error:?}");
}

#[test]
fn batch_decodes_each_command() {
    let portal = Portal::start();
    let mut batch = Batch::new();
    let first = batch.add("profile", &()).unwrap();
    let second = batch.add("server.time", &()).unwrap();
    portal.expect(
        "batch",
        Value::Null,
        200,
        json!({"result": {
            "result": {first.as_str(): {"ID": "1"}, second.as_str(): "now"},
            "result_error": []
        }}),
    );
    let result = portal.client().call_batch_chunked(&batch).unwrap();
    assert!(!result.has_errors());
    assert_eq!(result.decode::<Value>(&first).unwrap(), json!({"ID": "1"}));
    assert_eq!(result.decode::<String>(&second).unwrap(), "now");
}

#[test]
fn pager_follows_next_until_the_end() {
    let portal = Portal::start();
    let list = "crm.deal.list";
    portal.expect(
        list,
        json!({"start": 0}),
        200,
        json!({"result": [1, 2], "next": 2, "total": 3}),
    );
    portal.expect(list, json!({"start": 2}), 200, json!({"result": [3]}));
    let mut pager = portal.client().pages(list, &()).unwrap();
    assert_eq!(json!(pager.take(1).unwrap()), json!([1]));
    assert_eq!(pager.total(), Some(3));
    assert_eq!(json!(pager.next_page().unwrap()), json!([2]));
    assert_eq!(json!(pager.next_page().unwrap()), json!([3]));
    assert!(pager.next_page().unwrap().is_none());
    assert!(pager.is_exhausted());
}

#[cfg(feature = "typed")]
#[test]
fn run_executes_a_typed_method() {
    let portal = Portal::start();
    portal.expect(
        "user.current",
        json!({}),
        200,
        json!({"result": {"ID": "7", "ACTIVE": true}}),
    );
    let client = portal.client();
    let me = client.run(async |c| c.user().current().await).unwrap();
    assert_eq!(me.active, Some(true));
}

#[test]
fn clones_share_the_runtime_across_threads() {
    let portal = Portal::start();
    portal.expect("profile", json!({}), 200, json!({"result": {"ID": "1"}}));
    let client = portal.client();
    let clone = client.with_call_timeout(Duration::from_secs(5));
    std::thread::spawn(move || clone.call("profile", &()).unwrap())
        .join()
        .unwrap();
    drop(client);
}

#[test]
fn calls_inside_a_runtime_fail_without_blocking() {
    let portal = Portal::start();
    let client = portal.client();
    let error = portal.rt.block_on(async { client.call("profile", &()) });
    assert!(
        matches!(error, Err(Error::Blocking(message)) if message.contains("Tokio runtime")),
        "{error:?}"
    );
    let called = std::cell::Cell::new(false);
    let error = portal.rt.block_on(async {
        client.run(async |_| {
            called.set(true);
            Ok(())
        })
    });
    assert!(matches!(error, Err(Error::Blocking(_))), "{error:?}");
    assert!(
        !called.get(),
        "run must not call the closure inside a runtime"
    );
    let error = portal.rt.block_on(async {
        tokio::task::spawn_blocking(move || {
            let mut pager = client.pages("crm.deal.list", &()).unwrap();
            let error = pager.take(1).unwrap_err();
            // The last owner drops inside the runtime without a panic.
            drop((client, pager));
            error
        })
        .await
        .unwrap()
    });
    assert!(matches!(error, Error::Blocking(_)), "{error:?}");
    let requests = portal.rt.block_on(portal.server.received_requests());
    assert!(requests.unwrap().is_empty());
}

#[test]
fn last_owner_drops_inside_an_async_task() {
    let portal = Portal::start();
    portal.expect("profile", json!({}), 200, json!({"result": {"ID": "1"}}));
    let client = portal.client();
    client.call("profile", &()).unwrap();
    let pager = client.pages("crm.deal.list", &()).unwrap();
    portal.rt.block_on(async move { drop(client) });
    let task = portal.rt.spawn(async move { drop(pager) });
    portal.rt.block_on(task).unwrap();
}

#[test]
fn clones_call_concurrently_from_two_threads() {
    let portal = Portal::start();
    let delay = Duration::from_millis(500);
    portal.slow("profile", delay, 2);
    let client = portal.client();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let started = std::time::Instant::now();
    let threads: Vec<_> = (0..2)
        .map(|_| {
            let (client, barrier) = (client.clone(), barrier.clone());
            std::thread::spawn(move || {
                barrier.wait();
                client.call("profile", &()).unwrap()
            })
        })
        .collect();
    for thread in threads {
        thread.join().unwrap();
    }
    // Sequential calls would take at least twice the delay.
    assert!(started.elapsed() < delay * 2, "{:?}", started.elapsed());
}

#[test]
fn call_timeout_interrupts_a_slow_call() {
    let portal = Portal::start();
    portal.slow("profile", Duration::from_secs(3), 1);
    let client = portal
        .client()
        .with_call_timeout(Duration::from_millis(200));
    let started = std::time::Instant::now();
    let error = client.call("profile", &()).unwrap_err();
    assert!(matches!(error, Error::CallTimeout { .. }), "{error:?}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}

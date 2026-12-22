//! REST v3 batch contracts against a loopback HTTP server.

use std::time::Duration;

use bitrix24::{BatchV3, Client, CmdState, Error, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const VALIDATION: &str = "BITRIX_REST_V3_EXCEPTION_VALIDATION_REQUESTVALIDATIONEXCEPTION";

fn client(server: &MockServer, prefix: &str) -> Client {
    Client::builder(format!("{}{prefix}", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 3,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(5),
        })
        .build()
        .unwrap()
}

async fn reply(server: &MockServer, template: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/rest/api/1/demo/batch"))
        .and(header("content-type", "application/json"))
        .and(|r: &Request| r.url.query().is_none() && !r.headers.contains_key("authorization"))
        .respond_with(template)
        .mount(server)
        .await;
}

fn plan() -> (BatchV3, [bitrix24::BatchV3Slot; 3]) {
    let mut batch = BatchV3::new();
    let company = batch
        .add(
            "crm.company.requisite.preset.list",
            &json!({"order":{"id":"asc"}}),
        )
        .unwrap();
    let add = batch
        .add("crm.deal.add", &json!({"fields":{"title":"Example"}}))
        .unwrap();
    let contact = batch
        .add(
            "crm.contact.requisite.preset.list",
            &json!({"order":{"id":"desc"}}),
        )
        .unwrap();
    (batch, [company, add, contact])
}

#[tokio::test]
async fn results_follow_command_positions() {
    let server = MockServer::start().await;
    reply(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({
            "result":[{"items":[{"id":1}]},{"id":9},{"items":[{"id":2}]}],
            "time":{"operating":0.1}
        })),
    )
    .await;
    let (batch, [company, add, contact]) = plan();
    let result = client(&server, "/rest/api/1/demo/")
        .call_batch_v3(&batch)
        .await
        .unwrap();
    assert!(result.is_complete());
    assert_eq!(result.len(), 3);
    assert_eq!(result.state(add).unwrap(), CmdState::Success);
    assert_eq!(add.index(), 1);
    assert_eq!(result.decode::<Value>(add).unwrap()["id"], 9);
    assert_eq!(
        result.decode::<Value>(company).unwrap()["items"][0]["id"],
        1
    );
    assert_eq!(
        result.decode::<Value>(contact).unwrap()["items"][0]["id"],
        2
    );
    assert!(
        matches!(result.decode::<u32>(add), Err(Error::Decode { method, .. }) if method == "crm.deal.add")
    );

    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    // Compare bytes: the array order and the order of sort keys both matter.
    assert_eq!(
        std::str::from_utf8(&requests[0].body).unwrap(),
        concat!(
            r#"[{"method":"crm.company.requisite.preset.list","query":{"order":{"id":"asc"}}},"#,
            r#"{"method":"crm.deal.add","query":{"fields":{"title":"Example"}}},"#,
            r#"{"method":"crm.contact.requisite.preset.list","query":{"order":{"id":"desc"}}}]"#
        )
    );
}

fn unknown(error: Error) -> (Box<bitrix24::BatchV3Result>, Error) {
    match error {
        Error::BatchV3 { partial, source } => (partial, *source),
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn whole_batch_error_leaves_every_command_unknown_without_replay() {
    let server = MockServer::start().await;
    reply(
        &server,
        ResponseTemplate::new(400).set_body_json(json!({"error":{
            "code":VALIDATION,"message":"PRIVATE","validation":[{"field":"name","message":"PRIVATE"}]
        }})),
    )
    .await;
    let (batch, [_, add, _]) = plan();
    let error = client(&server, "/rest/api/1/demo/")
        .call_batch_v3(&batch)
        .await
        .unwrap_err();
    assert!(!error.to_string().contains("PRIVATE"));
    let (partial, source) = unknown(error);
    assert!(partial.states().all(|s| s == CmdState::Unknown));
    assert_eq!(partial.len(), 3);
    assert!(!partial.is_complete());
    assert!(matches!(partial.get(add), Err(Error::Batch(_))));
    let api = source.api().unwrap();
    assert_eq!((api.http_status, api.code.as_str()), (400, VALIDATION));
    assert_eq!(api.validation[0].field, "name");
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn uncertain_failures_are_never_replayed() {
    for template in [
        ResponseTemplate::new(502),
        ResponseTemplate::new(200).set_delay(Duration::from_secs(5)),
    ] {
        let server = MockServer::start().await;
        reply(&server, template).await;
        let client = Client::builder(format!("{}/rest/api/1/demo/", server.uri()))
            .allow_http_loopback()
            .http_builder(reqwest::Client::builder().no_proxy())
            .timeout(Duration::from_millis(300))
            .retry(Retry {
                max_attempts: 3,
                base_delay: Duration::from_millis(1),
                max_delay: Duration::from_millis(5),
            })
            .build()
            .unwrap();
        let (batch, _) = plan();
        let (partial, _) = unknown(client.call_batch_v3(&batch).await.unwrap_err());
        assert!(partial.states().all(|s| s == CmdState::Unknown));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn result_count_and_shape_are_checked() {
    for body in [
        json!({"result":[{"id":1},{"id":2}]}),
        json!({"result":[{"id":1},{"id":2},{"id":3},{"id":4}]}),
        json!({"result":{"0":{"id":1},"1":{"id":2},"2":{"id":3}}}),
        json!({"result":[{"id":1},{"error":{"code":VALIDATION}},{"id":3}]}),
    ] {
        let server = MockServer::start().await;
        reply(&server, ResponseTemplate::new(200).set_body_json(body)).await;
        let (batch, _) = plan();
        let (partial, source) = unknown(
            client(&server, "/rest/api/1/demo/")
                .call_batch_v3(&batch)
                .await
                .unwrap_err(),
        );
        assert!(matches!(source, Error::Protocol(_)), "{source:?}");
        assert_eq!(partial.len(), 3);
        assert!(partial.states().all(|s| s == CmdState::Unknown));
    }
}

#[tokio::test]
async fn checks_before_http() {
    let server = MockServer::start().await;
    let (batch, slots) = plan();
    let v1 = client(&server, "/rest/1/demo/");
    assert!(matches!(
        v1.call_batch_v3(&batch).await,
        Err(Error::V1Unsupported("call_batch_v3"))
    ));
    let v3 = client(&server, "/rest/api/1/demo/");
    assert!(matches!(
        v3.call_batch_v3(&BatchV3::new()).await,
        Err(Error::Batch(_))
    ));
    // A plain call still cannot reach the batch route with an object body.
    assert!(matches!(
        v3.call("batch", &json!({})).await,
        Err(Error::V3Unsupported("batch"))
    ));
    // A zero call timeout fails before the request: nothing was sent.
    let (partial, source) = unknown(
        v3.with_call_timeout(Duration::ZERO)
            .call_batch_v3(&batch)
            .await
            .unwrap_err(),
    );
    assert!(matches!(source, Error::CallTimeout { attempts: 0, .. }));
    assert_eq!(partial.state(slots[0]).unwrap(), CmdState::NotSent);
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn limiter_rejection_is_not_replayed() {
    for body in [
        json!({"error":"QUERY_LIMIT_EXCEEDED","error_description":"Too many requests"}),
        json!({"error":{"code":"QUERY_LIMIT_EXCEEDED","message":"Too many requests"}}),
    ] {
        let server = MockServer::start().await;
        reply(&server, ResponseTemplate::new(503).set_body_json(body)).await;
        let (batch, [_, add, _]) = plan();
        let (partial, source) = unknown(
            client(&server, "/rest/api/1/demo/")
                .call_batch_v3(&batch)
                .await
                .unwrap_err(),
        );
        assert!(source.is_code("QUERY_LIMIT_EXCEEDED"));
        assert_eq!(source.api().unwrap().attempt, 1);
        assert_eq!(partial.state(add).unwrap(), CmdState::Unknown);
        assert!(partial.states().all(|s| s == CmdState::Unknown));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

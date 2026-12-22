//! The SDK against a fake portal speaking the real wire: /<method>.json paths,
//! the envelope, real error statuses.

use std::time::Duration;

use bitrix24::{codes, result_ref, Batch, CallOptions, Client, Error, Id, Retry};
use serde::Deserialize;
use serde_json::json;
use wiremock::matchers::{body_partial_json, body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const HOOK: &str = "/rest/1/SECRETTOKEN/";

async fn portal() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}{}", server.uri(), HOOK))
        .allow_http_loopback()
        .retry(Retry {
            max_attempts: 3,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(2),
        })
        .build()
        .unwrap();
    (server, client)
}

fn ok(result: serde_json::Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"result": result, "time": {"operating": 0.01}}))
}

#[tokio::test]
async fn call_posts_json_and_decodes_ids_of_both_shapes() {
    let (server, client) = portal().await;
    Mock::given(method("POST"))
        .and(path(format!("{HOOK}tasks.task.get.json")))
        .and(body_partial_json(json!({"taskId": 5})))
        .respond_with(ok(
            json!({"task": {"id": "3711", "title": "T", "groupId": 0}}),
        ))
        .expect(1)
        .mount(&server)
        .await;

    #[derive(Deserialize)]
    struct Task {
        id: Id,
        title: String,
        #[serde(rename = "groupId")]
        group_id: Id,
    }
    let res = client
        .call("tasks.task.get", &json!({"taskId": 5}))
        .await
        .unwrap();
    let raw = bitrix24::unwrap_key(&res.result, "task").unwrap();
    let t: Task = serde_json::from_str(raw.get()).unwrap();
    assert_eq!((t.id, t.title.as_str(), t.group_id), (Id(3711), "T", Id(0)));
}

#[tokio::test]
async fn v1_error_with_status_maps_to_code() {
    let (server, client) = portal().await;
    Mock::given(path(format!("{HOOK}crm.deal.get.json")))
        .respond_with(ResponseTemplate::new(401).set_body_json(
            json!({"error": "expired_token", "error_description": "The access token provided has expired."}),
        ))
        .mount(&server)
        .await;
    let err = client
        .call("crm.deal.get", &json!({"id": 1}))
        .await
        .unwrap_err();
    assert!(err.is_code(codes::EXPIRED_TOKEN), "{err}");
    assert_eq!(err.api().unwrap().http_status, 401);
}

#[tokio::test]
async fn v3_nested_error_and_validation() {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/api/1/SECRETTOKEN/", server.uri()))
        .allow_http_loopback()
        .build()
        .unwrap();
    assert!(client.is_v3());
    Mock::given(path("/rest/api/1/SECRETTOKEN/tasks.task.get")) // no .json on v3
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error": {
            "code": "BITRIX_REST_V3_EXCEPTION_VALIDATION_REQUESTVALIDATIONEXCEPTION",
            "message": "invalid",
            "validation": [{"field": "id", "message": "required"}]
        }})))
        .mount(&server)
        .await;
    let err = client.call("tasks.task.get", &()).await.unwrap_err();
    let api = err.api().unwrap();
    assert!(api.code.starts_with("BITRIX_REST_V3"));
    assert_eq!(api.validation[0].field, "id");
    // v1-only features refuse on v3 instead of half-working
    assert!(matches!(
        client.call_batch(&Batch::new()).await,
        Err(Error::V3Unsupported(_))
    ));
    assert!(matches!(
        client.pages("x.list", &()),
        Err(Error::V3Unsupported(_))
    ));
}

#[tokio::test]
async fn rate_limit_is_retried_even_for_writes() {
    let (server, client) = portal().await;
    Mock::given(path(format!("{HOOK}crm.deal.add.json")))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error": "QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path(format!("{HOOK}crm.deal.add.json")))
        .respond_with(ok(json!(42)))
        .mount(&server)
        .await;
    let id: Id = client
        .call_json("crm.deal.add", &json!({"fields": {}}))
        .await
        .unwrap();
    assert_eq!(id, Id(42));
}

#[tokio::test]
async fn ambiguous_5xx_is_retried_only_when_idempotent() {
    let (server, client) = portal().await;
    Mock::given(path(format!("{HOOK}crm.deal.add.json")))
        .respond_with(ResponseTemplate::new(502).set_body_string("<html>bad gateway</html>"))
        .expect(1)
        .named("write: one attempt")
        .mount(&server)
        .await;
    let err = client.call("crm.deal.add", &()).await.unwrap_err();
    assert_eq!(err.api().unwrap().http_status, 502);

    Mock::given(path(format!("{HOOK}crm.deal.list.json")))
        .respond_with(ResponseTemplate::new(502).set_body_string("bad gateway"))
        .expect(3)
        .named("read: all attempts")
        .mount(&server)
        .await;
    let _ = client
        .call_opts("crm.deal.list", &(), CallOptions::idempotent())
        .await
        .unwrap_err();
}

#[tokio::test]
async fn transport_error_never_shows_the_webhook_secret() {
    let client = Client::builder("http://127.0.0.1:1/rest/1/SECRETTOKEN/")
        .allow_http_loopback()
        .build()
        .unwrap();
    let err = client.call("user.current", &()).await.unwrap_err();
    let text = format!("{err} / {err:?} / {client:?}");
    assert!(matches!(err, Error::Transport { .. }));
    assert!(!text.contains("SECRETTOKEN"), "{text}");
}

#[tokio::test]
async fn batch_order_encoding_and_partial_failure() {
    let (server, client) = portal().await;
    Mock::given(path(format!("{HOOK}batch.json")))
        .and(body_string_contains(
            r#""cmd":{"c":"crm.contact.add?fields[NAME]=Ann&fields[OPENED]=1&fields[PHONE][0][VALUE]=%2B7+900","#,
        ))
        .and(body_string_contains(r#""halt":true"#))
        .respond_with(ok(json!({
            "result": {"c": 7},
            "result_error": {"d": {"error": "", "error_description": "Contact not found"}},
            "result_total": [],
            "result_next": [],
            "result_time": {}
        })))
        .mount(&server)
        .await;

    let mut b = Batch::new();
    b.halt = true;
    b.add_as(
        "c",
        "crm.contact.add",
        &json!({"fields": {"NAME": "Ann", "OPENED": true, "PHONE": [{"VALUE": "+7 900"}]}}),
    )
    .unwrap();
    let c = "c".into();
    b.add_as(
        "d",
        "crm.deal.add",
        &json!({"fields": {"CONTACT_ID": result_ref(&c, &[]).unwrap()}}),
    )
    .unwrap();
    b.add_as("e", "user.current", &()).unwrap();

    let res = client.call_batch(&b).await.unwrap();
    assert!(res.has_errors());
    assert_eq!(res.decode::<Id>(&c).unwrap(), Id(7));
    let (failed, e) = res.errors().next().unwrap();
    assert_eq!(
        (failed.as_str(), e.description.as_str()),
        ("d", "Contact not found")
    );
    assert!(!res.executed(&"e".into()));
    let msg = res.get(&"e".into()).unwrap_err().to_string();
    assert!(msg.contains("did not run"), "{msg}");
}

#[tokio::test]
async fn batch_over_fifty_is_refused_and_chunked_keeps_partial_results() {
    let (server, client) = portal().await;
    let mut b = Batch::new();
    for _ in 0..60 {
        b.add("user.current", &()).unwrap();
    }
    assert!(matches!(
        client.call_batch(&b).await,
        Err(Error::BatchTooLong(60))
    ));

    let first: serde_json::Map<_, _> = (1..=50).map(|i| (format!("cmd{i}"), json!(i))).collect();
    Mock::given(path(format!("{HOOK}batch.json")))
        .respond_with(ok(json!({"result": first, "result_error": []})))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path(format!("{HOOK}batch.json")))
        .respond_with(
            ResponseTemplate::new(500).set_body_json(json!({"error": "INTERNAL_SERVER_ERROR"})),
        )
        .mount(&server)
        .await;
    match client.call_batch_chunked(&b).await {
        Err(Error::Chunked { chunk, partial, .. }) => {
            assert_eq!(chunk, 1);
            assert_eq!(partial.ids().len(), 50);
            assert_eq!(partial.decode::<Id>(&"cmd50".into()).unwrap(), Id(50));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn pager_walks_until_next_is_absent() {
    let (server, client) = portal().await;
    let page = |rows: Vec<u64>, next: Option<u64>| {
        let mut body = json!({"result": rows.iter().map(|i| json!({"ID": i.to_string()})).collect::<Vec<_>>(), "total": 5});
        if let Some(n) = next {
            body["next"] = json!(n);
        }
        ResponseTemplate::new(200).set_body_json(body)
    };
    for (start, rows, next) in [
        (0, vec![1, 2], Some(2)),
        (2, vec![3, 4], Some(4)),
        (4, vec![5], None),
    ] {
        Mock::given(path(format!("{HOOK}crm.deal.list.json")))
            .and(body_partial_json(json!({"start": start, "select": ["ID"]})))
            .respond_with(page(rows, next))
            .expect(1)
            .mount(&server)
            .await;
    }

    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "ID")]
        id: Id,
    }
    let mut p = client
        .pages("crm.deal.list", &json!({"select": ["ID"]}))
        .unwrap();
    let first3 = p.take(3).await.unwrap();
    assert_eq!(first3.len(), 3);
    let mut rest = Vec::new();
    while let Some(rows) = p.next_page().await.unwrap() {
        rest.extend(rows);
    }
    let ids: Vec<u64> = first3
        .iter()
        .chain(&rest)
        .map(|r| serde_json::from_str::<Row>(r.get()).unwrap().id.0)
        .collect();
    assert_eq!(ids, vec![1, 2, 3, 4, 5]);
    assert_eq!(p.total(), Some(5));
}

#[tokio::test]
async fn pager_detects_a_stalled_cursor() {
    let (server, client) = portal().await;
    Mock::given(path(format!("{HOOK}odd.list.json")))
        .respond_with(
            ok(json!([{"ID": 1}])).set_body_json(json!({"result": [{"ID": 1}], "next": 50})),
        )
        .mount(&server)
        .await;
    let mut p = client.pages("odd.list", &()).unwrap();
    p.next_page().await.unwrap();
    let err = p.next_page().await.unwrap_err();
    assert!(
        matches!(err, Error::CursorStalled { next: 50, .. }),
        "{err}"
    );
}

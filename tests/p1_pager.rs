//! REST v1 offset and scan boundaries, using loopback responses only.
use std::time::Duration;

use bitrix24::{Client, Error, Retry, ScanOptions};
use serde_json::{json, value::RawValue, Value};
use wiremock::matchers::{body_json, method};
use wiremock::{Mock, MockServer, ResponseTemplate};

const LIST: &str = "im.department.colleagues.list";

async fn setup() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/mock/", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        })
        .build()
        .unwrap();
    (server, client)
}

async fn page(server: &MockServer, body: Value, response: Value) {
    Mock::given(method("POST"))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(response))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn custom_offset_is_unique_and_follows_next_even_across_short_pages() {
    let (server, client) = setup().await;
    let params = RawValue::from_string(
        r#"{"oFfSeT":"7","ORDER":{"Z":"DESC","A":"ASC"},"filter":{"start":1,"OFFSET":3}}"#.into(),
    )
    .unwrap();
    for (offset, response) in [
        (7, json!({"result":[1,2], "next":"50", "total":4})),
        (50, json!({"result":[3], "next":u64::MAX})),
        (u64::MAX, json!({"result":[4]})),
    ] {
        page(
            &server,
            json!({
                "OFFSET":offset,"ORDER":{"Z":"DESC","A":"ASC"},"filter":{"start":1,"OFFSET":3}
            }),
            response,
        )
        .await;
    }
    let mut pager = client.pages_with_cursor(LIST, &params, "OFFSET").unwrap();
    assert_eq!(json!(pager.take(1).await.unwrap()), json!([1]));
    assert_eq!(
        json!(pager.take_with_page_limit(5, 1).await.unwrap()),
        json!([2, 3])
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
    assert!(!pager.is_exhausted());
    assert_eq!(json!(pager.next_page().await.unwrap().unwrap()), json!([4]));
    assert!(pager.is_exhausted());
    assert_eq!(pager.total(), Some(4));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 3);
    for request in requests {
        let body = std::str::from_utf8(&request.body).unwrap();
        assert!(body.contains(r#""ORDER":{"Z":"DESC","A":"ASC"}"#));
        assert_eq!(body.matches(r#""OFFSET":"#).count(), 2); // top-level and nested
        assert_eq!(body.matches(r#""start":"#).count(), 1); // only the nested key
    }
}

#[tokio::test]
async fn invalid_or_ambiguous_cursors_fail_before_http() {
    let (server, client) = setup().await;
    for name in [
        "", " ", " off", "off ", "1offset", "o.f", "off[0]", "o\nff", "ключ", "auth", "AuTh",
        "order", "FILTER", "Select", "sort",
    ] {
        assert!(matches!(
            client.pages_with_cursor(LIST, &(), name),
            Err(Error::Params(_))
        ));
    }
    for raw in [
        r#"{"offset":5,"OFFSET":7}"#,
        r#"{"OFFSET":5,"OFFSET":5}"#,
        r#"{"offset":4,"StArT":4}"#,
        r#"{"START":0}"#,
        r#"{"Auth":null}"#,
        r#"{"offset":-1}"#,
        r#"{"offset":1.2}"#,
        r#"{"offset":"18446744073709551616"}"#,
        r#"{"offset":null}"#,
        r#"{"offset":{"nested":"marker"}}"#,
    ] {
        let params = RawValue::from_string(raw.into()).unwrap();
        let error = client
            .pages_with_cursor(LIST, &params, "OFFSET")
            .unwrap_err();
        assert!(matches!(error, Error::Params(_)));
        assert!(!format!("{error:?}").contains("marker"));
    }
    let v3 = Client::builder(format!("{}/rest/api/1/mock/", server.uri()))
        .allow_http_loopback()
        .build()
        .unwrap();
    assert!(matches!(
        v3.pages_with_cursor(LIST, &(), "OFFSET"),
        Err(Error::V3Unsupported("pages"))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn budget_is_per_take_and_buffered_rows_cost_no_requests() {
    let (server, client) = setup().await;
    page(
        &server,
        json!({"page_offset":0}),
        json!({"result":[1],"next":9}),
    )
    .await;
    page(&server, json!({"page_offset":9}), json!({"result":[2,3,4]})).await;
    let mut pager = client.pages_with_cursor(LIST, &(), "page_offset").unwrap();
    assert!(pager.take_with_page_limit(0, 1).await.unwrap().is_empty());
    assert!(pager.take_with_page_limit(3, 0).await.unwrap().is_empty());
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(
        json!(pager.take_with_page_limit(3, 1).await.unwrap()),
        json!([1])
    );
    assert!(!pager.is_exhausted());
    assert_eq!(
        json!(pager.take_with_page_limit(1, 1).await.unwrap()),
        json!([2])
    );
    assert!(!pager.is_exhausted());
    assert_eq!(
        json!(pager.take_with_page_limit(1, 0).await.unwrap()),
        json!([3])
    );
    assert_eq!(json!(pager.next_page().await.unwrap().unwrap()), json!([4]));
    assert!(pager.is_exhausted());
    assert!(pager.take_with_page_limit(1, 2).await.unwrap().is_empty());
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn failed_custom_page_keeps_rows_cursor_and_total() {
    let (server, client) = setup().await;
    page(
        &server,
        json!({"OFFSET":0}),
        json!({"result":[1],"next":10,"total":2}),
    )
    .await;
    for reply in [
        json!({"result":[99],"next":10,"total":99}),
        json!({"result":[99],"next":9}),
        json!({"result":[],"next":20}),
        json!({"error":"ACCESS_DENIED"}),
        json!({"result":[2]}),
    ] {
        page(&server, json!({"OFFSET":10}), reply).await;
    }
    let mut pager = client.pages_with_cursor(LIST, &(), "OFFSET").unwrap();
    for _ in 0..3 {
        assert!(matches!(
            pager.take_with_page_limit(2, 2).await,
            Err(Error::CursorStalled { .. })
        ));
        assert_eq!(pager.total(), Some(2));
        assert!(!pager.is_exhausted());
    }
    assert!(pager.take(2).await.unwrap_err().is_code("ACCESS_DENIED"));
    assert_eq!(
        json!(pager.take_with_page_limit(2, 1).await.unwrap()),
        json!([1, 2])
    );
    assert!(pager.is_exhausted());
}

#[tokio::test]
async fn page_budget_preserves_timeout_and_read_retries() {
    let (server, client) = setup().await;
    let mut pager = client
        .with_call_timeout(Duration::ZERO)
        .pages_with_cursor(LIST, &(), "OFFSET")
        .unwrap();
    assert!(matches!(
        pager.take_with_page_limit(3, 1).await,
        Err(Error::CallTimeout { attempts: 0, .. })
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
    Mock::given(method("POST"))
        .and(body_json(json!({"OFFSET":0})))
        .respond_with(ResponseTemplate::new(502))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    page(&server, json!({"OFFSET":0}), json!({"result":[7],"next":9})).await;
    let mut pager = pager.with_page_timeout(Duration::from_secs(3));
    assert_eq!(
        json!(pager.take_with_page_limit(3, 1).await.unwrap()),
        json!([7])
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
    assert!(!pager.is_exhausted());
}

#[tokio::test]
async fn descending_scan_keeps_the_last_valid_boundary_until_a_confirmed_end() {
    let (server, client) = setup().await;
    let mut request = json!({"start":-1,"order":{"ID":"DESC"},"filter":{">=ID":0}});
    page(
        &server,
        request.clone(),
        json!({"result":[{"id":11},{"id":9}]}),
    )
    .await;
    request["filter"]["<ID"] = json!(9);
    page(
        &server,
        request.clone(),
        json!({"result":[{"id":"5"}],"total":5}),
    )
    .await;
    request["filter"]["<ID"] = json!(5);
    for reply in [
        json!({"result":[{"id":4},{"id":5}],"total":99}),
        json!({"result":[], "next":17, "total":99}),
        json!({"result":[{"id":4},{"id":0}]}),
    ] {
        page(&server, request.clone(), reply).await;
    }
    request["filter"]["<ID"] = json!(0);
    page(&server, request, json!({"result":[]})).await;

    let mut scan = client
        .scan(
            "tasks.task.list",
            &json!({"filter":{">=ID":0}}),
            ScanOptions::desc().id_field("id"),
        )
        .unwrap();
    assert!(matches!(
        scan.take_with_page_limit(6, 3).await,
        Err(Error::Protocol(_))
    ));
    assert!(matches!(
        scan.take(6).await,
        Err(Error::CursorStalled { next: 17, .. })
    ));
    assert_eq!(scan.total(), Some(5));
    assert!(!scan.is_exhausted());
    assert_eq!(
        json!(scan.take_with_page_limit(6, 1).await.unwrap()),
        json!([{"id":11},{"id":9},{"id":"5"},{"id":4},{"id":0}])
    );
    assert!(!scan.is_exhausted());
    assert!(scan.next_page().await.unwrap().is_none());
    assert!(scan.is_exhausted());
    assert_eq!(server.received_requests().await.unwrap().len(), 6);
}

use bitrix24::{Client, Error, Id, Retry};
use serde_json::json;
use std::time::Duration;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

fn new(portal: &MockServer, v3: bool) -> Client {
    let prefix = if v3 { "rest/api" } else { "rest" };
    Client::builder(format!("{}/{prefix}/1/test", portal.uri()))
        .allow_http_loopback()
        .build()
        .unwrap()
}

#[test]
fn precise_unsigned_ids() {
    for s in [
        "18446744073709551616",
        r#""18446744073709551616""#,
        "-1",
        "1.0",
        "1.5",
        "1e6",
        "null",
    ] {
        assert!(serde_json::from_str::<Id>(s).is_err(), "{s}");
    }
    for s in ["18446744073709551615", r#""18446744073709551615""#] {
        assert_eq!(serde_json::from_str::<Id>(s).unwrap(), Id(u64::MAX));
    }
    assert_eq!(serde_json::from_str::<Id>("0").unwrap(), Id(0));
}

#[test]
fn only_webhook_bases() {
    for url in [
        "http://example.org/rest/1/test",
        "http://127.0.0.1/rest/1/test",
        "https://example.org/rest/",
        "https://user@example.org/rest/1/test/",
        "https://example.org/rest/1/test/?x=/rest/api/",
        "https://example.org/rest/1/test/#secret",
    ] {
        assert!(Client::new(url).is_err());
    }
    assert!(Client::builder("http://example.org/rest/1/test")
        .allow_http_loopback()
        .build()
        .is_err());
    let c = Client::new("https://example.org/sub/rest/api/4/test-hook").unwrap();
    assert!(c.is_v3());
    assert!(!format!("{c:?}").contains("test-hook"));
}

#[tokio::test]
async fn malformed_success_is_not_a_page_boundary() {
    let portal = MockServer::start().await;
    let client = new(&portal, false);
    let inputs = [
        json!({"result":null}),
        json!({"result":false}),
        json!({}),
        json!({"result":[],"next":"bad"}),
        json!({"error":{"message":"unexpected"}}),
        json!({"result":[],"next":0,"total":"4"}),
    ];
    for v in inputs {
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(v))
            .up_to_n_times(1)
            .mount(&portal)
            .await;
    }
    assert_eq!(
        client.call("profile", &()).await.unwrap().result.get(),
        "null"
    );
    assert!(!client.call_json::<bool, _>("profile", &()).await.unwrap());
    assert!(matches!(
        client.call("profile", &()).await,
        Err(Error::Protocol(_))
    ));
    assert!(matches!(
        client.call("profile", &()).await,
        Err(Error::Protocol("invalid next"))
    ));
    assert_eq!(
        client
            .call("profile", &())
            .await
            .unwrap_err()
            .api()
            .unwrap()
            .http_status,
        200
    );
    let res = client.call("profile", &()).await.unwrap();
    assert_eq!((res.next, res.total), (Some(0), Some(4)));
}

#[tokio::test]
async fn ambiguous_envelopes_do_not_confirm_or_replay_calls() {
    for (status, body) in [
        (200, r#"{"result":71,"next":5,"next":5}"#),
        (200, r#"{"total":0,"total":"7","result":71}"#),
        (200, r#"{"result":71,"total":null}"#),
        (200, r#"{"result":71,"time":{},"time":null}"#),
        (
            200,
            r#"{"time":{},"time":{},"error":"QUERY_LIMIT_EXCEEDED"}"#,
        ),
        (
            200,
            r#"{"result":71,"error":"QUERY_LIMIT_EXCEEDED","error_description":1e9999}"#,
        ),
        (200, r#"{"result":71,"result":72}"#),
        (503, r#"{"error":"DENIED","error":"QUERY_LIMIT_EXCEEDED"}"#),
        (503, r#"{"next":1,"next":2,"error":"QUERY_LIMIT_EXCEEDED"}"#),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_raw(body, "application/json"))
            .expect(1)
            .mount(&server)
            .await;
        assert!(matches!(
            new(&server, false).call("crm.deal.add", &()).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn undecodable_error_description_cannot_authorize_a_write_retry() {
    for body in [
        r#"{"error":"QUERY_LIMIT_EXCEEDED","error_description":1e9999}"#,
        r#"{"error":{"code":"QUERY_LIMIT_EXCEEDED"},"error_description":[1e9999]}"#,
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let result = new(&server, false).call("crm.deal.add", &()).await;
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        assert!(matches!(result, Err(Error::Decode { .. })));
    }
}

#[tokio::test]
async fn numeric_zero_is_a_rest_error_without_replay() {
    for status in [400, 200, 503] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(json!({
                "error":0, "error_description":"Access denied."
            })))
            .expect(1)
            .mount(&server)
            .await;
        let err = new(&server, false)
            .call("crm.requisite.list", &())
            .await
            .unwrap_err();
        let api = err.api().unwrap();
        assert_eq!((api.http_status, api.attempt), (status, 1));
        assert_eq!(api.code, "0");
        assert_eq!(api.description, "Access denied.");
    }
}

#[tokio::test]
async fn v3_list_order_survives_and_v1_helpers_never_send() {
    #[derive(serde::Serialize)]
    struct Sort {
        z: &'static str,
        a: &'static str,
    }
    let portal = MockServer::start().await;
    let client = new(&portal, true);
    Mock::given(path("/rest/api/1/test/tasks.task.list"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":{"items":[]}})))
        .expect(1)
        .mount(&portal)
        .await;
    for m in [
        "batch",
        "tasks.task.list.json",
        "/task",
        "../profile",
        "user.get?x=bad",
    ] {
        assert!(client.call(m, &()).await.is_err());
    }
    assert!(client.call("tasks.task.list", &[1, 2]).await.is_err());
    client
        .call(
            "tasks.task.list",
            &Sort {
                z: "ASC",
                a: "DESC",
            },
        )
        .await
        .unwrap();
    let received = portal.received_requests().await.unwrap();
    assert_eq!(received.len(), 1);
    assert_eq!(received[0].body, br#"{"z":"ASC","a":"DESC"}"#);
}

#[tokio::test]
async fn retry_after_above_budget_stops_without_replay() {
    let portal = MockServer::start().await;
    let client = new(&portal, true);
    for (status, code) in [
        (503, "QUERY_LIMIT_EXCEEDED"),
        (429, "BITRIX_REST_V3_EXCEPTION_RATELIMITEXCEPTION"),
    ] {
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(status)
                    .insert_header("Retry-After", "20")
                    .set_body_json(json!({"error":code,"error_description":"SENSITIVE_MARKER"})),
            )
            .up_to_n_times(1)
            .mount(&portal)
            .await;
        let err = client.call("tasks.task.add", &()).await.unwrap_err();
        assert_eq!(err.api().unwrap().retry_after, Some(20));
        assert!(err.is_code(code));
        assert!(!format!("{err} {err:?}").contains("SENSITIVE_MARKER"));
    }
    assert_eq!(portal.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn single_attempt_respects_custom_builder_and_timeout() {
    let portal = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/test", portal.uri()))
        .http_builder(reqwest::Client::builder())
        .allow_http_loopback()
        .timeout(Duration::from_millis(150))
        .retry(Retry {
            max_attempts: 3,
            ..Default::default()
        })
        .build()
        .unwrap();
    Mock::given(path("/rest/1/test/crm.deal.add.json"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(3)))
        .expect(1)
        .mount(&portal)
        .await;
    assert!(
        matches!(client.call("crm.deal.add",&()).await,Err(Error::Transport{source,..}) if source.is_timeout())
    );
}

#[cfg(feature = "multipart")]
#[tokio::test]
async fn upload_validates_before_sending_and_replays_limit_refusals_only() {
    use bitrix24::Upload;
    let portal = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/test", portal.uri()))
        .allow_http_loopback()
        .retry(Retry {
            base_delay: Duration::ZERO,
            ..Default::default()
        })
        .build()
        .unwrap();
    let form = || {
        Upload::new()
            .field("label", "demo")
            .file("file", "sample.bin", vec![0, 255, 128])
    };
    let m = "disk.folder.uploadfile";
    assert!(matches!(
        new(&portal, true).call_multipart(m, form()).await,
        Err(Error::V3Unsupported(_))
    ));
    assert!(client.call_multipart(m, form().limit(6)).await.is_err());
    assert!(client
        .call_multipart(m, form().field("auth", "test"))
        .await
        .is_err());
    assert!(portal.received_requests().await.unwrap().is_empty());
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .mount(&portal)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&portal)
        .await;
    assert!(client.call_multipart(m, form().limit(7)).await.is_err());
    let requests = portal.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for req in requests {
        assert!(req.body.windows(3).any(|b| b == [0, 255, 128]));
        assert!(String::from_utf8_lossy(&req.body).contains("sample.bin"));
    }
}

#[tokio::test]
async fn invalid_next_does_not_drop_buffered_rows() {
    let server = MockServer::start().await;
    for (start, body) in [
        (0, json!({"result":[1],"next":"1"})),
        (1, json!({"result":[2],"next":"bad"})),
    ] {
        Mock::given(wiremock::matchers::body_json(json!({"start":start})))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;
    }
    let mut pager = new(&server, false).pages("user.get", &()).unwrap();
    assert!(matches!(
        pager.take(2).await,
        Err(Error::Protocol("invalid next"))
    ));
    assert_eq!(pager.take(1).await.unwrap()[0].get(), "1");
}

#[tokio::test]
async fn decode_diagnostics_exclude_payload_values() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":"private-marker"})))
        .mount(&server)
        .await;
    let err = new(&server, false)
        .call_json::<u64, _>("user.current", &())
        .await
        .unwrap_err();
    let source = std::error::Error::source(&err).unwrap();
    assert!(!format!("{err} {err:?} {source} {source:?}").contains("private-marker"));
}

#[tokio::test]
async fn ambiguous_scan_id_never_advances_cursor() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_raw(r#"{"result":[{"ID":12,"ID":900}]}"#, "application/json"),
        )
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":[{"ID":12}]})))
        .expect(1)
        .mount(&server)
        .await;
    let mut scan = new(&server, false)
        .scan("crm.deal.list", &(), bitrix24::ScanOptions::asc())
        .unwrap();
    assert!(matches!(scan.next_page().await, Err(Error::Protocol(_))));
    assert_eq!(scan.next_page().await.unwrap().unwrap().len(), 1);
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests[0].body, requests[1].body);
}

#[tokio::test]
async fn mixed_result_and_rejection_never_replay_a_write() {
    for (status, code) in [
        (200, "QUERY_LIMIT_EXCEEDED"),
        (503, "QUERY_LIMIT_EXCEEDED"),
        (401, "expired_token"),
    ] {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(status).set_body_json(json!({"result":71,"error":code})),
            )
            .mount(&s)
            .await;
        assert!(matches!(
            new(&s, false).call("crm.deal.add", &()).await,
            Err(Error::Protocol(_))
        ));
        assert_eq!(s.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn positional_array_neither_acknowledges_a_write_nor_ends_a_list() {
    let s = MockServer::start().await;
    for (status, body) in [(200, " [71]"), (200, "[[]]"), (400, "[71]")] {
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(status)
                    .insert_header("Retry-After", "1")
                    .set_body_raw(body, "application/json"),
            )
            .up_to_n_times(1)
            .mount(&s)
            .await;
    }
    let client = new(&s, false);
    assert!(client
        .call_json::<Id, _>("crm.deal.add", &())
        .await
        .is_err());
    assert!(client
        .pages("crm.deal.list", &())
        .unwrap()
        .next_page()
        .await
        .is_err());
    let err = client.call("profile", &()).await.unwrap_err();
    let api = err.api().unwrap();
    assert_eq!((api.http_status, api.retry_after), (400, Some(1)));
}

#[tokio::test]
async fn malformed_v3_details_preserve_limiter_code_and_delay() {
    let code = "BITRIX_REST_V3_EXCEPTION_LIMITER_QUERYTIMELIMITEXCEPTION";
    for validation in [
        json!(null),
        json!([false,{"field":"name","message":"required"}]),
        json!("bad"),
    ] {
        let s = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(503)
                    .insert_header("Retry-After", "0")
                    .set_body_json(
                        json!({"error":{"code":code,"message":{},"validation":validation}}),
                    ),
            )
            .mount(&s)
            .await;
        let err = new(&s, true)
            .call_opts("tasks.task.list", &(), bitrix24::CallOptions::idempotent())
            .await
            .unwrap_err();
        assert!(err.is_code(code));
        assert_eq!(err.api().unwrap().retry_after, Some(0));
        assert_eq!(s.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn v1_sort_priority_survives_pager_and_batch() {
    #[derive(serde::Serialize)]
    #[serde(rename_all = "UPPERCASE")]
    struct Sort {
        title: &'static str,
        id: &'static str,
    }
    #[derive(serde::Serialize)]
    struct Params {
        order: Sort,
    }
    let params = Params {
        order: Sort {
            title: "ASC",
            id: "DESC",
        },
    };
    let s = MockServer::start().await;
    for result in [json!([]), json!([]), json!({"result":{"cmd1":[]}})] {
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
            .up_to_n_times(1)
            .mount(&s)
            .await;
    }
    let c = new(&s, false);
    c.call("crm.deal.list", &params).await.unwrap();
    c.pages("crm.deal.list", &params)
        .unwrap()
        .next_page()
        .await
        .unwrap();
    let mut b = bitrix24::Batch::new();
    b.add("crm.deal.list", &params).unwrap();
    assert!(!c.call_batch(&b).await.unwrap().has_errors());
    let sent = s.received_requests().await.unwrap();
    assert_eq!(sent.len(), 3);
    for req in sent {
        let raw = String::from_utf8(req.body).unwrap();
        assert!(raw.find("TITLE").unwrap() < raw.find("ID").unwrap());
    }
}

#[tokio::test]
async fn duplicate_v3_error_code_does_not_authorize_a_retry() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"error":{"code":"OPERATION_TIME_LIMIT","code":"QUERY_LIMIT_EXCEEDED"}}"#,
            "application/json",
        ))
        .mount(&server)
        .await;
    let result = new(&server, true).call("crm.deal.add", &()).await;
    assert!(matches!(
        result,
        Err(Error::Protocol("duplicate REST error code"))
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn recent_chats_preserve_results_when_the_count_is_unknown() {
    for name in ["im.recent.list", "IM.RECENT.LIST.json"] {
        let server = MockServer::start().await;
        let result = json!({"items":[{"id":"chat1"}],"hasMore":true});
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "result": result, "total": -1, "next": 1
            })))
            .expect(1)
            .mount(&server)
            .await;
        let page = new(&server, false)
            .call(name, &json!({"LIMIT":1}))
            .await
            .unwrap();
        assert_eq!(page.total, None);
        assert_eq!(page.next, Some(1));
        assert_eq!(page.decode::<serde_json::Value>().unwrap(), result);
    }
}

#[tokio::test]
async fn recent_chats_do_not_relax_other_metadata_checks() {
    for (name, body) in [
        ("crm.deal.list", r#"{"result":[],"total":-1}"#),
        ("im.recent.list", r#"{"result":{},"total":-2}"#),
        ("im.recent.list", r#"{"result":{},"total":-1,"next":-1}"#),
        ("im.recent.list", r#"{"result":{},"total":-1,"total":1}"#),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
            .expect(1)
            .mount(&server)
            .await;
        assert!(matches!(
            new(&server, false).call(name, &()).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn biconnector_nested_errors_preserve_the_response_without_replay() {
    for (name, code) in [
        ("BICONNECTOR.CONNECTOR.GET.json", "CONNECTOR_NOT_FOUND"),
        ("biconnector.dataset.get", "DATASET_NOT_FOUND"),
        ("biconnector.source.get", "SOURCE_NOT_FOUND"),
        ("biconnector.table.fields.update", "QUERY_LIMIT_EXCEEDED"),
        ("biconnector.table.fields.update", ""),
        ("biconnector.connector.add", "expired_token"),
    ] {
        let server = MockServer::start().await;
        let body = format!(
            r#"{{"result": {{"error": {{"error":"{code}", "error_description":"private detail"}}}}}}"#
        );
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body.clone(), "application/json"))
            .expect(1)
            .mount(&server)
            .await;
        let err = new(&server, false)
            .call_opts(name, &(), bitrix24::CallOptions::idempotent())
            .await
            .unwrap_err();
        let api = err.api().unwrap();
        assert_eq!(api.code, code);
        assert_eq!(api.description, "private detail");
        assert_eq!(api.raw_body, body);
        assert_eq!(api.method, name);
        assert_eq!((api.http_status, api.attempt), (200, 1));
        assert!(!format!("{err:?}").contains("private detail"));
    }
}

#[tokio::test]
async fn biconnector_numeric_zero_is_an_error_code() {
    let server = MockServer::start().await;
    let body = r#"{"result":{"error":{"error":0,"error_description":"Error creating table"}}}"#;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    let err = new(&server, false)
        .call_json::<serde_json::Value, _>("biconnector.dataset.add", &())
        .await
        .unwrap_err();
    let api = err.api().unwrap();
    assert_eq!(api.code, "0");
    assert_eq!(api.description, "Error creating table");
    assert_eq!(api.raw_body, body);
}

#[tokio::test]
async fn biconnector_codes_do_not_require_a_string_description() {
    for (error, code) in [
        (json!({"error": 0}), "0"),
        (
            json!({"error": "SOURCE_NOT_FOUND", "error_description": null}),
            "SOURCE_NOT_FOUND",
        ),
        (json!({"error": "FAILED", "error_description": 1}), "FAILED"),
    ] {
        let server = MockServer::start().await;
        let body = json!({"result":{"error":error}}).to_string();
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body.clone(), "application/json"))
            .expect(1)
            .mount(&server)
            .await;
        let err = new(&server, false)
            .call("biconnector.source.add", &())
            .await
            .unwrap_err();
        let api = err.api().unwrap();
        assert_eq!(api.code, code);
        assert!(api.description.is_empty());
        assert_eq!(api.raw_body, body);
    }
}

#[tokio::test]
async fn biconnector_nested_errors_are_limited_to_known_v1_methods() {
    let server = MockServer::start().await;
    let payload = json!({"error":{"error":"ACCESS_DENIED","error_description":"private detail"}});
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":payload})))
        .mount(&server)
        .await;
    for (v3, name) in [
        (true, "biconnector.connector.get"),
        (false, "biconnector.key.get"),
        (false, "biconnector.source.unknown"),
        (false, "biconnector.tablex.get"),
        (false, "crm.item.get"),
        (false, "batch"),
    ] {
        let value: serde_json::Value = new(&server, v3).call_json(name, &()).await.unwrap();
        assert_eq!(value, payload);
    }
}

#[tokio::test]
async fn biconnector_successes_and_other_error_shapes_stay_ordinary_data() {
    let server = MockServer::start().await;
    let client = new(&server, false);
    for result in [
        json!({"id": 17, "name": "Demo"}),
        json!([{"error":{"error":"row","error_description":"data"}}]),
        json!({"error":null}),
        json!({"error":{"error":false,"error_description":"data"}}),
        json!({"error":{"error":1.5,"error_description":"data"}}),
        json!({"error":{"error":""}}),
        json!({"error":{"error":"","error_description":""}}),
        json!({"error":{"error_description":"data"}}),
        json!({"error":{"code":"other","message":"data"}}),
        json!({"error":"data","error_description":"data"}),
    ] {
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        let value: serde_json::Value = client
            .call_json("biconnector.dataset.get", &())
            .await
            .unwrap();
        assert_eq!(value, result);
    }
}

#[tokio::test]
async fn booking_validation_preserves_numeric_fields_without_replaying_the_write() {
    let s = MockServer::start().await;
    let code = "BITRIX_REST_V3_EXCEPTION_VALIDATION_REQUESTVALIDATIONEXCEPTION";
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error": {
                "code": code,
                "message": "Validation failed",
                "validation": [
                    {"field": 1060, "message": "Resource schedule is empty"},
                    {"field": "slots", "message": "required"},
                    {"field": 0}, {"field": -1}, {"field": 1.5}, {"field": true}, {}
                ]
            }
        })))
        .expect(1)
        .mount(&s)
        .await;
    let err = new(&s, true)
        .call("booking.resource.slots.unset", &json!({"resourceId": 7}))
        .await
        .unwrap_err();
    assert!(err.is_code(code));
    let api = err.api().unwrap();
    assert_eq!(api.http_status, 400);
    let fields: Vec<_> = api.validation.iter().map(|v| v.field.as_str()).collect();
    assert_eq!(fields, ["1060", "slots", "0", "-1", "", "", ""]);
    assert_eq!(api.validation[0].message, "Resource schedule is empty");
}

#[tokio::test]
async fn recurring_deal_server_error_is_not_replayed() {
    let s = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(500).set_body_json(json!({
            "error": "INTERNAL_SERVER_ERROR", "error_description": "Internal server error"
        })))
        .expect(1)
        .mount(&s)
        .await;
    let err = new(&s, false)
        .call("crm.deal.recurring.add", &json!({"fields": {"DEAL_ID": 7}}))
        .await
        .unwrap_err();
    assert!(err.is_code("INTERNAL_SERVER_ERROR"));
    assert_eq!(err.api().unwrap().attempt, 1);
}

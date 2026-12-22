//! REST v1 list contracts exercised with a local HTTP server.

use bitrix24::{Client, Error, ScanOptions};
use serde_json::{json, value::RawValue, Value};
use wiremock::matchers::{body_json, method};
use wiremock::{Mock, MockServer, ResponseTemplate};

const DEALS: &str = "crm.deal.list";

async fn portal() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/mock/", server.uri()))
        .allow_http_loopback()
        .build()
        .unwrap();
    (server, client)
}

async fn page(server: &MockServer, request: Value, response: Value) {
    Mock::given(method("POST"))
        .and(body_json(request))
        .respond_with(ResponseTemplate::new(200).set_body_json(response))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn pages_honors_start_and_fetches_only_when_needed() {
    let (server, client) = portal().await;
    page(
        &server,
        json!({"start": 50}),
        json!({"result": [51, 52], "next": "52", "total": 54}),
    )
    .await;
    page(&server, json!({"start": 52}), json!({"result": [53, 54]})).await;

    let mut pager = client.pages(DEALS, &json!({"start": 50})).unwrap();
    assert!(pager.take(0).await.unwrap().is_empty());
    assert!(server.received_requests().await.unwrap().is_empty());
    let first = pager.take(2).await.unwrap();
    assert_eq!((first[0].get(), first[1].get()), ("51", "52"));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    assert_eq!(pager.take(1).await.unwrap()[0].get(), "53");
    let rest = pager.next_page().await.unwrap().unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].get(), "54");
    assert!(pager.next_page().await.unwrap().is_none());
    assert_eq!(pager.total(), Some(54));
}

#[tokio::test]
async fn empty_page_with_next_cannot_advance_the_cursor_or_change_the_total() {
    let (server, client) = portal().await;
    page(
        &server,
        json!({"start": 0}),
        json!({"result": [1], "next": 1, "total": 2}),
    )
    .await;
    page(
        &server,
        json!({"start": 1}),
        json!({"result": [], "next": 2, "total": 99}),
    )
    .await;
    page(&server, json!({"start": 1}), json!({"result": [2]})).await;

    let mut pager = client.pages(DEALS, &()).unwrap();
    assert!(pager.take(2).await.is_err());
    assert_eq!(pager.total(), Some(2));
    let rows = pager.take(2).await.unwrap();
    assert_eq!((rows[0].get(), rows[1].get()), ("1", "2"));
    assert!(pager.next_page().await.unwrap().is_none());
}

#[tokio::test]
async fn pages_rejects_stalled_or_empty_continuations_before_yielding_rows() {
    let (server, client) = portal().await;
    for (start, next, rows) in [
        (0, 0, json!([1])),
        (3, 3, json!([4])),
        (5, 2, json!([6])),
        (9, 10, json!([])),
    ] {
        let body = json!({"start": start});
        page(&server, body.clone(), json!({"result": rows, "next": next})).await;
        page(&server, body, json!({"result": []})).await;
        let mut pager = client
            .pages(DEALS, &json!({"start": start.to_string()}))
            .unwrap();
        assert!(
            matches!(pager.next_page().await, Err(Error::CursorStalled { next: n, .. }) if n == next)
        );
        assert!(pager.next_page().await.unwrap().is_none());
        assert!(pager.take(1).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn take_keeps_rows_after_an_api_error_and_retries_only_the_failed_offset() {
    let (server, client) = portal().await;
    page(
        &server,
        json!({"start": 0}),
        json!({"result": [1, 2], "next": 50}),
    )
    .await;
    page(
        &server,
        json!({"start": 50}),
        json!({"error": "ACCESS_DENIED"}),
    )
    .await;
    page(&server, json!({"start": 50}), json!({"result": [3]})).await;

    let mut pager = client.pages(DEALS, &()).unwrap();
    assert!(pager.take(4).await.unwrap_err().is_code("ACCESS_DENIED"));
    assert_eq!(pager.take(1).await.unwrap()[0].get(), "1");
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
    assert_eq!(json!(pager.take(4).await.unwrap()), json!([2, 3]));
    assert!(pager.next_page().await.unwrap().is_none());
}

#[tokio::test]
async fn scan_asc_uses_the_last_id_preserves_filter_and_stops_only_on_empty_rows() {
    let (server, client) = portal().await;
    let params = json!({"select": ["ID"], "filter": {"STAGE_ID": "WON"}, "order": {"ID": "asc"}});
    let mut request = json!({
        "select": ["ID"], "filter": {"STAGE_ID": "WON"},
        "order": {"ID": "ASC"}, "start": -1
    });
    page(
        &server,
        request.clone(),
        json!({"result": [{"ID": 0}, {"ID": "5"}], "next": 50}),
    )
    .await;
    request["filter"][">ID"] = json!(5);
    page(
        &server,
        request.clone(),
        json!({"result": [{"ID": "12"}, {"ID": 30}]}),
    )
    .await;
    request["filter"][">ID"] = json!(30);
    page(&server, request, json!({"result": []})).await;

    let mut pager = client.scan(DEALS, &params, ScanOptions::asc()).unwrap();
    assert!(pager.take(0).await.unwrap().is_empty());
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(
        json!(pager.take(3).await.unwrap()),
        json!([{"ID": 0}, {"ID": "5"}, {"ID": "12"}])
    );
    assert_eq!(
        json!(pager.next_page().await.unwrap().unwrap()),
        json!([{"ID": 30}])
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
    assert!(pager.next_page().await.unwrap().is_none());
    assert!(pager.next_page().await.unwrap().is_none());
    assert!(pager.take(2).await.unwrap().is_empty());
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn scan_desc_supports_distinct_field_key_and_explicit_path() {
    let (server, client) = portal().await;
    let mut request = json!({"start": -1, "order": {"ITEM_ID": "DESC"}});
    let items = |rows: Value| json!({"result": {"data": {"items": rows, "extra": []}}});
    page(&server, request.clone(), items(json!([{"id": u64::MAX}]))).await;
    request["filter"] = json!({"<ITEM_ID": u64::MAX});
    page(
        &server,
        request.clone(),
        items(json!([{"id": "13"}, {"id": 0}])),
    )
    .await;
    request["filter"]["<ITEM_ID"] = json!(0);
    page(&server, request, items(json!([]))).await;

    let options = ScanOptions::desc()
        .id_field("id")
        .id_key("ITEM_ID")
        .row_path(&["data", "items"]);
    let mut pager = client.scan("item.list", &(), options).unwrap();
    assert_eq!(
        json!(pager.take(4).await.unwrap()),
        json!([{"id": u64::MAX}, {"id": "13"}, {"id": 0}])
    );
    assert!(pager.next_page().await.unwrap().is_none());
}

#[tokio::test]
async fn scan_discards_a_bad_page_and_retries_from_the_last_valid_id() {
    let (server, client) = portal().await;
    let mut request = json!({"start": -1, "order": {"ID": "ASC"}});
    page(
        &server,
        request.clone(),
        json!({"result": [{"ID": 2}], "total": 3}),
    )
    .await;
    request["filter"] = json!({">ID": 2});
    let invalid = [
        json!([{"ID": 2}]),
        json!([{"ID": 1}]),
        json!([{"ID": 3}, {"ID": "3"}]),
        json!([{"ID": 4}, {"ID": 3}]),
        json!([{"ID": 3}, {"name": "no ID"}]),
        json!([{"ID": -1}]),
        json!([{"ID": 1.5}]),
        json!([{"ID": null}]),
        json!([{"ID": "18446744073709551616"}]),
        json!([{"ID": "invalid-id-marker"}]),
    ];
    let failures = invalid.len();
    for rows in invalid {
        page(
            &server,
            request.clone(),
            json!({"result": rows, "total": 99}),
        )
        .await;
    }
    page(&server, request, json!({"result": [{"ID": 3}, {"ID": 4}]})).await;

    let mut pager = client.scan(DEALS, &(), ScanOptions::default()).unwrap();
    for _ in 0..failures {
        let error = pager.take(3).await.unwrap_err();
        assert!(matches!(error, Error::Protocol(_)));
        assert!(!format!("{error:?} {error}").contains("invalid-id-marker"));
        assert_eq!(pager.total(), Some(3));
    }
    assert_eq!(
        json!(pager.take(3).await.unwrap()),
        json!([{"ID": 2}, {"ID": 3}, {"ID": 4}])
    );
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        failures + 2
    );
}

#[tokio::test]
async fn scan_desc_rejects_increasing_ids_and_repeated_page_boundaries() {
    let (server, client) = portal().await;
    let mut request = json!({"start": -1, "order": {"ID": "DESC"}});
    page(
        &server,
        request.clone(),
        json!({"result": [{"ID": 7}, {"ID": 8}]}),
    )
    .await;
    page(&server, request.clone(), json!({"result": [{"ID": 7}]})).await;
    request["filter"] = json!({"<ID": 7});
    page(&server, request, json!({"result": [{"ID": "7"}]})).await;

    let mut pager = client.scan(DEALS, &(), ScanOptions::desc()).unwrap();
    assert!(matches!(pager.next_page().await, Err(Error::Protocol(_))));
    assert_eq!(
        json!(pager.next_page().await.unwrap().unwrap()),
        json!([{"ID": 7}])
    );
    assert!(matches!(pager.next_page().await, Err(Error::Protocol(_))));
}

#[tokio::test]
async fn invalid_options_and_v3_are_rejected_before_http() {
    let (server, client) = portal().await;
    for start in [json!(-1), json!(0.5), json!("bad"), Value::Null] {
        assert!(matches!(
            client.pages(DEALS, &json!({"start": start})),
            Err(Error::Params(_))
        ));
    }
    for params in [
        json!({"start": 0}),
        json!({"order": "ASC"}),
        json!({"order": {"ID": "DESC"}}),
        json!({"order": {"TITLE": "ASC"}}),
        json!({"order": {"ID": "ASC", "TITLE": "ASC"}}),
        json!({"filter": []}),
        json!({"filter": {">ID": 3}}),
        json!({"filter": {">=id": 3}}),
    ] {
        assert!(matches!(
            client.scan(DEALS, &params, ScanOptions::asc()),
            Err(Error::Params(_))
        ));
    }
    assert!(matches!(
        client.scan(
            "item.list",
            &json!({"filter": {"<ITEM_ID": 2}}),
            ScanOptions::desc().id_key("ITEM_ID")
        ),
        Err(Error::Params(_))
    ));
    for options in [
        ScanOptions::asc().id_key(""),
        ScanOptions::desc().id_field(" "),
    ] {
        assert!(matches!(
            client.scan(DEALS, &(), options),
            Err(Error::Params(_))
        ));
    }
    let v3 = Client::builder(format!("{}/rest/api/1/mock/", server.uri()))
        .allow_http_loopback()
        .build()
        .unwrap();
    assert!(matches!(
        v3.pages(DEALS, &()),
        Err(Error::V3Unsupported("pages"))
    ));
    assert!(matches!(
        v3.scan(DEALS, &(), ScanOptions::asc()),
        Err(Error::V3Unsupported("scan"))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn debug_omits_parameters_and_pending_rows() {
    let (server, client) = portal().await;
    let params = json!({"filter": {"TITLE": "input-marker"}});
    page(
        &server,
        json!({"filter": {"TITLE": "input-marker"}, "start": 0}),
        json!({"result": [1, "output-marker"]}),
    )
    .await;
    let mut pager = client.pages(DEALS, &params).unwrap();
    pager.take(1).await.unwrap();
    let debug = format!("{pager:?}");
    assert!(!debug.contains("input-marker"));
    assert!(!debug.contains("output-marker"));
}

#[tokio::test]
async fn explicit_path_preserves_raw_fields_and_rejects_an_overflowing_id() {
    let (server, client) = portal().await;
    let request = json!({"order": {"ID": "ASC"}, "start": -1});
    page(&server, request.clone(), json!({"result": {"other": []}})).await;

    for body in [
        r#"{"result":{"items":[{"ID":18446744073709551616}]}}"#,
        r#"{"result":{"items":[{"ID":1, "amount":18446744073709551616}]}}"#,
    ] {
        Mock::given(method("POST"))
            .and(body_json(request.clone()))
            .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
    }

    let mut pager = client
        .scan(DEALS, &(), ScanOptions::asc().row_path(&["items"]))
        .unwrap();
    assert!(matches!(pager.next_page().await, Err(Error::NoRows { .. })));
    assert!(matches!(pager.next_page().await, Err(Error::Protocol(_))));
    let rows = pager.next_page().await.unwrap().unwrap();
    assert_eq!(rows[0].get(), r#"{"ID":1, "amount":18446744073709551616}"#);
}

#[tokio::test]
async fn pages_normalizes_only_start_and_preserves_order_on_the_wire() {
    let (server, client) = portal().await;
    let params = RawValue::from_string(
        r#"{"ORDER":{"TITLE":"ASC","ID":"DESC"},"START":"50","FILTER":{"START":"inner","NAME":"A"}}"#
            .into(),
    )
    .unwrap();
    for (offset, response) in [
        (50, json!({"result":[51],"next":100})),
        (100, json!({"result":[101]})),
    ] {
        let expected = json!({
            "ORDER":{"TITLE":"ASC","ID":"DESC"},
            "start":offset,
            "FILTER":{"START":"inner","NAME":"A"}
        });
        page(&server, expected, response).await;
    }

    let mut pages = client.pages(DEALS, &params).unwrap();
    assert_eq!(json!(pages.take(3).await.unwrap()), json!([51, 101]));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 2);
    for (request, start) in requests.iter().zip([50, 100]) {
        let body = std::str::from_utf8(&request.body).unwrap();
        assert!(body.contains(r#""ORDER":{"TITLE":"ASC","ID":"DESC"}"#));
        assert!(body.contains(r#""FILTER":{"START":"inner","NAME":"A"}"#));
        assert_eq!(body.matches(r#""start":"#).count(), 1);
        assert!(body.contains(&format!(r#""start":{start}"#)));
    }
}

#[tokio::test]
async fn scan_normalizes_reserved_names_and_extends_one_filter_on_the_wire() {
    let (server, client) = portal().await;
    let params = RawValue::from_string(
        concat!(
            r#"{"FILTER":{"STAGE_ID":"WON","<ID":70,"group":{"START":3,"ORDER":2,"FILTER":1}},"#,
            r#""ORDER":{"id":"asc"},"START":"-1","other":{"z":1,"a":2}}"#
        )
        .into(),
    )
    .unwrap();
    for (last, rows) in [
        (None, json!([{"ID":5}])),
        (Some(5), json!([{"ID":9}])),
        (Some(9), json!([])),
    ] {
        let mut expected = json!({
            "filter":{"STAGE_ID":"WON","<ID":70,"group":{"START":3,"ORDER":2,"FILTER":1}},
            "order":{"ID":"ASC"},"start":-1,"other":{"z":1,"a":2}
        });
        if let Some(id) = last {
            expected["filter"][">ID"] = json!(id);
        }
        page(&server, expected, json!({"result":rows})).await;
    }

    let mut scan = client.scan(DEALS, &params, ScanOptions::asc()).unwrap();
    assert_eq!(
        json!(scan.take(3).await.unwrap()),
        json!([{"ID":5},{"ID":9}])
    );
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 3);
    for (index, request) in requests.iter().enumerate() {
        let body = std::str::from_utf8(&request.body).unwrap();
        for key in ["filter", "order", "start"] {
            assert_eq!(body.matches(&format!(r#""{key}":"#)).count(), 1);
        }
        assert!(body.contains(
            r#""filter":{"STAGE_ID":"WON","<ID":70,"group":{"START":3,"ORDER":2,"FILTER":1}"#
        ));
        assert!(body.contains(r#""other":{"z":1,"a":2}"#));
        assert_eq!(body.matches(r#"">ID":"#).count(), usize::from(index > 0));
    }
}

#[tokio::test]
async fn ambiguous_reserved_keys_and_mixed_case_conflicts_fail_before_http() {
    let (server, client) = portal().await;
    for input in [
        r#"{"start":-1,"START":-1}"#,
        r#"{"StArT":-1,"StArT":-1}"#,
        r#"{"ORDER":{},"OrDeR":{}}"#,
        r#"{"order":{"ID":"ASC"},"order":{}}"#,
        r#"{"FILTER":{"NAME":"private-marker"},"filter":{}}"#,
        r#"{"FILTER":{"NAME":"private-marker"},"FILTER":{}}"#,
        r#"{"sTaRt":0}"#,
        r#"{"ORDER":{"ID":"DESC"}}"#,
        r#"{"ORDER":{"ID":"DESC","ID":"ASC"}}"#,
        r#"{"OrDeR":{"ID":"ASC","id":"ASC"}}"#,
        r#"{"OrDeR":{"NAME":"ASC"}}"#,
        r#"{"FILTER":[]}"#,
        r#"{"FiLtEr":{">Id":5}}"#,
        r#"{"FILTER":{">=id":5}}"#,
    ] {
        let params = RawValue::from_string(input.into()).unwrap();
        let error = client.scan(DEALS, &params, ScanOptions::asc()).unwrap_err();
        assert!(matches!(error, Error::Params(_)));
        assert!(!format!("{error:?}").contains("private-marker"));
    }
    assert!(matches!(
        client.scan(
            "item.list",
            &json!({"FiLtEr":{"<=item_id":5}}),
            ScanOptions::desc().id_key("ITEM_ID")
        ),
        Err(Error::Params(_))
    ));
    for input in [
        r#"{"START":4,"start":5}"#,
        r#"{"START":4,"START":4}"#,
        r#"{"STart":-1}"#,
        r#"{"START":null}"#,
    ] {
        let params = RawValue::from_string(input.into()).unwrap();
        assert!(matches!(
            client.pages(DEALS, &params),
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

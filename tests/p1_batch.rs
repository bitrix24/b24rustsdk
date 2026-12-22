//! Position and partial-result contracts for REST v1 batch IDs.
use bitrix24::{Batch, BatchResult, Client, CmdState, Error, Id};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn setup() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/mock/", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .build()
        .unwrap();
    (server, client)
}

async fn reply(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/rest/1/mock/batch.json"))
        .respond_with(response)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn ok(sections: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"result":sections}))
}

fn plan(n: usize) -> Batch {
    let mut batch = Batch::new();
    for _ in 0..n {
        batch.add("crm.deal.add", &()).unwrap();
    }
    batch
}

#[tokio::test]
async fn positions_follow_submission_not_response_order_or_success_count() {
    let (server, client) = setup().await;
    assert!(BatchResult::default().ids_by_position().is_empty());
    let mut batch = Batch::new();
    for key in [
        "z",
        "err",
        "empty",
        "zero",
        "text_zero",
        "flag",
        "item",
        "bad",
        "overflow",
        "a",
    ] {
        batch.add_as(key, "crm.deal.add", &()).unwrap();
    }
    reply(
        &server,
        ok(json!({
            "result":{"a":u64::MAX,"z":"31","empty":null,"zero":0,"text_zero":"0",
                      "flag":true,"item":{"id":17},"bad":-1,"overflow":"18446744073709551616"},
            "result_error":{"err":{"error":"DENIED"}}
        })),
    )
    .await;
    let result = client.call_batch(&batch).await.unwrap();
    let slots = result.ids_by_position();
    assert_eq!(slots.len(), result.order().len());
    assert_eq!(slots[0], Some(Id(31)));
    assert!(slots[1..9].iter().all(Option::is_none));
    assert_eq!(slots[9], Some(Id(u64::MAX)));
    assert_eq!(result.state(&result.order()[1]), Some(CmdState::Failed));
    assert_eq!(result.state(&result.order()[2]), Some(CmdState::Success));
    let legacy = result.ids();
    assert_eq!(legacy.len(), 10);
    assert!(legacy[1].1.as_ref().unwrap_err().is_code("DENIED"));
    assert_eq!(legacy[3].1.as_ref().unwrap(), &Id(0));
}

#[tokio::test]
async fn halted_commands_and_future_chunks_keep_their_slots() {
    let (server, client) = setup().await;
    let mut batch = plan(51);
    batch.halt = true;
    reply(
        &server,
        ok(json!({"result":{"cmd1":8},"result_error":{"cmd2":"DENIED"}})),
    )
    .await;
    let result = client.call_batch_chunked(&batch).await.unwrap();
    let slots = result.ids_by_position();
    assert_eq!(slots.len(), 51);
    assert_eq!(slots[0], Some(Id(8)));
    assert!(slots[1..].iter().all(Option::is_none));
    assert_eq!(result.state(&result.order()[2]), Some(CmdState::Skipped));
    assert_eq!(result.state(&result.order()[50]), Some(CmdState::NotSent));
    assert_eq!(result.ids().len(), 50);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn second_chunk_failure_keeps_confirmations_and_the_full_tail() {
    for partial_reply in [false, true] {
        let (server, client) = setup().await;
        let mut first = json!({});
        for n in 1..=50 {
            first[format!("cmd{n}")] = json!(1000 + n);
        }
        reply(&server, ok(json!({"result":first}))).await;
        let response = if partial_reply {
            // Missing outcomes in the same chunk must not shift cmd100.
            ok(json!({"result":{"cmd100":"1100","cmd51":1051},"result_error":{"cmd53":"DENIED"}}))
        } else {
            ResponseTemplate::new(502)
        };
        reply(&server, response).await;
        let Error::Chunked {
            chunk,
            partial,
            source,
        } = client.call_batch_chunked(&plan(101)).await.unwrap_err()
        else {
            panic!("expected a partial batch");
        };
        assert_eq!(chunk, 1);
        let slots = partial.ids_by_position();
        assert_eq!(slots.len(), partial.order().len());
        assert_eq!(slots.len(), 101);
        for (n, slot) in slots.iter().enumerate() {
            let confirmed = n < 50 || (partial_reply && matches!(n, 50 | 99));
            assert_eq!(*slot, confirmed.then_some(Id(1001 + n as u64)));
        }
        assert_eq!(partial.state(&partial.order()[51]), Some(CmdState::Unknown));
        assert_eq!(
            partial.state(&partial.order()[100]),
            Some(CmdState::NotSent)
        );
        if partial_reply {
            assert!(matches!(*source, Error::Protocol(_)));
            assert_eq!(partial.state(&partial.order()[52]), Some(CmdState::Failed));
            assert_eq!(partial.ids().len(), 53);
        } else {
            assert_eq!(source.api().unwrap().http_status, 502);
            assert_eq!(partial.ids().len(), 50);
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }
}

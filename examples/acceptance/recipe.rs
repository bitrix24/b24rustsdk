// Included by the executable batch recipe in docs/recipes.md.
use bitrix24::CmdState::{Failed, NotSent, Skipped, Success, Unknown};
use serde_json::json;
use std::time::Duration;
use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

async fn reply(server: &MockServer, response: ResponseTemplate) {
    Mock::given(path("/rest/1/test/batch.json"))
        .respond_with(response)
        .up_to_n_times(1)
        .mount(server)
        .await;
}

#[tokio::main(flavor = "current_thread")]
async fn check_recipe() {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap();
    let mut batch = Batch::new();
    batch.halt = true;
    let mut first = json!({});
    for i in 1..=50 {
        batch.add("crm.deal.add", &()).unwrap();
        first[format!("cmd{i}")] = json!(1000 + i);
    }
    let ok = ResponseTemplate::new(200).set_body_json(json!({"result":{"result":first}}));
    reply(&server, ok.clone()).await;
    let mut saved = Vec::new();
    let result = run(&client, &batch, &mut saved).await.unwrap();
    assert!(!result.has_errors());
    assert_eq!(saved.len(), 50);

    // Even when every command succeeded, a protocol error must reach the caller.
    server.reset().await;
    reply(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({
            "result":{"result":first}, "next":"bad"
        })),
    )
    .await;
    let mut confirmed = Vec::new();
    let error = run(&client, &batch, &mut confirmed).await.unwrap_err();
    assert!(
        matches!(error, RunError::Sdk(Error::Chunked { chunk: 0, partial, source })
        if matches!(*source, Error::Protocol(_)) && !partial.has_errors())
    );
    assert_eq!(confirmed, saved);

    // A success without an ID must not hide the IDs that follow it.
    server.reset().await;
    first["cmd2"] = json!(null);
    reply(
        &server,
        ResponseTemplate::new(200).set_body_json(json!({"result":{"result":first}})),
    )
    .await;
    let mut known = Vec::new();
    let error = run(&client, &batch, &mut known).await.unwrap_err();
    assert!(
        matches!(error, RunError::Partial(result) if result.state(&"cmd2".into()) == Some(Success))
    );
    saved.remove(1);
    assert_eq!(known, saved);

    for _ in 51..=120 {
        batch.add("crm.deal.add", &()).unwrap();
    }
    for timeout in [false, true] {
        server.reset().await;
        reply(&server, ok.clone()).await;
        let second = ResponseTemplate::new(200).set_body_json(json!({"result":{
            "result":{"cmd51":"1051"}, "result_error":{"cmd52":{"error":"QUERY_LIMIT_EXCEEDED"}}
        }}));
        reply(
            &server,
            if timeout {
                second.set_delay(Duration::from_secs(3))
            } else {
                second
            },
        )
        .await;
        let mut saved = Vec::new();
        let error = run(&client, &batch, &mut saved).await.unwrap_err();
        let (result, n, runs) = match error {
            RunError::Partial(result) if !timeout => {
                assert!(result
                    .get(&"cmd52".into())
                    .unwrap_err()
                    .is_code("QUERY_LIMIT_EXCEEDED"));
                (
                    result,
                    51,
                    vec![(Success, 51), (Failed, 1), (Skipped, 48), (NotSent, 20)],
                )
            }
            RunError::Sdk(Error::Chunked {
                chunk: 1,
                partial,
                source,
            }) if timeout => {
                assert!(matches!(*source, Error::Transport { .. }));
                (
                    *partial,
                    50,
                    vec![(Success, 50), (Unknown, 50), (NotSent, 20)],
                )
            }
            _ => panic!("expected a partial batch"),
        };
        let states = runs
            .into_iter()
            .flat_map(|(s, count)| std::iter::repeat_n(Some(s), count));
        assert!(result
            .order()
            .iter()
            .map(|cmd| result.state(cmd))
            .eq(states));
        assert!(saved
            .into_iter()
            .eq((1..=n).map(|i| (format!("cmd{i}").into(), Id(1000 + i)))));
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }
}

//! Batch contracts against a loopback HTTP server.

use std::time::Duration;

use bitrix24::CmdState::{Failed, NotSent, Skipped, Success, Unknown};
use bitrix24::{result_ref, Batch, BatchResult, Client, CmdId, CmdState, Error, Id};
use serde_json::{json, Value};
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn portal() -> (MockServer, Client) {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
        .allow_http_loopback()
        .build()
        .unwrap();
    (server, client)
}

fn commands(n: usize) -> Batch {
    let mut b = Batch::new();
    for _ in 0..n {
        b.add("crm.deal.add", &()).unwrap();
    }
    b
}

fn reply(sections: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"result": sections}))
}

async fn respond(server: &MockServer, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path("/rest/1/test/batch.json"))
        .respond_with(response)
        .up_to_n_times(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn invalid_key_in_command_51_prevents_every_request() {
    let (server, client) = portal().await;
    let mut b = commands(50);
    b.add("crm.deal.add", &json!({"fields": {"bad[key]": 1}}))
        .unwrap();
    assert!(client.call_batch_chunked(&b).await.is_err());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn empty_sections_do_not_confirm_fifty_writes() {
    let (server, client) = portal().await;
    respond(&server, reply(json!({"result": {}, "result_error": []}))).await;
    let error = client.call_batch(&commands(50)).await.unwrap_err();
    let Error::Chunked {
        chunk,
        source,
        partial,
        ..
    } = error
    else {
        panic!("missing partial result");
    };
    assert_eq!(chunk, 0);
    assert!(matches!(*source, Error::Protocol(_)));
    assert!(partial.has_errors());
    check_states(&partial, &[(Unknown, 50)]);
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

fn successes(first: usize, last: usize) -> Value {
    let mut values = json!({});
    for i in first..=last {
        values[format!("cmd{i}")] = json!(i);
    }
    values
}

fn check_states(result: &BatchResult, runs: &[(CmdState, usize)]) {
    let states: Vec<_> = runs
        .iter()
        .flat_map(|&(state, n)| std::iter::repeat_n(state, n))
        .collect();
    assert_eq!(result.order().len(), states.len());
    for (index, (id, state)) in result.order().iter().zip(states).enumerate() {
        assert_eq!(id.as_str(), format!("cmd{}", index + 1));
        assert_eq!(result.state(id), Some(state), "{id}");
        assert_eq!(result.executed(id), matches!(state, Success | Failed));
        assert_eq!(result.get(id).is_ok(), state == Success);
    }
    assert_eq!(result.state(&"outside".into()), None);
}

#[tokio::test]
async fn chunk_boundaries_and_wire_order() {
    for n in [0usize, 1, 50, 51, 120] {
        let (server, client) = portal().await;
        let batch = commands(n);
        for start in (1..=n).step_by(50) {
            let results = successes(start, (start + 49).min(n));
            respond(
                &server,
                reply(json!({"result": results, "result_error": []})),
            )
            .await;
        }
        if n > 50 {
            assert!(
                matches!(client.call_batch(&batch).await, Err(Error::BatchTooLong(count)) if count == n)
            );
            assert!(server.received_requests().await.unwrap().is_empty());
        }
        let result = client.call_batch_chunked(&batch).await.unwrap();
        check_states(&result, &[(Success, n)]);
        assert!(!result.has_errors());
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), n.div_ceil(50));
        for (i, request) in requests.iter().enumerate() {
            let expected = (50 * i + 1..=n.min(50 * i + 50))
                .map(|j| format!(r#""cmd{j}":"crm.deal.add?""#))
                .collect::<Vec<_>>()
                .join(",");
            assert_eq!(
                std::str::from_utf8(&request.body).unwrap(),
                format!(r#"{{"halt":false,"cmd":{{{expected}}}}}"#)
            );
        }
    }
}

#[tokio::test]
async fn timeout_on_second_chunk_keeps_first_and_never_replays_writes() {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
        .allow_http_loopback()
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap();
    respond(&server, reply(json!({"result": successes(1, 50)}))).await;
    respond(
        &server,
        reply(json!({"result": successes(51, 100)})).set_delay(Duration::from_secs(3)),
    )
    .await;
    let error = client.call_batch_chunked(&commands(120)).await.unwrap_err();
    let Error::Chunked {
        chunk,
        partial,
        source,
        ..
    } = error
    else {
        panic!("missing partial result");
    };
    assert_eq!(chunk, 1);
    assert!(matches!(*source, Error::Transport { .. }));
    check_states(&partial, &[(Success, 50), (Unknown, 50), (NotSent, 20)]);
    assert_eq!(partial.decode::<Id>(&"cmd50".into()).unwrap(), Id(50));
    assert_eq!(partial.ids().len(), 50);
    assert!(partial.has_errors());
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn failure_of_command_52_stops_only_with_halt() {
    for halt in [true, false] {
        let (server, client) = portal().await;
        let mut batch = commands(120);
        batch.halt = halt;
        respond(&server, reply(json!({"result": successes(1, 50)}))).await;
        let mut second = successes(51, if halt { 51 } else { 100 });
        second.as_object_mut().unwrap().remove("cmd52");
        respond(
            &server,
            reply(json!({
                "result": second,
                "result_error": {"cmd52": {"error": "QUERY_LIMIT_EXCEEDED"}}
            })),
        )
        .await;
        if !halt {
            respond(&server, reply(json!({"result": successes(101, 120)}))).await;
        }
        let result = client.call_batch_chunked(&batch).await.unwrap();
        assert!(result.has_errors());
        assert_eq!(result.errors().count(), 1);
        assert!(result
            .get(&"cmd52".into())
            .unwrap_err()
            .is_code("QUERY_LIMIT_EXCEEDED"));
        if halt {
            check_states(
                &result,
                &[(Success, 51), (Failed, 1), (Skipped, 48), (NotSent, 20)],
            );
        } else {
            check_states(&result, &[(Success, 51), (Failed, 1), (Success, 68)]);
            assert_eq!(result.decode::<Id>(&"cmd120".into()).unwrap(), Id(120));
        }
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), if halt { 2 } else { 3 });
        for request in requests {
            assert_eq!(request.body_json::<Value>().unwrap()["halt"], halt);
        }
    }
}

#[tokio::test]
async fn prepared_chunks_execute_separately_and_keep_original_index() {
    let (server, client) = portal().await;
    let batch = commands(51);
    let chunks = batch.prepare().unwrap();
    assert!(server.received_requests().await.unwrap().is_empty());
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].index(), 0);
    assert_eq!(chunks[0].ids().len(), 50);
    assert_eq!(chunks[1].index(), 1);
    assert_eq!(chunks[1].ids().next().unwrap().as_str(), "cmd51");
    respond(&server, reply(json!({"result": successes(1, 50)}))).await;
    respond(&server, reply(json!({"result": []}))).await;
    let mut iter = chunks.into_iter();
    let result = iter.next().unwrap().execute(&client).await.unwrap();
    check_states(&result, &[(Success, 50)]);
    let error = iter.next().unwrap().execute(&client).await.unwrap_err();
    let Error::Chunked { chunk, partial, .. } = error else {
        panic!("expected chunk error")
    };
    assert_eq!(chunk, 1);
    assert_eq!(partial.order(), &[CmdId::from("cmd51")]);
    assert_eq!(partial.state(&"cmd51".into()), Some(Unknown));
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn references_must_be_backward_local_and_halted() {
    let (server, client) = portal().await;
    for (prior, halt, marker) in [
        (1, false, "$result[cmd1]"),
        (50, true, "$result[cmd50]"),
        (100, true, "$result[cmd1]"),
        (1, true, "$result[cmd3][ID]"),
        (1, true, "$result[cmd2]"),
        (1, true, "$result[missing]"),
        (1, true, "$result[cmd1][ID] and $result[missing]"),
        (1, true, "$result[]"),
        (1, true, "$result[cmd1][bad path]"),
        (1, true, "$result[cmd1][]"),
        (1, true, "$result[cmd1][ID"),
        (1, true, "$result[cmd1"),
    ] {
        let mut b = commands(prior);
        b.halt = halt;
        b.add("crm.deal.update", &json!({"fields": [{"VALUE": marker}]}))
            .unwrap();
        b.add("user.current", &()).unwrap();
        assert!(matches!(b.prepare(), Err(Error::BadRef(_))), "{marker}");
        assert!(matches!(
            client.call_batch_chunked(&b).await,
            Err(Error::BadRef(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn nested_refs_and_php_values_are_encoded_once() {
    let (server, client) = portal().await;
    let mut b = Batch::new();
    b.halt = true;
    b.add_as("z", "crm.contact.list", &()).unwrap();
    let marker = result_ref(&"z".into(), &["0", "ID"]).unwrap();
    b.add_as(
        "a",
        "crm.deal.add",
        &json!({
            "fields": {
                "ACTIVE": false, "CLEAR": null, "EMPTY": {}, "LIST": [],
                "LINKS": [{"ID": marker}], "OPENED": true, "TITLE": "A+B & Я%"
            }
        }),
    )
    .unwrap();
    respond(&server, reply(json!({
        "result": {"a": null, "z": false},
        "result_error": [], "result_next": {"z": "50"}, "result_total": {"z": 77}, "result_time": []
    }))).await;
    let result = client.call_batch(&b).await.unwrap();
    assert_eq!(result.order(), &[CmdId::from("z"), CmdId::from("a")]);
    assert_eq!(result.next(&"z".into()), Some(50));
    assert_eq!(result.total(&"z".into()), Some(77));
    assert_eq!(result.state(&"a".into()), Some(Success));
    assert_eq!(result.get(&"a".into()).unwrap().get(), "null");
    assert!(!result.decode::<bool>(&"z".into()).unwrap());
    let requests = server.received_requests().await.unwrap();
    let body = std::str::from_utf8(&requests[0].body).unwrap();
    assert!(
        body.contains(concat!(
            r#""cmd":{"z":"crm.contact.list?","a":"crm.deal.add?fields[ACTIVE]=0&fields[CLEAR]="#,
            "&fields[LINKS][0][ID]=%24result%5Bz%5D%5B0%5D%5BID%5D&fields[OPENED]=1",
            r#"&fields[TITLE]=A%2BB+%26+%D0%AF%25""#
        )),
        "{body}"
    );
}

#[tokio::test]
async fn invalid_last_method_or_excess_depth_stops_the_plan() {
    let (server, client) = portal().await;
    let nested = |depth| (0..depth).fold(json!(1), |inner, _| json!({"child":inner}));
    let mut valid = Batch::new();
    valid.add("crm.deal.add", &nested(64)).unwrap();
    assert!(valid.prepare().is_ok());
    for (name, fields) in [
        ("crm.deal.add", nested(65)),
        ("crm.deal.add", json!({"items": [{"x[y]": true}]})),
        ("", json!({})),
        ("user.current?x=1", json!({})),
        ("../user.current", json!({})),
    ] {
        let mut batch = commands(119);
        batch.add(name, &fields).unwrap();
        assert!(matches!(
            client.call_batch_chunked(&batch).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn v3_rejects_even_empty_and_prepared_batches_locally() {
    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/api/1/test/", server.uri()))
        .allow_http_loopback()
        .build()
        .unwrap();
    for batch in [Batch::new(), commands(1)] {
        assert!(matches!(
            client.call_batch(&batch).await,
            Err(Error::V3Unsupported(_))
        ));
        assert!(matches!(
            client.call_batch_chunked(&batch).await,
            Err(Error::V3Unsupported(_))
        ));
        for chunk in batch.prepare().unwrap() {
            assert!(matches!(
                chunk.execute(&client).await,
                Err(Error::V3Unsupported(_))
            ));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn malformed_section_keeps_confirmed_ids_in_the_failing_chunk() {
    let (server, client) = portal().await;
    respond(&server, reply(json!({"result": successes(1, 50)}))).await;
    respond(
        &server,
        reply(json!({
            "result": {"cmd51": "501", "cmd100": 999},
            "result_error": ["invalid"],
            "result_next": {"cmd51": "not a number", "cmd100": 12}
        })),
    )
    .await;
    let error = client.call_batch_chunked(&commands(120)).await.unwrap_err();
    let Error::Chunked {
        chunk,
        partial,
        source,
        ..
    } = error
    else {
        panic!("missing partial")
    };
    assert_eq!(chunk, 1);
    assert!(matches!(*source, Error::Protocol(_)));
    check_states(
        &partial,
        &[(Success, 51), (Unknown, 48), (Success, 1), (NotSent, 20)],
    );
    assert_eq!(partial.decode::<Id>(&"cmd51".into()).unwrap(), Id(501));
    assert_eq!(partial.decode::<Id>(&"cmd100".into()).unwrap(), Id(999));
    assert_eq!(partial.next(&"cmd100".into()), Some(12));
    assert_eq!(partial.ids().len(), 52);
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn malformed_sections_and_metadata_are_protocol_errors() {
    let (server, client) = portal().await;
    for (field, bad) in [
        ("result_error", json!(null)),
        ("result_time", json!(true)),
        ("result_next", json!([1])),
        ("result_next", json!({"cmd1": "bad"})),
        ("result_total", json!("not a map")),
        ("result_total", json!({"cmd1": -1})),
        ("result_total", json!({"other": 9})),
    ] {
        let mut data = json!({"result":{"cmd1":17}});
        data[field] = bad;
        respond(&server, reply(data)).await;
        let error = client.call_batch(&commands(1)).await.unwrap_err();
        let Error::Chunked {
            source, partial, ..
        } = error
        else {
            panic!("missing partial")
        };
        assert!(matches!(*source, Error::Protocol(_)), "{field}");
        assert_eq!(partial.decode::<Id>(&"cmd1".into()).unwrap(), Id(17));
    }
}

#[tokio::test]
async fn broken_result_section_keeps_errors_and_only_skips_after_a_failure() {
    let (server, client) = portal().await;
    let mut batch = commands(3);
    batch.halt = true;
    respond(
        &server,
        reply(json!({
            "result": "invalid",
            "result_error": {"cmd2": {"error_description": "denied"}}
        })),
    )
    .await;
    let error = client.call_batch(&batch).await.unwrap_err();
    let Error::Chunked {
        partial, source, ..
    } = error
    else {
        panic!("missing partial")
    };
    assert!(matches!(*source, Error::Protocol(_)));
    check_states(&partial, &[(Unknown, 1), (Failed, 1), (Skipped, 1)]);
    assert_eq!(partial.errors().next().unwrap().1.description, "denied");
}

#[tokio::test]
async fn conflicting_outcomes_and_unexpected_ids_are_never_silent() {
    let (server, client) = portal().await;
    respond(
        &server,
        reply(json!({
            "result": {"cmd1": 5, "cmd2": "response-marker", "outside": 7},
            "result_error": {"cmd1": "DENIED", "cmd3": null}
        })),
    )
    .await;
    let mut batch = commands(2);
    batch
        .add("crm.deal.add", &json!({"name":"request-marker"}))
        .unwrap();
    assert!(!format!("{batch:?} {:?}", batch.prepare().unwrap()).contains("request-marker"));
    let error = client.call_batch(&batch).await.unwrap_err();
    assert!(!format!("{error} {error:?}").contains("response-marker"));
    let Error::Chunked {
        partial, source, ..
    } = error
    else {
        panic!("missing partial")
    };
    assert!(matches!(*source, Error::Protocol(_)));
    check_states(&partial, &[(Unknown, 1), (Success, 1), (Unknown, 1)]);
    assert_eq!(
        partial.decode::<String>(&"cmd2".into()).unwrap(),
        "response-marker"
    );
}

#[tokio::test]
async fn duplicate_json_keys_do_not_select_an_arbitrary_id() {
    let (server, client) = portal().await;
    for sections in [
        r#"{"result":{"cmd1":5,"cmd1":6,"cmd1":7,"cmd2":8}}"#,
        r#"{"result":{"cmd2":8},"result_error":{"cmd1":"A","cmd1":"B"}}"#,
        r#"{"result":{"cmd2":8},"result_error":{},"result_error":{"cmd1":"A"}}"#,
        r#"{"result":{"cmd1":5,"cmd2":8},"result_error":{"cmd1":"A"},"result_error":{}}"#,
        r#"{"result":{"cmd1":5,"cmd2":8},"result_error":{},"result_error":{"cmd1":"A"}}"#,
    ] {
        let response = format!(r#"{{"result":{sections}}}"#);
        respond(
            &server,
            ResponseTemplate::new(200).set_body_raw(response, "application/json"),
        )
        .await;
        let error = client.call_batch(&commands(2)).await.unwrap_err();
        let Error::Chunked {
            partial, source, ..
        } = error
        else {
            panic!("missing partial")
        };
        assert!(matches!(*source, Error::Protocol(_)));
        check_states(&partial, &[(Unknown, 1), (Success, 1)]);
        assert_eq!(partial.decode::<Id>(&"cmd2".into()).unwrap(), Id(8));
    }
}

#[tokio::test]
async fn invalid_method_in_last_chunk_prevents_writes() {
    let (server, client) = portal().await;
    let mut batch = commands(50);
    batch.add("crm..deal.add", &()).unwrap();
    assert!(matches!(
        client.call_batch_chunked(&batch).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn command_ids_cannot_be_php_array_indices_but_paths_can() {
    let mut batch = Batch::new();
    for id in ["0", "1", "11"] {
        assert!(batch.add_as(id, "profile", &()).is_err());
    }
    let id = batch.add("user.get", &()).unwrap();
    assert_eq!(
        result_ref(&id, &["0", "ID"]).unwrap(),
        "$result[cmd1][0][ID]"
    );
}

#[tokio::test]
async fn outer_metadata_error_preserves_confirmed_ids() {
    for metadata in [
        r#""next":"bad""#,
        r#""total":"bad""#,
        r#""next":10,"next":20"#,
        r#""total":10,"total":20"#,
        r#""time":{"operating":1},"time":{"operating":2}"#,
        r#""time":null,"t\u0069me":{}"#,
        r#""next":null,"n\u0065xt":0"#,
    ] {
        let (server, client) = portal().await;
        let body = format!(r#"{{"result":{{"result":{{"cmd1":71}}}},{metadata}}}"#);
        for _ in 0..2 {
            respond(
                &server,
                ResponseTemplate::new(200).set_body_raw(body.clone(), "application/json"),
            )
            .await;
        }
        let Error::Chunked {
            source, partial, ..
        } = client.call_batch_chunked(&commands(1)).await.unwrap_err()
        else {
            panic!()
        };
        assert!(matches!(*source, Error::Protocol(_)));
        check_states(&partial, &[(Success, 1)]);
        assert_eq!(partial.ids_by_position(), [Some(Id(71))]);
        assert!(matches!(
            client.call("batch", &()).await,
            Err(Error::Protocol(_))
        ));
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }
}

#[tokio::test]
async fn ambiguous_batch_envelopes_never_confirm_or_replay_writes() {
    for body in [
        r#"{"result":{"result":{"cmd1":71}},"result":{"result":{"cmd1":72}}}"#,
        r#"{"result":{"result":{"cmd1":71},"result":{"cmd1":72}}}"#,
        r#"{"next":1,"result":{"result":{"cmd1":71}},"result":null,"next":2}"#,
        r#"{"result":{"result":{"cmd1":71}},"error":"DENIED","error":"QUERY_LIMIT_EXCEEDED"}"#,
        r#"{"total":1,"result":{"result":{"cmd1":71}},"error":"QUERY_LIMIT_EXCEEDED","total":2}"#,
        r#"{"result":{"result":{"cmd1":71}},"error":0}"#,
        r#"{"time":{},"result":{"result":{"cmd1":71}},"error":"QUERY_LIMIT_EXCEEDED","time":{}}"#,
    ] {
        let (server, client) = portal().await;
        respond(
            &server,
            ResponseTemplate::new(200).set_body_raw(body, "application/json"),
        )
        .await;
        let Error::Chunked {
            source, partial, ..
        } = client.call_batch_chunked(&commands(1)).await.unwrap_err()
        else {
            panic!()
        };
        assert!(matches!(*source, Error::Protocol(_)));
        check_states(&partial, &[(Unknown, 1)]);
        assert_eq!(partial.ids_by_position(), [None]);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn metadata_for_skipped_commands_is_rejected_without_losing_outcomes() {
    for (field, value) in [
        ("result_next", json!(50)),
        ("result_total", json!(60)),
        ("result_time", json!({})),
    ] {
        let (server, client) = portal().await;
        let mut batch = commands(51);
        batch.halt = true;
        let mut data = json!({
            "result":{"cmd1":71}, "result_error":{"cmd2":"DENIED"},
            "result_next":{"cmd1":50}, "result_total":{"cmd1":60}
        });
        data[field]["cmd3"] = value;
        respond(&server, reply(data)).await;
        let Error::Chunked {
            source, partial, ..
        } = client.call_batch_chunked(&batch).await.unwrap_err()
        else {
            panic!()
        };
        assert!(matches!(*source, Error::Protocol(_)));
        check_states(
            &partial,
            &[(Success, 1), (Failed, 1), (Unknown, 48), (NotSent, 1)],
        );
        assert_eq!(partial.decode::<Id>(&"cmd1".into()).unwrap(), Id(71));
        assert!(partial.get(&"cmd2".into()).unwrap_err().is_code("DENIED"));
        assert_eq!(partial.next(&"cmd1".into()), Some(50));
        assert_eq!(partial.total(&"cmd1".into()), Some(60));
        assert_eq!(partial.next(&"cmd3".into()), None);
        assert_eq!(partial.total(&"cmd3".into()), None);
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn outcomes_after_halt_make_missing_commands_unknown() {
    let (server, client) = portal().await;
    let mut batch = commands(4);
    batch.halt = true;
    respond(
        &server,
        reply(json!({"result":{"cmd3":73},"result_error":{"cmd1":{"error":"DENIED"}}})),
    )
    .await;
    let Error::Chunked { partial, .. } = client.call_batch(&batch).await.unwrap_err() else {
        panic!()
    };
    let states = partial
        .order()
        .iter()
        .map(|id| partial.state(id).unwrap())
        .collect::<Vec<_>>();
    assert_eq!(states, [Failed, Unknown, Success, Unknown]);
}

#[tokio::test]
async fn nested_batch_in_later_chunk_blocks_the_first_request() {
    let (server, client) = portal().await;
    for name in ["batch", "BaTcH"] {
        let mut batch = commands(50);
        batch.add(name, &()).unwrap();
        assert!(client.call_batch_chunked(&batch).await.is_err());
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

fn raw_reply(body: String) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_raw(body, "application/json")
}

#[tokio::test]
async fn command_error_with_numeric_zero_keeps_the_code() {
    let (server, client) = portal().await;
    for code in ["0", r#""0""#] {
        respond(&server, raw_reply(format!(
            r#"{{"result":{{"result":{{}},"result_error":{{"cmd1":{{"error":{code},"error_description":"Access denied."}}}}}}}}"#
        ))).await;
        let result = client.call_batch(&commands(1)).await.unwrap();
        assert_eq!(result.state(&"cmd1".into()), Some(Failed), "{code}");
        let error = result.get(&"cmd1".into()).unwrap_err();
        assert_eq!(error.code(), Some("0"), "{code}");
        assert!(error.is_code("0"), "{code}");
        assert_eq!(error.api().unwrap().description, "Access denied.", "{code}");
    }
}

#[tokio::test]
async fn metadata_strings_are_decoded_before_reading_digits() {
    let (server, client) = portal().await;
    for (next, total, expect) in [
        (r#""50""#, r#""99""#, (50, 99)),
        (r#""\u0035\u0030""#, r#""\u0039\u0039""#, (50, 99)),
        (r#""5\u0030""#, "77", (50, 77)),
        ("0", r#""\u0030""#, (0, 0)),
        (r#""18446744073709551615""#, "1", (u64::MAX, 1)),
    ] {
        respond(&server, raw_reply(format!(
            r#"{{"result":{{"result":{{"cmd1":17}},"result_next":{{"cmd1":{next}}},"result_total":{{"cmd1":{total}}}}}}}"#
        ))).await;
        let result = client.call_batch(&commands(1)).await.unwrap();
        let cmd = CmdId::from("cmd1");
        assert_eq!(
            (result.next(&cmd), result.total(&cmd)),
            (Some(expect.0), Some(expect.1)),
            "{next} {total}"
        );
    }
}

#[tokio::test]
async fn metadata_that_is_not_a_plain_unsigned_integer_stays_a_protocol_error() {
    let (server, client) = portal().await;
    for field in ["result_next", "result_total"] {
        for bad in [
            r#""\u002d1""#,
            r#""-1""#,
            r#""+5""#,
            r#""\u002b5""#,
            r#""5\u002e0""#,
            r#""5.0""#,
            "50.0",
            "5e1",
            r#""5e1""#,
            r#""""#,
            r#"" 50""#,
            r#""\u002050""#,
            r#""50 ""#,
            r#""\u0661""#,
            r#""18446744073709551616""#,
            "18446744073709551616",
            "true",
            "[50]",
        ] {
            respond(
                &server,
                raw_reply(format!(
                    r#"{{"result":{{"result":{{"cmd1":17}},"{field}":{{"cmd1":{bad}}}}}}}"#
                )),
            )
            .await;
            let error = client.call_batch(&commands(1)).await.unwrap_err();
            let Error::Chunked {
                source, partial, ..
            } = error
            else {
                panic!("missing partial: {field} {bad}")
            };
            assert!(matches!(*source, Error::Protocol(_)), "{field} {bad}");
            assert_eq!(
                partial.decode::<Id>(&"cmd1".into()).unwrap(),
                Id(17),
                "{field} {bad}"
            );
        }
    }
}

#[tokio::test]
async fn command_error_description_is_read_like_a_single_call() {
    let (server, client) = portal().await;
    for code in ["0", r#""DENIED""#] {
        for (description, expect) in [
            (r#","error_description":"Access denied.""#, "Access denied."),
            (
                r#","error_description":["Access denied."]"#,
                r#"["Access denied."]"#,
            ),
            (r#","error_description":42"#, "42"),
            (r#","error_description":null"#, ""),
            ("", ""),
        ] {
            respond(
                &server,
                raw_reply(format!(
                    r#"{{"result":{{"result":{{}},"result_error":{{"cmd1":{{"error":{code}{description}}}}}}}}}"#
                )),
            )
            .await;
            let result = client.call_batch(&commands(1)).await.unwrap();
            let error = result.get(&"cmd1".into()).unwrap_err();
            assert_eq!(
                error.code(),
                Some(code.trim_matches('"')),
                "{code} {description}"
            );
            assert_eq!(
                error.api().unwrap().description,
                expect,
                "{code} {description}"
            );
        }
    }
}

#[tokio::test]
async fn command_error_with_other_numeric_code_keeps_its_previous_reading() {
    let (server, client) = portal().await;
    for (description, expect) in [
        (r#""Access denied.""#, "Access denied."),
        ("42", ""),
        (r#"["Access denied."]"#, ""),
    ] {
        respond(
            &server,
            raw_reply(format!(
                r#"{{"result":{{"result":{{}},"result_error":{{"cmd1":{{"error":1,"error_description":{description}}}}}}}}}"#
            )),
        )
        .await;
        let result = client.call_batch(&commands(1)).await.unwrap();
        let error = result.get(&"cmd1".into()).unwrap_err();
        assert_eq!(error.code(), None, "{description}");
        assert_eq!(error.api().unwrap().description, expect, "{description}");
    }
}

#[tokio::test]
async fn recent_chats_unknown_total_does_not_fail_a_mixed_batch() {
    let (server, client) = portal().await;
    let mut batch = Batch::new();
    let chats = batch.add("im.recent.list", &json!({"LIMIT": 1})).unwrap();
    let deals = batch.add("crm.deal.list", &()).unwrap();
    respond(
        &server,
        reply(json!({
            "result": {"cmd1":{"items":[{"id":"chat1"}]}, "cmd2":[]},
            "result_total":{"cmd1":-1,"cmd2":0},
            "result_next":{"cmd1":1}
        })),
    )
    .await;
    let result = client.call_batch(&batch).await.unwrap();
    assert_eq!(result.total(&chats), None);
    assert_eq!(result.next(&chats), Some(1));
    assert_eq!(result.total(&deals), Some(0));
    assert_eq!(
        result.decode::<Value>(&chats).unwrap()["items"][0]["id"],
        "chat1"
    );
}

#![cfg(feature = "test-support")]

use bitrix24::testing::{
    Mismatch, Portal, Reply,
    Version::{V1, V3},
};
use bitrix24::Error;
use serde_json::json;

#[tokio::test]
async fn versions_and_queues_are_independent() {
    let mut portal = Portal::start().await;
    let method = "crm.requisite.list";
    for (version, n) in [(V1, 1), (V3, 3), (V1, 2)] {
        portal
            .enqueue(version, method, Reply::ok(json!(n)))
            .unwrap();
    }
    let legacy = portal.client(V1).unwrap();
    let modern = portal.client(V3).unwrap();
    for (client, n) in [(&legacy, 1), (&modern, 3), (&legacy, 2), (&legacy, 2)] {
        let result = client.call(method, &json!({"index":n})).await.unwrap();
        assert_eq!(result.decode::<u32>().unwrap(), n);
    }
    portal.enqueue(V1, method, Reply::ok(json!(4))).unwrap();
    assert_eq!(legacy.call(method, &()).await.unwrap().result.get(), "4");
    let calls = portal.calls();
    assert_eq!(calls.len(), 5);
    assert_eq!(calls[1].version, V3);
    assert_eq!(portal.calls_to(V1, method)[1].params["index"], 2);
    portal.verify().unwrap();
    portal.reset().await;
    assert!(portal.calls().is_empty());
    assert_eq!(calls[0].params["index"], 1);
    assert!(legacy.call(method, &()).await.is_err());
    assert!(matches!(
        portal.verify(),
        Err(Mismatch {
            unexpected: 1,
            unused: 0,
            ..
        })
    ));
}

#[tokio::test]
async fn check_unexpected_and_unused_even_when_a_call_error_is_handled() {
    let mut portal = Portal::start().await;
    let client = portal.client(V1).unwrap();
    portal
        .enqueue(
            V1,
            "user.get",
            Reply::json(403, json!({"error":"ACCESS_DENIED"})).unwrap(),
        )
        .unwrap();
    portal
        .enqueue(V1, "user.get", Reply::ok(json!([])))
        .unwrap();
    assert!(
        matches!(client.call("user.get",&()).await, Err(Error::Api(api)) if api.http_status == 403)
    );
    assert!(
        matches!(client.call("user.current",&()).await, Err(Error::Api(api)) if api.http_status == 501)
    );
    assert_eq!(portal.calls()[1].method, "user.current");
    assert!(matches!(
        portal.verify(),
        Err(Mismatch {
            unexpected: 1,
            unused: 1,
            ..
        })
    ));
    portal.reset().await;
    portal.verify().unwrap();
    for method in ["", "a/b", "a.json"] {
        assert!(portal.enqueue(V3, method, Reply::ok(json!(1))).is_err());
    }
    for status in [0, 199, 204, 205, 304] {
        assert!(Reply::json(status, json!({})).is_err());
    }
    assert!(Reply::json(600, json!({})).is_err());
    portal.verify().unwrap();
}

#[tokio::test]
async fn cloned_clients_consume_a_single_queue() {
    let portal = Portal::start().await;
    for n in 1..=2 {
        portal.enqueue(V1, "profile", Reply::ok(json!(n))).unwrap();
    }
    let one = portal.client(V1).unwrap();
    let two = one.clone();
    let (a, b) = tokio::join!(one.call("profile", &()), two.call("profile", &()));
    let mut ids = [
        a.unwrap().decode::<i32>().unwrap(),
        b.unwrap().decode().unwrap(),
    ];
    ids.sort();
    assert_eq!(ids, [1, 2]);
    portal.verify().unwrap();
}

#[tokio::test]
async fn v3_batch_route_accepts_the_command_array() {
    let portal = Portal::start().await;
    portal
        .enqueue(V3, "batch", Reply::ok(json!([{"item":{"id":7}}, 5])))
        .unwrap();
    let client = portal.client(V3).unwrap();
    let mut batch = bitrix24::BatchV3::new();
    let deal = batch.add("crm.deal.get", &json!({"id":7})).unwrap();
    let count = batch.add("crm.deal.count", &()).unwrap();
    let result = client.call_batch_v3(&batch).await.unwrap();
    assert_eq!(result.decode::<u32>(count).unwrap(), 5);
    assert_eq!(
        result.decode::<serde_json::Value>(deal).unwrap()["item"]["id"],
        7
    );
    let calls = portal.calls_to(V3, "batch");
    assert_eq!(
        calls[0].params,
        json!([{"method":"crm.deal.get","query":{"id":7}},{"method":"crm.deal.count","query":{}}])
    );
    for method in ["Batch", "BATCH"] {
        assert!(matches!(
            portal.enqueue(V3, method, Reply::ok(json!([]))),
            Err(Error::Params(_))
        ));
    }
    portal.verify().unwrap();
}

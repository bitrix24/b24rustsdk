//! End to end: REST v1 batch (build, send, demultiplex) and REST v3 batch
//! against the in-process HTTP/1 server.

mod common;

use bitrix24::{Batch, BatchV3};
use common::server::{client_runtime, envelope, Reply, Server};
use common::{data, Config, Suite};
use hyper::body::Bytes;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fmt::Write as _;

/// A batch response for commands `cmd{first}..cmd{first+n-1}`; each command
/// result is `result(i)`. Commands in `errors` fail with an object-form error.
fn batch_body(first: usize, n: usize, result: impl Fn(usize) -> String, errors: &[usize]) -> Bytes {
    let mut ok = String::from("{");
    let mut err = String::new();
    let mut total = String::from("{");
    let mut next = String::from("{");
    let mut time = String::from("{");
    for i in first..first + n {
        if errors.contains(&i) {
            if !err.is_empty() {
                err.push(',');
            }
            write!(
                err,
                "\"cmd{i}\":{{\"error\":\"NOT_FOUND\",\"error_description\":\"Not found\"}}"
            )
            .unwrap();
            continue;
        }
        if ok.len() > 1 {
            ok.push(',');
            total.push(',');
            next.push(',');
            time.push(',');
        }
        write!(ok, "\"cmd{i}\":{}", result(i)).unwrap();
        write!(total, "\"cmd{i}\":5000").unwrap();
        write!(next, "\"cmd{i}\":50").unwrap();
        write!(
            time,
            "\"cmd{i}\":{{\"start\":1.0,\"finish\":1.1,\"duration\":0.1,\"processing\":0.1}}"
        )
        .unwrap();
    }
    let err = if err.is_empty() {
        "[]".to_owned()
    } else {
        format!("{{{err}}}")
    };
    envelope(&format!(
        "{{\"result\":{ok}}},\"result_error\":{err},\"result_total\":{total}}},\"result_next\":{next}}},\"result_time\":{time}}}}}"
    ))
}

/// First command id in a v1 batch request body.
fn first_id(body: &[u8]) -> usize {
    let s = std::str::from_utf8(body).unwrap();
    let at = s.find("\"cmd\":{\"cmd").expect("cmd map") + "\"cmd\":{\"cmd".len();
    let end = s[at..].find('"').unwrap();
    s[at..at + end].parse().unwrap()
}

fn main() {
    let mut s = Suite::from_args();

    // Routes: batch.small (ids), batch.big (50 x 50-row lists), batch.errors.
    let small: HashMap<usize, Bytes> = (0..100)
        .map(|k| {
            (
                k * 50 + 1,
                batch_body(k * 50 + 1, 50, |i| i.to_string(), &[]),
            )
        })
        .collect();
    let page = data::rows(1, 50, 60);
    let big = batch_body(1, 50, |_| page.clone(), &[]);
    let big_len = big.len();
    let errors: Vec<usize> = (1..=50).filter(|i| i % 2 == 0).collect();
    let half = batch_body(1, 50, |i| format!("{{\"ID\":\"{i}\"}}"), &errors);
    let v3_item: String = format!("{{\"item\":{}}}", data::crm_row(1, 61));
    let v3_body = envelope(&format!("[{}]", vec![v3_item.as_str(); 50].join(",")));
    let server = Server::start(4, move |method, body| match method {
        "batch" => {
            let first = first_id(body);
            let s = std::str::from_utf8(body).unwrap();
            if s.contains("crm.item.list") {
                Reply::ok(big.clone())
            } else if s.contains("crm.deal.get") {
                Reply::ok(half.clone())
            } else {
                Reply::ok(small[&first].clone())
            }
        }
        "v3:batch" => Reply::ok(v3_body.clone()),
        _ => Reply::status(404, Bytes::from_static(b"{\"error\":\"NOT_FOUND\"}")),
    });
    let client = server.client();
    let v3 = server.client_v3();
    let rt = client_runtime();

    // 50 x crm.deal.add: build plan + prepare + send + demux (small results).
    let deals: Vec<Value> = (0..50).map(data::deal_add).collect();
    s.bench(
        "batch_e2e/call50_deal_add",
        Config::default().items(50),
        || {
            let mut b = Batch::new();
            for p in &deals {
                b.add("crm.deal.add", p).unwrap();
            }
            let r = rt.block_on(client.call_batch(&b)).unwrap();
            assert!(!r.has_errors());
            r
        },
    );

    // Prebuilt plan, 50 x crm.item.list, ~5 MB response: decode + apply demux.
    let mut list_plan = Batch::new();
    for k in 0..50 {
        list_plan
            .add(
                "crm.item.list",
                &json!({"entityTypeId": 2, "start": k * 50}),
            )
            .unwrap();
    }
    s.bench(
        "batch_e2e/call50_list_5mb",
        Config::default().bytes(big_len),
        || {
            let r = rt.block_on(client.call_batch(&list_plan)).unwrap();
            assert_eq!(r.order().len(), 50);
            r
        },
    );

    // Half of the commands in result_error (object form), halt=false.
    let mut get_plan = Batch::new();
    for id in 1..=50 {
        get_plan.add("crm.deal.get", &json!({"id": id})).unwrap();
    }
    s.bench(
        "batch_e2e/call50_half_errors",
        Config::default().items(50),
        || {
            let r = rt.block_on(client.call_batch(&get_plan)).unwrap();
            assert_eq!(r.errors().count(), 25);
            r
        },
    );

    // 5000 commands -> 100 sequential chunks with small results.
    let many: Vec<Value> = (0..5000).map(data::deal_add).collect();
    let mut many_plan = Batch::new();
    for p in &many {
        many_plan.add("crm.deal.add", p).unwrap();
    }
    s.bench(
        "batch_e2e/chunked5000_deal_add",
        Config::heavy().items(5000),
        || {
            let r = rt.block_on(client.call_batch_chunked(&many_plan)).unwrap();
            assert_eq!(r.order().len(), 5000);
            r
        },
    );

    // REST v3 batch, 50 commands, ~2 KB item each.
    let mut v3_plan = BatchV3::new();
    for id in 1..=50 {
        v3_plan
            .add("crm.item.get", &json!({"entityTypeId": 2, "id": id}))
            .unwrap();
    }
    s.bench(
        "batch_e2e/v3_call50_get",
        Config::default().items(50),
        || {
            let r = rt.block_on(v3.call_batch_v3(&v3_plan)).unwrap();
            assert!(r.is_complete());
            r
        },
    );
}

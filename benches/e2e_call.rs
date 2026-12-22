//! End to end: single calls, large bodies, retries and a 1000-call fan-out
//! against the in-process HTTP/1 server on 127.0.0.1.

mod common;

use common::server::{client_runtime, envelope, Reply, Server};
use common::{count_allocs, data, latency_report, Config, Suite};
use hyper::body::Bytes;
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;
use tokio::task::JoinSet;

const PROFILE: &str = r#"{"ID":"1","ADMIN":true,"NAME":"Bench","LAST_NAME":"User","PERSONAL_GENDER":"","TIME_ZONE":"Europe/Moscow"}"#;
const QLE: &str = r#"{"error":"QUERY_LIMIT_EXCEEDED","error_description":"Too many requests"}"#;

fn main() {
    let mut s = Suite::from_args();

    let mut bodies: HashMap<String, Bytes> = HashMap::new();
    bodies.insert("profile".into(), envelope(PROFILE));
    let (row_1k, _) = data::list_of_size(1 << 10);
    bodies.insert("item.1k".into(), envelope(&row_1k));
    let mut response_sizes = Vec::new();
    for (label, size) in [("1m", 1usize << 20), ("10m", 10 << 20)] {
        let (list, _) = data::list_of_size(size);
        let body = envelope(&list);
        response_sizes.push((label, body.len()));
        bodies.insert(format!("list.{label}"), body);
    }
    let ok = envelope("true");
    let qle_counter = Arc::new(AtomicUsize::new(0));
    let counter = qle_counter.clone();
    let server = Server::start(4, move |method, _body| {
        if method == "retry.qle" {
            // Two refusals, then success: three attempts per call.
            if counter.fetch_add(1, Relaxed) % 3 != 2 {
                return Reply::status(503, Bytes::from_static(QLE.as_bytes()));
            }
            return Reply::ok(ok.clone());
        }
        match bodies.get(method) {
            Some(b) => Reply::ok(b.clone()),
            None => Reply::ok(ok.clone()),
        }
    });
    let client = server.client();
    let rt = client_runtime();

    // Sequential tiny calls over a pooled keep-alive connection.
    s.bench("call/profile_tiny", Config::default().items(1), || {
        rt.block_on(client.call("profile", &())).unwrap()
    });

    // Request body serialization + send for typical and large params.
    let typical = data::typical_params();
    let typical_len = serde_json::to_vec(&typical).unwrap().len();
    s.bench(
        "call/params_typical_1k",
        Config::default().bytes(typical_len),
        || {
            rt.block_on(client.call("crm.deal.update", &typical))
                .unwrap()
        },
    );
    for (label, size) in [("1m", 1usize << 20), ("8m", 8 << 20)] {
        let params = data::large_add(size);
        let len = serde_json::to_vec(&params).unwrap().len();
        s.bench(
            &format!("call/params_large_{label}"),
            Config::default().bytes(len),
            || rt.block_on(client.call("crm.item.add", &params)).unwrap(),
        );
    }

    // Large responses: envelope scan + result copy (response::decode).
    for (label, len) in response_sizes {
        let method = format!("list.{label}");
        s.bench(
            &format!("call/response_{label}"),
            Config::default().bytes(len),
            || rt.block_on(client.call(&method, &())).unwrap(),
        );
    }

    // QUERY_LIMIT_EXCEEDED twice, then success, zero backoff; 1 MB body is
    // rebuilt for every attempt.
    let retry_client = server.client_with_attempts(3);
    let params = data::large_add(1 << 20);
    let len = serde_json::to_vec(&params).unwrap().len();
    qle_counter.store(0, Relaxed);
    s.bench(
        "call/retry_qle_x2_params_1m",
        Config::default().bytes(len),
        || {
            rt.block_on(retry_client.call("retry.qle", &params))
                .unwrap()
        },
    );
    qle_counter.store(0, Relaxed);
    s.bench("call/retry_qle_x2_tiny", Config::default().items(1), || {
        rt.block_on(retry_client.call("retry.qle", &())).unwrap()
    });

    // Fan-out: 1000 concurrent calls (1 KB result) on a 14-worker runtime.
    // Failed calls are counted, not fatal: with an unbounded pool the client
    // can open thousands of sockets and hit descriptor or kernel limits.
    let errors = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));
    let fan = |client: &bitrix24::Client, n: usize, limit: Option<usize>| {
        let client = client.clone();
        let errors = errors.clone();
        calls.fetch_add(n, Relaxed);
        rt.block_on(async move {
            let sem = limit.map(|l| Arc::new(tokio::sync::Semaphore::new(l)));
            let mut set = JoinSet::new();
            for _ in 0..n {
                let client = client.clone();
                let sem = sem.clone();
                let errors = errors.clone();
                set.spawn(async move {
                    let _permit = match &sem {
                        Some(s) => Some(s.clone().acquire_owned().await.unwrap()),
                        None => None,
                    };
                    let t = Instant::now();
                    if client.call("item.1k", &()).await.is_err() {
                        errors.fetch_add(1, Relaxed);
                    }
                    t.elapsed().as_nanos() as f64
                });
            }
            let mut lat = Vec::with_capacity(n);
            while let Some(r) = set.join_next().await {
                lat.push(r.unwrap());
            }
            lat
        })
    };
    let fan_cfg = Config {
        samples: 15,
        min_samples: 15,
        sample_time: std::time::Duration::from_millis(1),
        warmup: std::time::Duration::from_millis(1),
        ..Config::default()
    }
    .items(1000);
    for (label, limit) in [("limit64", Some(64)), ("unbounded", None)] {
        let name = format!("call/concurrent1000_{label}");
        if !s.enabled(&name) {
            continue;
        }
        // A fresh client per variant so that pooled connections do not carry over.
        let fan_client = server.client();
        let conns_before = server.connections.load(Relaxed);
        errors.store(0, Relaxed);
        calls.store(0, Relaxed);
        s.bench(&name, fan_cfg, || fan(&fan_client, 1000, limit));
        // One more fan-out for per-call latency percentiles and allocations.
        let (lat, allocs, bytes) = count_allocs(|| fan(&fan_client, 1000, limit));
        let mut r = latency_report(
            &format!("{name}_per_call"),
            lat,
            allocs as f64 / 1000.0,
            bytes as f64 / 1000.0,
        );
        let conns = server.connections.load(Relaxed) - conns_before;
        r.extra.push(("connections_opened".into(), conns as f64));
        r.extra
            .push(("failed_calls".into(), errors.load(Relaxed) as f64));
        r.extra.push(("calls".into(), calls.load(Relaxed) as f64));
        s.emit(r);
    }
}

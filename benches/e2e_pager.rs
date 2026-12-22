//! End to end: paging synthetic lists through the real client (`pages`, `scan`).

mod common;

use bitrix24::ScanOptions;
use common::server::{client_runtime, Reply, Server};
use common::{data, Config, Suite};
use hyper::body::Bytes;
use serde_json::json;
use std::sync::Arc;

const PER_PAGE: usize = 50;
const FIELDS: usize = 20;

fn page(k: usize, pages: usize, total: usize, rows: &str) -> Bytes {
    let next = if k + 1 < pages {
        format!(",\"next\":{}", (k + 1) * PER_PAGE)
    } else {
        String::new()
    };
    Bytes::from(format!(
        "{{\"result\":{rows}{next},\"total\":{total},\"time\":{{\"start\":1.0,\"finish\":1.1,\"duration\":0.1,\"processing\":0.05,\"operating\":0}}}}"
    ))
}

fn build(total: usize) -> Vec<Bytes> {
    build_with(total, |rows| rows)
}

/// Pages whose rows sit inside a single-key wrapper, like `tasks.task.list`.
fn build_wrapped(total: usize) -> Vec<Bytes> {
    build_with(total, |rows| format!("{{\"tasks\":{rows}}}"))
}

fn build_with(total: usize, wrap: impl Fn(String) -> String) -> Vec<Bytes> {
    let pages = total / PER_PAGE;
    (0..pages)
        .map(|k| {
            let rows = data::rows((k * PER_PAGE + 1) as u64, PER_PAGE, FIELDS);
            page(k, pages, total, &wrap(rows))
        })
        .collect()
}

/// Integer following `key` in a JSON body, if present.
fn number_after(body: &str, key: &str) -> Option<i64> {
    let at = body.find(key)? + key.len();
    let rest = &body[at..];
    let end = rest
        .find(|c: char| c != '-' && !c.is_ascii_digit())
        .unwrap_or(rest.len());
    rest[..end].parse().ok()
}

fn main() {
    let mut s = Suite::from_args();

    let small = Arc::new(build(10_000));
    let large = Arc::new(build(100_000));
    let wrapped = Arc::new(build_wrapped(100_000));
    let empty = Bytes::from_static(b"{\"result\":[],\"total\":100000,\"time\":{\"operating\":0}}");
    let server = Server::start(2, move |method, body| {
        let body = std::str::from_utf8(body).unwrap();
        let start = number_after(body, "\"start\":").unwrap_or(0);
        let pages = match method {
            "crm.small.list" => &small,
            "tasks.task.list" => &wrapped,
            _ => &large,
        };
        let index = if start < 0 {
            // Scan: exclusive lower bound on ID.
            number_after(body, "\">ID\":").unwrap_or(0) as usize / PER_PAGE
        } else {
            start as usize / PER_PAGE
        };
        Reply::ok(pages.get(index).cloned().unwrap_or_else(|| empty.clone()))
    });
    let client = server.client();
    let rt = client_runtime();
    let params =
        json!({"select": ["ID", "TITLE", "STAGE_ID", "UF_*"], "filter": {"=TYPE_ID": "SALE"}});

    s.bench("pager/pages_10k", Config::heavy().items(10_000), || {
        rt.block_on(async {
            let mut p = client.pages("crm.small.list", &params).unwrap();
            let mut n = 0;
            while let Some(rows) = p.next_page().await.unwrap() {
                n += rows.len();
            }
            assert_eq!(n, 10_000);
            n
        })
    });

    s.bench("pager/pages_100k", Config::heavy().items(100_000), || {
        rt.block_on(async {
            let mut p = client.pages("crm.deal.list", &params).unwrap();
            let mut n = 0;
            while let Some(rows) = p.next_page().await.unwrap() {
                n += rows.len();
            }
            assert_eq!(n, 100_000);
            n
        })
    });

    s.bench(
        "pager/pages_wrapped_100k",
        Config::heavy().items(100_000),
        || {
            rt.block_on(async {
                let mut p = client.pages("tasks.task.list", &params).unwrap();
                let mut n = 0;
                while let Some(rows) = p.next_page().await.unwrap() {
                    n += rows.len();
                }
                assert_eq!(n, 100_000);
                n
            })
        },
    );

    s.bench(
        "pager/pages_row_path_100k",
        Config::heavy().items(100_000),
        || {
            rt.block_on(async {
                let mut p = client
                    .pages("tasks.task.list", &params)
                    .unwrap()
                    .row_path(&["tasks"]);
                let mut n = 0;
                while let Some(rows) = p.next_page().await.unwrap() {
                    n += rows.len();
                }
                assert_eq!(n, 100_000);
                n
            })
        },
    );

    s.bench("pager/take_100k", Config::heavy().items(100_000), || {
        rt.block_on(async {
            let mut p = client.pages("crm.deal.list", &params).unwrap();
            let rows = p.take(100_000).await.unwrap();
            assert_eq!(rows.len(), 100_000);
            rows.len()
        })
    });

    s.bench("pager/scan_100k", Config::heavy().items(100_000), || {
        rt.block_on(async {
            let mut p = client
                .scan("crm.deal.list", &params, ScanOptions::asc())
                .unwrap();
            let mut n = 0;
            while let Some(rows) = p.next_page().await.unwrap() {
                if rows.is_empty() {
                    break;
                }
                n += rows.len();
            }
            assert_eq!(n, 100_000);
            n
        })
    });
}

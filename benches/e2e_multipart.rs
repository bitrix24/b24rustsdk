//! End to end: multipart uploads of a 5 MB file (feature `multipart`).
//! Building the `Upload` (copying the input) is setup and is not timed.

mod common;

use bitrix24::Upload;
use common::server::{client_runtime, envelope, Reply, Server};
use common::{Config, Suite};
use hyper::body::Bytes;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;

const SIZE: usize = 5 << 20;
const QLE: &str = r#"{"error":"QUERY_LIMIT_EXCEEDED","error_description":"Too many requests"}"#;

fn main() {
    let mut s = Suite::from_args();
    let file: Vec<u8> = (0..SIZE).map(|i| (i * 31 % 251) as u8).collect();

    let ok = envelope(r#"{"ID":"77","NAME":"report.bin"}"#);
    let counter = Arc::new(AtomicUsize::new(0));
    let seen = counter.clone();
    let server = Server::start(2, move |method, _| {
        if method == "retry.upload" && seen.fetch_add(1, Relaxed) % 3 != 2 {
            return Reply::status(503, Bytes::from_static(QLE.as_bytes()));
        }
        Reply::ok(ok.clone())
    });
    let client = server.client();
    let retry = server.client_with_attempts(3);
    let rt = client_runtime();

    s.bench_with_setup(
        "multipart/file_5m",
        Config::default().bytes(SIZE),
        || {
            Upload::new()
                .field("id", "1")
                .file("fileContent", "report.bin", file.clone())
        },
        |upload| {
            rt.block_on(client.call_multipart("disk.folder.uploadfile", upload))
                .unwrap()
        },
    );

    s.bench_with_setup(
        "multipart/base64_file_5m",
        Config::default().bytes(SIZE),
        || {
            Upload::new()
                .field("id", "1")
                .base64_file("fields[file]", "report.bin", file.clone())
        },
        |upload| {
            rt.block_on(client.call_multipart("crm.documentgenerator.template.update", upload))
                .unwrap()
        },
    );

    counter.store(0, Relaxed);
    s.bench_with_setup(
        "multipart/file_5m_retry_qle_x2",
        Config::default().bytes(SIZE),
        || {
            Upload::new()
                .field("id", "1")
                .file("fileContent", "report.bin", file.clone())
        },
        |upload| {
            rt.block_on(retry.call_multipart("retry.upload", upload))
                .unwrap()
        },
    );

    counter.store(0, Relaxed);
    s.bench_with_setup(
        "multipart/base64_file_5m_retry_qle_x2",
        Config::default().bytes(SIZE),
        || {
            Upload::new()
                .field("id", "1")
                .base64_file("fields[file]", "report.bin", file.clone())
        },
        |upload| {
            rt.block_on(retry.call_multipart("retry.upload", upload))
                .unwrap()
        },
    );
}

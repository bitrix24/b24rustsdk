//! In-process HTTP/1 server on 127.0.0.1 for end-to-end benches.
//!
//! It runs on its own multi-thread tokio runtime whose threads are excluded
//! from allocation counting, so the reported allocations belong to the client.
//! Handlers should answer from precomputed bytes to keep server time small.

use std::convert::Infallible;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::{BodyExt, Full};
use hyper::body::{Bytes, Incoming};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response};
use hyper_util::rt::TokioIo;

/// Path prefix of the REST v1 webhook the bench clients use.
pub const HOOK: &str = "/rest/1/benchtoken/";
/// Path prefix of the REST v3 webhook.
pub const HOOK_V3: &str = "/rest/api/1/benchtoken/";

/// An HTTP answer.
pub struct Reply {
    pub status: u16,
    pub body: Bytes,
}

impl Reply {
    pub fn ok(body: Bytes) -> Self {
        Self { status: 200, body }
    }
    pub fn status(status: u16, body: Bytes) -> Self {
        Self { status, body }
    }
}

/// `method` is the REST method name (`profile`, `batch`, ...), prefixed with
/// `v3:` for REST v3 routes; `body` is the raw request body.
pub type Handler = dyn Fn(&str, &[u8]) -> Reply + Send + Sync;

pub struct Server {
    pub addr: SocketAddr,
    /// TCP connections accepted so far.
    pub connections: Arc<AtomicUsize>,
    /// Requests answered so far.
    pub requests: Arc<AtomicUsize>,
    /// Request body bytes received so far.
    pub received: Arc<AtomicUsize>,
    rt: Option<tokio::runtime::Runtime>,
}

impl Server {
    pub fn start(
        workers: usize,
        handler: impl Fn(&str, &[u8]) -> Reply + Send + Sync + 'static,
    ) -> Self {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(workers)
            .thread_name("bench-server")
            .on_thread_start(super::exclude_thread)
            .enable_all()
            .build()
            .expect("server runtime");
        let std_listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        std_listener.set_nonblocking(true).expect("nonblocking");
        let addr = std_listener.local_addr().expect("addr");
        let connections = Arc::new(AtomicUsize::new(0));
        let requests = Arc::new(AtomicUsize::new(0));
        let received = Arc::new(AtomicUsize::new(0));
        let handler: Arc<Handler> = Arc::new(handler);
        {
            let connections = connections.clone();
            let requests = requests.clone();
            let received = received.clone();
            rt.spawn(async move {
                let listener = tokio::net::TcpListener::from_std(std_listener).expect("listener");
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        continue;
                    };
                    let _ = stream.set_nodelay(true);
                    connections.fetch_add(1, Relaxed);
                    let handler = handler.clone();
                    let requests = requests.clone();
                    let received = received.clone();
                    tokio::spawn(async move {
                        let service = service_fn(move |req: Request<Incoming>| {
                            let handler = handler.clone();
                            let requests = requests.clone();
                            let received = received.clone();
                            async move {
                                let path = req.uri().path().to_owned();
                                let body = match req.into_body().collect().await {
                                    Ok(b) => b.to_bytes(),
                                    Err(_) => Bytes::new(),
                                };
                                received.fetch_add(body.len(), Relaxed);
                                let method = match path.strip_prefix(HOOK_V3) {
                                    Some(m) => format!("v3:{m}"),
                                    None => path
                                        .strip_prefix(HOOK)
                                        .and_then(|m| m.strip_suffix(".json"))
                                        .unwrap_or(&path)
                                        .to_owned(),
                                };
                                let reply = handler(&method, &body);
                                requests.fetch_add(1, Relaxed);
                                let resp = Response::builder()
                                    .status(reply.status)
                                    .header("content-type", "application/json; charset=utf-8")
                                    .body(Full::new(reply.body))
                                    .expect("response");
                                Ok::<_, Infallible>(resp)
                            }
                        });
                        let _ = http1::Builder::new()
                            .keep_alive(true)
                            .serve_connection(TokioIo::new(stream), service)
                            .await;
                    });
                }
            });
        }
        Self {
            addr,
            connections,
            requests,
            received,
            rt: Some(rt),
        }
    }

    /// Webhook base URL of this server.
    pub fn webhook(&self) -> String {
        format!("http://{}{}", self.addr, HOOK)
    }

    /// A client with retries limited to `attempts` and no backoff delay.
    pub fn client_with_attempts(&self, attempts: u32) -> bitrix24::Client {
        bitrix24::Client::builder(self.webhook())
            .allow_http_loopback()
            .retry(bitrix24::Retry {
                max_attempts: attempts,
                base_delay: Duration::ZERO,
                max_delay: Duration::ZERO,
            })
            .build()
            .expect("client")
    }

    /// A client that never retries.
    pub fn client(&self) -> bitrix24::Client {
        self.client_with_attempts(1)
    }

    /// A REST v3 webhook client that never retries.
    pub fn client_v3(&self) -> bitrix24::Client {
        bitrix24::Client::builder(format!("http://{}{}", self.addr, HOOK_V3))
            .allow_http_loopback()
            .retry(bitrix24::Retry {
                max_attempts: 1,
                base_delay: Duration::ZERO,
                max_delay: Duration::ZERO,
            })
            .build()
            .expect("client")
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

/// Multi-thread client runtime matching the machine (14 workers on the M4 Pro).
pub fn client_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("client runtime")
}

/// Wrap a JSON `result` member (already serialized) in a REST v1 envelope.
pub fn envelope(result: &str) -> Bytes {
    let mut s = String::with_capacity(result.len() + 96);
    s.push_str("{\"result\":");
    s.push_str(result);
    s.push_str(",\"time\":{\"start\":1734512345.1,\"finish\":1734512345.2,\"duration\":0.1,\"processing\":0.05,\"operating\":0.01}}");
    Bytes::from(s)
}

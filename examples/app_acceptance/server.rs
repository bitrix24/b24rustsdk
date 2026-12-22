//! Forward only /app and /events from the TLS terminator. /begin stays local.
use super::*;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    body::{Bytes, Incoming},
    header,
    server::conn::http1,
    service::service_fn,
    Method, Request, Response,
};
use hyper_util::rt::TokioIo;
use std::{convert::Infallible, io::BufRead};
use tokio::sync::Mutex;

type Reply = Response<Full<Bytes>>;

fn reply(status: u16, message: &'static str) -> Reply {
    Response::builder()
        .status(status)
        .header(header::CACHE_CONTROL, "no-store")
        .header(header::REFERRER_POLICY, "no-referrer")
        .header(header::CONTENT_TYPE, "text/plain; charset=utf-8")
        .body(Full::new(Bytes::from_static(message.as_bytes())))
        .expect("static response")
}
async fn handle(app: Arc<Mutex<App>>, req: Request<Incoming>) -> Result<Reply> {
    let (parts, body) = req.into_parts();
    let path = parts.uri.path();
    let query = parts.uri.query().unwrap_or_default();
    let host = parts
        .headers
        .get(header::HOST)
        .and_then(|s| s.to_str().ok())
        .unwrap_or_default();
    let mime = parts
        .headers
        .get(header::CONTENT_TYPE)
        .and_then(|s| s.to_str().ok())
        .unwrap_or_default();
    if parts.method == Method::GET && path == "/begin" && host == BIND {
        let url = app.lock().await.begin()?;
        let mut out = reply(302, "");
        out.headers_mut().insert(
            header::LOCATION,
            url.as_str().parse().map_err(|_| "invalid redirect")?,
        );
        return Ok(out);
    }
    if format!("https://{host}") != app.lock().await.cfg.origin {
        return Err("wrong host");
    }
    match (&parts.method, path) {
        (&Method::GET, "/app") => app.lock().await.exchange(query).await?,
        (&Method::POST, "/app" | "/events") => {
            let data = tokio::time::timeout(
                Duration::from_secs(10),
                Limited::new(body, bitrix24::app::MAX_BODY_BYTES).collect(),
            )
            .await
            .map_err(|_| "body timeout")?
            .map_err(|_| "invalid body")?
            .to_bytes();
            let mut app = app.lock().await;
            if path == "/events" {
                app.event(mime, &data).await?;
            } else {
                app.page(query, mime, &data).await?;
            }
        }
        _ => return Ok(reply(404, "Not found")),
    }
    Ok(reply(200, "Accepted"))
}

pub async fn serve(app: App, listener: tokio::net::TcpListener) -> Result<()> {
    let app = Arc::new(Mutex::new(app));
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    std::thread::spawn(move || {
        for line in std::io::stdin()
            .lock()
            .lines()
            .map_while(std::result::Result::ok)
        {
            if tx.blocking_send(line).is_err() {
                break;
            }
        }
    });
    println!("Listening at {BIND}. Install first, then open http://{BIND}/begin locally.");
    println!(
        "Commands: status, probe, probe-v3, refresh, app-methods, bind, test, unbind-test, check-uninstall, unbind, quit"
    );
    loop {
        tokio::select! {
            line = rx.recv() => {
                let Some(line) = line else { break };
                let mut app = app.lock().await;
                if line.trim() == "quit" { break; }
                if let Err(e) = app.command(line.trim()).await {
                    eprintln!("FAIL {e}");
                }
            }
            accepted = listener.accept() => {
                let (tcp, _) = accepted.map_err(|_| "accept failed")?;
                tokio::spawn(connection(app.clone(), tcp));
            }
        }
    }
    Ok(())
}

fn timestamp_ms() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
}

pub(super) async fn connection(app: Arc<Mutex<App>>, tcp: tokio::net::TcpStream) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static RECEIPTS: AtomicU64 = AtomicU64::new(1);
    let service = service_fn(move |req: Request<Incoming>| {
        let app = app.clone();
        async move {
            // Record arrival before parsing, including rejected deliveries. Never log input.
            let receipt =
                (req.method() == Method::POST && req.uri().path() == "/events").then(|| {
                    let id = RECEIPTS.fetch_add(1, Ordering::Relaxed);
                    eprintln!("{} POST /events #{id} received", timestamp_ms());
                    id
                });
            let response = handle(app, req).await.unwrap_or_else(|reason| {
                if let Some(id) = receipt {
                    eprintln!("FAIL /events #{id} {reason}");
                } else {
                    eprintln!("FAIL {reason}");
                }
                reply(403, "Rejected")
            });
            if let Some(id) = receipt {
                eprintln!(
                    "{} POST /events #{id} HTTP {}",
                    timestamp_ms(),
                    response.status().as_u16()
                );
            }
            Ok::<_, Infallible>(response)
        }
    });
    let _ = http1::Builder::new()
        .keep_alive(false)
        .timer(hyper_util::rt::TokioTimer::new())
        .header_read_timeout(Duration::from_secs(10))
        .serve_connection(TokioIo::new(tcp), service)
        .await;
}

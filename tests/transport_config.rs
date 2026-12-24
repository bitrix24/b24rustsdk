//! Transport settings and errors expressed without types of the HTTP library.
use bitrix24::{Client, ClientBuilder, Error, Retry, TransportError};
use serde_json::json;
use std::error::Error as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};

const CA: &str = "-----BEGIN CERTIFICATE-----
MIIBajCCARCgAwIBAgIUPvsYKnMeQXXGAuoR0H75fE8k7aUwCgYIKoZIzj0EAwIw
GjEYMBYGA1UEAwwPRXhhbXBsZSB0ZXN0IENBMCAXDTI2MTIyMzEwNDUwMFoYDzIx
MjYxMTI5MTA0NTAwWjAaMRgwFgYDVQQDDA9FeGFtcGxlIHRlc3QgQ0EwWTATBgcq
hkjOPQIBBggqhkjOPQMBBwNCAARbH0Rb7c00dKG7tpHHL+aoWRkrkCaTwet9/Dnx
xBrHt69ZkFYBCG886/eGoeE4WMNkBDAmzbSQgIy1HvKdBABZozIwMDAdBgNVHQ4E
FgQUxGzJJbAcQ1nrqBxl8IE59x0tH4wwDwYDVR0TAQH/BAUwAwEB/zAKBggqhkjO
PQQDAgNIADBFAiB2LDIRjRioegK3cibAogi8crJjW222Nqiv5JiMw8pUlgIhALKM
b4Z25kTIPAbt3mpOBMx2hFZQuIQC9JJvhOxjXbNS
-----END CERTIFICATE-----";
const HOOK: &str = "http://127.0.0.1:9/rest/1/private-marker/";

fn once() -> Retry {
    Retry {
        max_attempts: 1,
        ..Default::default()
    }
}

async fn portal(delay: u64) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/rest/1/private-marker/profile.json"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"result":{"ID":"1"}}))
                .set_delay(Duration::from_millis(delay)),
        )
        .mount(&server)
        .await;
    server
}

#[tokio::test]
async fn an_explicit_proxy_receives_the_call() {
    let proxy = portal(0).await;
    // Nothing listens on the portal address, so only the proxy can answer.
    let client = Client::builder(HOOK)
        .allow_http_loopback()
        .no_proxy()
        .proxy(proxy.uri())
        .retry(once())
        .build()
        .unwrap();
    client.call("profile", &()).await.unwrap();
    assert_eq!(proxy.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn the_last_proxy_setting_wins() {
    let server = portal(0).await;
    let client = Client::builder(format!("{}/rest/1/private-marker/", server.uri()))
        .allow_http_loopback()
        .proxy("http://127.0.0.1:9")
        .no_proxy()
        .retry(once())
        .build()
        .unwrap();
    client.call("profile", &()).await.unwrap();
}

/// The environment is read once per process, so the calls run in a child.
#[test]
fn no_proxy_ignores_the_environment() {
    const CHILD: &str = "B24_TEST_PROXY_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "no_proxy_ignores_the_environment"])
            .env(CHILD, "1")
            // Nothing listens there, so a call through this proxy fails.
            .env("HTTP_PROXY", "http://127.0.0.1:9")
            .env("http_proxy", "http://127.0.0.1:9")
            .env_remove("no_proxy")
            .env_remove("NO_PROXY")
            .env_remove("REQUEST_METHOD")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        return;
    }
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let server = portal(0).await;
        let builder = || {
            Client::builder(format!("{}/rest/1/private-marker/", server.uri()))
                .allow_http_loopback()
                .retry(once())
        };
        let through_environment = builder().build().unwrap();
        assert!(through_environment.call("profile", &()).await.is_err());
        let direct = builder().no_proxy().build().unwrap();
        direct.call("profile", &()).await.unwrap();
    });
}

#[test]
fn an_invalid_proxy_fails_the_build_without_leaking_credentials() {
    for proxy in [
        "",
        "http://user:private-marker@",
        "http://user:private-marker@host:port",
    ] {
        let error = Client::builder("https://example.invalid/rest/1/token/")
            .proxy(proxy)
            .build()
            .unwrap_err();
        assert!(matches!(error, Error::Params(_)), "{proxy}: {error:?}");
        assert!(!format!("{error} {error:?}").contains("private-marker"));
    }
}

#[tokio::test]
async fn proxy_credentials_are_decoded_and_sent_to_the_proxy() {
    let proxy = portal(0).await;
    let url = proxy.uri().replace("http://", "http://us%40er:p%3Ass@");
    let client = Client::builder(HOOK)
        .allow_http_loopback()
        .proxy(url)
        .retry(once())
        .build()
        .unwrap();
    client.call("profile", &()).await.unwrap();
    let requests = proxy.received_requests().await.unwrap();
    // us@er:p:ss
    assert_eq!(
        requests[0].headers["proxy-authorization"],
        "Basic dXNAZXI6cDpzcw=="
    );
}

/// The HTTP library drops a proxy it cannot use and connects directly, which
/// would send the webhook past the proxy without any error.
#[test]
fn an_unusable_proxy_fails_the_build_instead_of_being_ignored() {
    let build = |proxy: &str| {
        Client::builder("https://example.invalid/rest/1/token/")
            .proxy(proxy)
            .build()
    };
    for proxy in [
        "socks5://u:private-marker@host:1",
        "SOCKS5H://host",
        "ftp://host",
        "ftp:host",
        "ftp:/host",
        "wss:host:3128",
        "http:/host",
        "http://${PROXY_HOST}:3128",
        "http://{proxy}:3128",
        "${PROXY_HOST}:3128",
        "\"host\"",
        "http://host:3128/private-marker",
        "http://host:3128?private-marker",
        "http://host:3128#private-marker",
    ] {
        let Err(error) = build(proxy) else {
            panic!("{proxy} was accepted");
        };
        assert!(matches!(error, Error::Params(_)), "{proxy}: {error:?}");
        assert!(!format!("{error} {error:?}").contains("private-marker"));
    }
}

/// `url::Url` accepts any length, but the HTTP library ignores a proxy URL that
/// does not fit into `http::Uri`. The limit applies after normalization.
#[test]
fn an_oversized_proxy_fails_the_build_instead_of_being_ignored() {
    let build = |proxy: &str| {
        Client::builder("https://example.invalid/rest/1/token/")
            .proxy(proxy)
            .build()
    };
    build(&format!("http://user:{}@host:3128", "p".repeat(60_000))).unwrap();
    for (name, proxy) in [
        (
            "long password",
            format!("http://user:private-marker{}@host:3128", "p".repeat(65_535)),
        ),
        (
            "fits only without the scheme",
            format!("private-marker:{}@host", "p".repeat(65_534 - 20)),
        ),
        (
            "fits only before percent-encoding",
            format!("http://private-marker:{}@host", "{".repeat(30_000)),
        ),
    ] {
        let Err(error) = build(&proxy) else {
            panic!("{name}: accepted");
        };
        assert!(matches!(error, Error::Params(_)), "{name}");
        assert!(!format!("{error} {error:?}").contains("private-marker"));
    }
}

#[tokio::test]
async fn every_accepted_proxy_form_is_used() {
    let proxy = portal(0).await;
    let port = proxy.address().port();
    for url in [
        format!("http://127.0.0.1:{port}"),
        format!("HTTP://127.0.0.1:{port}/"),
        format!("127.0.0.1:{port}"),
        format!("localhost:{port}"),
        format!(" http://localhost:{port}\n"),
        format!("http://user@127.0.0.1:{port}"),
        format!("http://us{{er:pa\"ss@127.0.0.1:{port}"),
    ] {
        let before = proxy.received_requests().await.unwrap().len();
        let client = Client::builder(HOOK)
            .allow_http_loopback()
            .proxy(&url)
            .retry(once())
            .build()
            .unwrap();
        client.call("profile", &()).await.unwrap();
        let after = proxy.received_requests().await.unwrap().len();
        assert_eq!(after, before + 1, "{url}");
    }
    // Nothing listens there, so a call that ignored these would succeed.
    let direct = portal(0).await;
    for url in [
        "https://127.0.0.1:9",
        "http://[::1]:9",
        "http://proxy_1.invalid:9",
    ] {
        let client = Client::builder(format!("{}/rest/1/private-marker/", direct.uri()))
            .allow_http_loopback()
            .proxy(url)
            .retry(once())
            .build()
            .unwrap();
        assert!(client.call("profile", &()).await.is_err(), "{url}");
    }
}

#[test]
fn a_root_certificate_must_be_pem() {
    let build = |pem: &[u8]| {
        Client::builder("https://example.invalid/rest/1/token/")
            .add_root_certificate_pem(pem)
            .build()
    };
    build(CA.as_bytes()).unwrap();
    build(format!("{CA}\n{CA}").as_bytes()).unwrap();
    let broken = CA.replace("MIIB", "!!!!");
    for invalid in ["", "private-marker", broken.as_str()] {
        let error = build(invalid.as_bytes()).unwrap_err();
        assert!(matches!(error, Error::Params(_)), "{error:?}");
        assert!(!format!("{error} {error:?}").contains("private-marker"));
    }
}

/// Adding such a value to the current time overflows inside the HTTP library,
/// in a background task that a caller cannot catch.
#[test]
fn a_huge_idle_timeout_means_no_limit() {
    static PANICS: AtomicUsize = AtomicUsize::new(0);
    const THREAD: &str = "huge-idle-timeout";
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().name() == Some(THREAD) {
            PANICS.fetch_add(1, Ordering::SeqCst);
        }
        previous(info);
    }));
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .thread_name(THREAD)
        .enable_all()
        .build()
        .unwrap();
    let task = runtime.spawn(connections(|b| b.pool_idle_timeout(Duration::MAX)));
    assert_eq!(runtime.block_on(task).unwrap(), 1);
    drop(runtime);
    assert_eq!(PANICS.load(Ordering::SeqCst), 0);
}

/// Connections opened by two calls made 100 ms apart.
async fn connections(configure: impl FnOnce(ClientBuilder) -> ClientBuilder + Send) -> usize {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}/rest/1/token/", listener.local_addr().unwrap());
    let opened = Arc::new(AtomicUsize::new(0));
    let counter = opened.clone();
    let server = tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            counter.fetch_add(1, Ordering::SeqCst);
            tokio::spawn(async move {
                let mut request = Vec::new();
                while stream.read_buf(&mut request).await.is_ok_and(|n| n > 0) {
                    // The body of a call without parameters.
                    if request.ends_with(b"{}") {
                        request.clear();
                        let reply =
                            b"HTTP/1.1 200 OK\r\ncontent-length: 15\r\n\r\n{\"result\":true}";
                        stream.write_all(reply).await.unwrap();
                    }
                }
            });
        }
    });
    let client = configure(Client::builder(base).allow_http_loopback().no_proxy())
        .timeout(Duration::from_secs(5))
        .retry(once())
        .build()
        .unwrap();
    client.call("profile", &()).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    client.call("profile", &()).await.unwrap();
    server.abort();
    opened.load(Ordering::SeqCst)
}

#[tokio::test]
async fn pool_settings_control_connection_reuse() {
    assert_eq!(connections(|b| b).await, 1);
    assert_eq!(connections(|b| b.pool_max_idle_per_host(0)).await, 2);
    let short = Duration::from_millis(10);
    assert_eq!(connections(|b| b.pool_idle_timeout(short)).await, 2);
    assert_eq!(connections(|b| b.pool_idle_timeout(None)).await, 1);
}

async fn failure(base: String, timeout: u64) -> TransportError {
    let error = Client::builder(base)
        .allow_http_loopback()
        .no_proxy()
        .timeout(Duration::from_millis(timeout))
        .retry(once())
        .build()
        .unwrap()
        .call("profile", &())
        .await
        .unwrap_err();
    let mut text = format!("{error} {error:?}");
    let mut cause = error.source();
    while let Some(next) = cause {
        text += &format!(" {next} {next:?}");
        cause = next.source();
    }
    assert!(!text.contains("private-marker"), "{text}");
    match error {
        Error::Transport { method, source, .. } => {
            assert_eq!(method, "profile");
            source
        }
        other => panic!("unexpected {other:?}"),
    }
}

#[tokio::test]
async fn a_refused_connection_and_a_timeout_are_told_apart() {
    let refused = failure(HOOK.into(), 5_000).await;
    assert!(refused.is_connect() && !refused.is_timeout());
    assert!(refused.source().is_some(), "keep the cause for diagnostics");

    let server = portal(2_000).await;
    let slow = failure(format!("{}/rest/1/private-marker/", server.uri()), 100).await;
    assert!(slow.is_timeout() && !slow.is_connect());
}

#[cfg(feature = "blocking")]
#[test]
fn the_blocking_builder_has_the_same_settings() {
    let builder = || {
        bitrix24::blocking::Client::builder("https://example.invalid/rest/1/token/")
            .pool_max_idle_per_host(1)
            .pool_idle_timeout(Duration::from_secs(1))
    };
    builder().add_root_certificate_pem(CA).build().unwrap();
    let error = builder().add_root_certificate_pem("").build().unwrap_err();
    assert!(matches!(error, Error::Params(_)));
    let error = builder().proxy("").build().unwrap_err();
    assert!(matches!(error, Error::Params(_)));
    builder().proxy("").no_proxy().build().unwrap();
}

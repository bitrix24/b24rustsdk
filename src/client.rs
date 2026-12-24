#[cfg(feature = "oauth")]
mod oauth_v3;

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::Serialize;

use serde_json::{Map, Value};

use crate::{endpoint::Endpoint, request::object_bytes, CallResult, Error, Result};

/// Retry policy. Only calls that provably did not run, or that the caller
/// declared idempotent, are ever replayed — see [`CallOptions::idempotent`].
#[derive(Debug, Clone)]
pub struct Retry {
    /// Maximum HTTP attempts per call, including the first. Zero still permits one attempt.
    pub max_attempts: u32,
    /// Initial backoff for retryable failures. Each subsequent delay doubles up to the cap.
    pub base_delay: Duration,
    /// Upper bound on backoff. A larger server Retry-After stops retries.
    pub max_delay: Duration,
}

impl Default for Retry {
    fn default() -> Self {
        Retry {
            max_attempts: 4,
            base_delay: Duration::from_secs(1),
            max_delay: Duration::from_secs(8),
        }
    }
}

/// Per-call options.
#[derive(Debug, Clone, Copy, Default)]
pub struct CallOptions {
    /// The call is safe to replay after a per-attempt timeout, dropped
    /// connection or code-less 5xx. A replayed `crm.deal.add` creates a
    /// second deal. This flag never extends [Client::with_call_timeout].
    pub idempotent: bool,
}

impl CallOptions {
    /// Allow retries of a request that is safe to repeat after an uncertain outcome.
    pub fn idempotent() -> Self {
        CallOptions { idempotent: true }
    }
}

/// Bitrix24 REST client. Cheap to clone: build one per portal and share it.
#[derive(Clone)]
pub struct Client {
    pub(crate) inner: Arc<Inner>,
    pub(crate) call_timeout: Option<Duration>,
}

pub(crate) struct Inner {
    pub(crate) endpoint: Endpoint,
    pub(crate) http: reqwest::Client,
    pub(crate) retry: Retry,
    #[cfg(feature = "oauth")]
    pub(crate) session: Option<crate::oauth::Session>,
}

impl fmt::Debug for Client {
    /// Never prints the base URL: a webhook URL's path is its secret.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let host = self.inner.endpoint.host();
        f.debug_struct("Client")
            .field("host", &host)
            .field("v3", &self.is_v3())
            .finish_non_exhaustive()
    }
}

enum Proxy {
    System,
    Direct,
    Url(String),
}

/// The HTTP library silently connects directly when it cannot use a proxy URL,
/// so accept only what it is known to understand.
fn proxy_url(input: &str) -> Option<url::Url> {
    let input = input.trim();
    let url = if input.contains("://") {
        url::Url::parse(input)
    } else {
        url::Url::parse(&format!("http://{input}"))
    }
    .ok()?;
    let host = match url.host()? {
        url::Host::Domain(name) => name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_')),
        url::Host::Ipv4(_) | url::Host::Ipv6(_) => true,
    };
    let valid = matches!(url.scheme(), "http" | "https")
        && host
        && url.path() == "/"
        && url.query().is_none()
        && url.fragment().is_none();
    // The HTTP library parses the normalized URL again and has a length limit.
    url.as_str().parse::<http::Uri>().ok()?;
    valid.then_some(url)
}

/// Builder for [`Client`].
pub struct ClientBuilder {
    base: String,
    proxy: Proxy,
    roots: Vec<Vec<u8>>,
    pool_max_idle: Option<usize>,
    pool_idle_timeout: Option<Duration>,
    retry: Retry,
    timeout: Option<Duration>,
    connect_timeout: Duration,
    loopback: bool,
    #[cfg(feature = "oauth")]
    session: Option<crate::oauth::Session>,
    #[cfg(feature = "oauth")]
    oauth_v3: bool,
}

impl ClientBuilder {
    /// Send all REST calls through this proxy instead of the one configured
    /// in the environment. Accepts `http` and `https` proxies, not SOCKS. The
    /// URL may carry credentials but no path. [Self::build] reports a URL it
    /// cannot use without repeating it. Overrides an earlier [Self::no_proxy].
    ///
    /// OAuth token exchange and `app.info` checks use their own connections
    /// and keep following the environment.
    pub fn proxy(mut self, url: impl Into<String>) -> Self {
        self.proxy = Proxy::Url(url.into());
        self
    }

    /// Connect directly, ignoring proxy settings from the environment and an
    /// earlier [Self::proxy].
    pub fn no_proxy(mut self) -> Self {
        self.proxy = Proxy::Direct;
        self
    }

    /// Trust the PEM certificates in addition to the built-in roots, for
    /// example for an on-premises portal with a private authority. Accepts a
    /// bundle and can be called repeatedly. [Self::build] reports invalid PEM.
    pub fn add_root_certificate_pem(mut self, pem: impl AsRef<[u8]>) -> Self {
        self.roots.push(pem.as_ref().to_vec());
        self
    }

    /// Limit idle connections kept for reuse. Zero disables reuse.
    ///
    /// This does not cap connections: every call running at the same time
    /// opens its own HTTP/1.1 connection to the portal and by default keeps it
    /// idle for 90 seconds afterwards. When fanning out many calls to one
    /// portal, bound the concurrency yourself (for example with a
    /// `tokio::sync::Semaphore`).
    pub fn pool_max_idle_per_host(mut self, max: usize) -> Self {
        self.pool_max_idle = Some(max);
        self
    }

    /// How long an idle connection is kept for reuse, default 90 seconds.
    /// `None` keeps it until the portal closes it.
    pub fn pool_idle_timeout(mut self, timeout: impl Into<Option<Duration>>) -> Self {
        // The HTTP library adds the value to the current time and panics on overflow.
        const CENTURY: Duration = Duration::from_secs(100 * 365 * 24 * 60 * 60);
        self.pool_idle_timeout = timeout.into().filter(|t| *t < CENTURY);
        self
    }

    /// Set the attempt limit and backoff used by calls on this client.
    pub fn retry(mut self, retry: Retry) -> Self {
        self.retry = retry;
        self
    }

    /// Allow plain HTTP on loopback only for local integration tests.
    pub fn allow_http_loopback(mut self) -> Self {
        self.loopback = true;
        self
    }

    /// Connection establishment timeout, default 10 seconds.
    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Total timeout per HTTP attempt, default 90 seconds.
    pub fn timeout(mut self, t: Duration) -> Self {
        self.timeout = Some(t);
        self
    }

    /// Validate the endpoint and build the shared HTTP client with redirects disabled.
    pub fn build(self) -> Result<Client> {
        #[cfg(feature = "oauth")]
        let oauth = self.session.is_some();
        #[cfg(not(feature = "oauth"))]
        let oauth = false;
        let endpoint = Endpoint::parse(&self.base, self.loopback, oauth)?;
        #[cfg(feature = "oauth")]
        let endpoint = if self.oauth_v3 {
            let mut endpoint = endpoint;
            endpoint.use_oauth_v3()?;
            endpoint
        } else {
            endpoint
        };
        let mut http = reqwest::Client::builder();
        // Neither message may repeat the input: a proxy URL can hold a password.
        match self.proxy {
            Proxy::System => {}
            Proxy::Direct => http = http.no_proxy(),
            Proxy::Url(url) => {
                let invalid = || Error::Params("invalid proxy URL".into());
                let url = proxy_url(&url).ok_or_else(invalid)?;
                let proxy = reqwest::Proxy::all(url).map_err(|_| invalid())?;
                http = http.proxy(proxy);
            }
        }
        for pem in &self.roots {
            let invalid = || Error::Params("invalid root certificate PEM".into());
            let bundle = reqwest::Certificate::from_pem_bundle(pem).map_err(|_| invalid())?;
            if bundle.is_empty() {
                return Err(invalid());
            }
            for certificate in bundle {
                http = http.add_root_certificate(certificate);
            }
        }
        if let Some(max) = self.pool_max_idle {
            http = http.pool_max_idle_per_host(max);
        }
        let custom_roots = !self.roots.is_empty();
        let http = http
            .user_agent(concat!("b24-rs/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(self.connect_timeout)
            .timeout(self.timeout.unwrap_or(Duration::from_secs(90)))
            .pool_idle_timeout(self.pool_idle_timeout)
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| {
                // Certificate contents are only checked here.
                if custom_roots {
                    Error::Params("cannot build HTTP client with these root certificates".into())
                } else {
                    Error::Url("cannot build HTTP client".into())
                }
            })?;
        Ok(Client {
            call_timeout: None,
            inner: Arc::new(Inner {
                endpoint,
                http,
                retry: self.retry,
                #[cfg(feature = "oauth")]
                session: self.session,
            }),
        })
    }
}

impl Client {
    /// Client for a webhook URL (`https://portal/rest/{user}/{token}/`) or a
    /// REST 3.0 one (`https://portal/rest/api/{user}/{token}/`).
    pub fn new(base_url: &str) -> Result<Client> {
        Self::builder(base_url).build()
    }

    /// REST v1 client backed by a shared OAuth grant.
    #[cfg(feature = "oauth")]
    pub fn from_session(session: crate::oauth::Session) -> Result<Self> {
        Self::session_builder(session).build()
    }

    /// Configure a client for REST v1 using the supplied shared OAuth session.
    #[cfg(feature = "oauth")]
    pub fn session_builder(session: crate::oauth::Session) -> ClientBuilder {
        let mut builder = Self::builder(session.endpoint());
        builder.loopback = session.local();
        builder.session = Some(session);
        builder
    }

    /// Configure a webhook client. The URL path selects REST v1 or REST v3.
    pub fn builder(base_url: impl Into<String>) -> ClientBuilder {
        ClientBuilder {
            base: base_url.into(),
            proxy: Proxy::System,
            roots: Vec::new(),
            pool_max_idle: None,
            pool_idle_timeout: Some(Duration::from_secs(90)),
            retry: Retry::default(),
            timeout: None,
            connect_timeout: Duration::from_secs(10),
            loopback: false,
            #[cfg(feature = "oauth")]
            session: None,
            #[cfg(feature = "oauth")]
            oauth_v3: false,
        }
    }

    /// Return a clone sharing the connection pool and OAuth session, with a
    /// fresh time limit for each REST call, page fetch or batch chunk.
    ///
    /// The limit covers all attempts, retry delays and waiting for OAuth
    /// refresh. It is independent of [ClientBuilder::timeout] per attempt.
    /// By default there is no overall limit. A zero duration expires before
    /// the first attempt. [Error::CallTimeout] never triggers a retry, and
    /// does not rule out a write having reached the server.
    #[must_use]
    pub fn with_call_timeout(&self, timeout: Duration) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
            call_timeout: Some(timeout),
        }
    }

    /// Whether the base URL addresses REST 3.0. The URL states the version; an
    /// option could disagree with it.
    pub fn is_v3(&self) -> bool {
        self.inner.endpoint.v3
    }

    /// Call any REST method by name and get the envelope.
    pub async fn call<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
    ) -> Result<CallResult> {
        self.call_opts(method, params, CallOptions::default()).await
    }

    /// Call and decode `result` straight into `T`.
    pub async fn call_json<T, P>(&self, method: &str, params: &P) -> Result<T>
    where
        T: DeserializeOwned,
        P: Serialize + ?Sized,
    {
        self.call(method, params).await?.decode()
    }

    /// Call a method by name with an explicit retry policy for ambiguous failures.
    /// Only opt into idempotence when repeating the operation is safe.
    pub async fn call_opts<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        opts: CallOptions,
    ) -> Result<CallResult> {
        let body = object_bytes(params)?;
        self.send_with_retry(method, body, opts.idempotent).await
    }
}

/// Normalise params to a JSON object. `()` and `null` mean "no params".
pub(crate) fn params_object<P: Serialize + ?Sized>(params: &P) -> Result<Map<String, Value>> {
    match serde_json::to_value(params)
        .map_err(|_| Error::Params("cannot serialize parameters".into()))?
    {
        Value::Null => Ok(Map::new()),
        Value::Object(m) => Ok(m),
        other => Err(Error::Params(format!(
            "params must serialize to a JSON object, got {}",
            kind(&other)
        ))),
    }
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a bool",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(all(test, feature = "oauth"))]
mod tests {
    use super::*;
    use crate::oauth::{self, OAuthError, Session, StoreError, StoreFuture, TokenSet, TokenStore};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;
    use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};

    // Hold the shared rotation in the store, then fail before any token exchange.
    #[derive(Default)]
    struct PausedStore {
        started: Notify,
        release: Notify,
        rotations: AtomicUsize,
    }

    impl TokenStore for PausedStore {
        fn load(&self) -> StoreFuture<'_, (u64, TokenSet)> {
            Box::pin(async {
                let pair = TokenSet {
                    client_endpoint: "https://example.invalid/rest/".into(),
                    access_token: "example".into(),
                    refresh_token: "example".into(),
                    member_id: "example".into(),
                    user_id: crate::Id(1),
                    expires: None,
                    expires_in: None,
                    scope: String::new(),
                };
                Ok((0, pair))
            })
        }

        fn before_refresh(&self, _: u64) -> StoreFuture<'_, ()> {
            Box::pin(async {
                self.rotations.fetch_add(1, Ordering::Relaxed);
                self.started.notify_one();
                self.release.notified().await;
                Err(StoreError::Unavailable)
            })
        }

        fn save<'a>(&'a self, _: u64, _: &'a TokenSet) -> StoreFuture<'a, ()> {
            unreachable!("rotation stops before exchange")
        }
    }

    #[tokio::test]
    async fn call_timeout_leaves_the_other_oauth_waiter_running() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(
                ResponseTemplate::new(401)
                    .set_body_json(serde_json::json!({"error":"expired_token"})),
            )
            .expect(2)
            .mount(&server)
            .await;
        let store = Arc::new(PausedStore::default());
        let auth = oauth::Client::new(oauth::Region::Global, "example", "example").unwrap();
        let session = Session::load(auth, store.clone()).await.unwrap();
        // Only the REST side uses HTTP, exclusively on this loopback server.
        let mut builder = Client::session_builder(session).allow_http_loopback();
        builder.base = format!("{}/rest/", server.uri());
        let client = builder.no_proxy().build().unwrap();
        let short = client.with_call_timeout(Duration::from_millis(500));
        assert!(Arc::ptr_eq(&short.inner, &client.inner));

        let first = async {
            assert!(matches!(
                short.call("profile", &()).await,
                Err(Error::CallTimeout { attempts: 1, .. })
            ));
            assert_eq!(server.received_requests().await.unwrap().len(), 2);
            store.release.notify_one();
        };
        let second = async {
            store.started.notified().await;
            assert!(matches!(
                client.call("profile", &()).await,
                Err(Error::OAuth(OAuthError::Storage))
            ));
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            tokio::join!(first, second);
        })
        .await
        .unwrap();
        assert_eq!(store.rotations.load(Ordering::Relaxed), 1);
    }
}

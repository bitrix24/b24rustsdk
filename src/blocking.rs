//! Synchronous wrapper over the async [`crate::Client`] for scripts and
//! applications without an async runtime.
//!
//! Each [`Client`] owns a Tokio runtime with one worker thread. Calls drive the
//! async client on the calling thread; the worker keeps background work, such
//! as an OAuth rotation, running between calls and after a call times out. [`Client::run`] executes any typed method, so
//! the blocking API covers the whole typed catalog without separate wrappers.
//!
//! Calls made inside a Tokio runtime, including `spawn_blocking` threads,
//! return [`Error::Blocking`] instead of blocking an async worker. Use the async
//! client there, or move the blocking client to a plain [`std::thread`].
//!
//! ```no_run
//! # fn example() -> bitrix24::Result<()> {
//! let client = bitrix24::blocking::Client::new(&std::env::var("B24_TEST_WEBHOOK_URL").unwrap())?;
//! let profile = client.call("profile", &())?;
//! # #[cfg(feature = "typed")]
//! let user = client.run(async |c| c.user().current().await)?;
//! # Ok(()) }
//! ```

use std::fmt;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{de::DeserializeOwned, Serialize};
use serde_json::value::RawValue;

use crate::{Batch, BatchResult, CallOptions, CallResult, Error, Result, Retry, ScanOptions};

const IN_RUNTIME: &str = "called inside a Tokio runtime; use the async client there";

/// Upper bound for finishing spawned work after the last owner is dropped.
/// Covers an OAuth exchange (30 second HTTP timeout) and its persistence.
const DRAIN: Duration = Duration::from_secs(60);

/// Owns the runtime. A worker thread drives tasks spawned by the async client,
/// such as an OAuth rotation, between and after calls, so a call that times out
/// or a client that is dropped never stalls a rotation in flight.
struct Runtime(Option<tokio::runtime::Runtime>);

impl Drop for Runtime {
    fn drop(&mut self) {
        let Some(rt) = self.0.take() else { return };
        let in_async = tokio::runtime::Handle::try_current().is_ok();
        if rt.metrics().num_alive_tasks() == 0 {
            // Dropping a runtime inside an async context panics in Tokio.
            if in_async {
                rt.shutdown_background();
            }
            return;
        }
        // Let spawned work finish on a detached thread, so dropping never
        // blocks the caller and never cancels a rotation that may already
        // have consumed the one-time refresh token.
        let slot = Arc::new(std::sync::Mutex::new(Some(rt)));
        let owned = Arc::clone(&slot);
        let spawned = std::thread::Builder::new()
            .name("b24-blocking-drain".into())
            .spawn(move || {
                let Some(rt) = owned.lock().ok().and_then(|mut rt| rt.take()) else {
                    return;
                };
                let deadline = Instant::now() + DRAIN;
                while rt.metrics().num_alive_tasks() > 0 && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(10));
                }
                drop(rt);
            });
        if spawned.is_err() {
            if let Some(rt) = slot.lock().ok().and_then(|mut rt| rt.take()) {
                rt.shutdown_background();
            }
        }
    }
}

#[derive(Clone)]
struct Driver(Arc<Runtime>);

impl Driver {
    fn new() -> Result<Self> {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("b24-blocking")
            .enable_all()
            .build()
            .map_err(|_| Error::Blocking("cannot start the Tokio runtime"))?;
        Ok(Self(Arc::new(Runtime(Some(rt)))))
    }

    fn check() -> Result<()> {
        if tokio::runtime::Handle::try_current().is_ok() {
            return Err(Error::Blocking(IN_RUNTIME));
        }
        Ok(())
    }

    fn block_on<F: Future>(&self, future: F) -> Result<F::Output> {
        Self::check()?;
        let rt = self.0 .0.as_ref().expect("runtime is present until drop");
        Ok(rt.block_on(future))
    }
}

/// Blocking Bitrix24 REST client. Cheap to clone: clones share the connection
/// pool, OAuth session and runtime. `Send + Sync`; each call runs on the
/// calling thread, so calls from several threads proceed concurrently.
#[derive(Clone)]
pub struct Client {
    inner: crate::Client,
    driver: Driver,
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("blocking::Client")
            .field(&self.inner)
            .finish()
    }
}

/// Builder for a blocking [`Client`]; mirrors [`crate::ClientBuilder`].
pub struct ClientBuilder(crate::ClientBuilder);

impl ClientBuilder {
    /// Proxy for REST calls; see [`crate::ClientBuilder::proxy`].
    pub fn proxy(self, url: impl Into<String>) -> Self {
        Self(self.0.proxy(url))
    }

    /// Connect directly; see [`crate::ClientBuilder::no_proxy`].
    pub fn no_proxy(self) -> Self {
        Self(self.0.no_proxy())
    }

    /// Trust more roots; see [`crate::ClientBuilder::add_root_certificate_pem`].
    pub fn add_root_certificate_pem(self, pem: impl AsRef<[u8]>) -> Self {
        Self(self.0.add_root_certificate_pem(pem))
    }

    /// Limit idle connections; see [`crate::ClientBuilder::pool_max_idle_per_host`].
    pub fn pool_max_idle_per_host(self, max: usize) -> Self {
        Self(self.0.pool_max_idle_per_host(max))
    }

    /// How long an idle connection is kept for reuse, default 90 seconds.
    pub fn pool_idle_timeout(self, timeout: impl Into<Option<Duration>>) -> Self {
        Self(self.0.pool_idle_timeout(timeout))
    }

    /// Set the attempt limit and backoff used by calls on this client.
    pub fn retry(self, retry: Retry) -> Self {
        Self(self.0.retry(retry))
    }

    /// Allow plain HTTP on loopback only for local integration tests.
    pub fn allow_http_loopback(self) -> Self {
        Self(self.0.allow_http_loopback())
    }

    /// Connection establishment timeout, default 10 seconds.
    pub fn connect_timeout(self, timeout: Duration) -> Self {
        Self(self.0.connect_timeout(timeout))
    }

    /// Total timeout per HTTP attempt, default 90 seconds.
    pub fn timeout(self, t: Duration) -> Self {
        Self(self.0.timeout(t))
    }

    /// Validate the endpoint, build the HTTP client and start the runtime.
    pub fn build(self) -> Result<Client> {
        Client::from_async(self.0.build()?)
    }
}

impl Client {
    /// Client for a webhook URL. The URL path selects REST v1 or REST v3.
    pub fn new(base_url: &str) -> Result<Self> {
        Self::builder(base_url).build()
    }

    /// Configure a webhook client. The URL path selects REST v1 or REST v3.
    pub fn builder(base_url: impl Into<String>) -> ClientBuilder {
        ClientBuilder(crate::Client::builder(base_url))
    }

    /// REST v1 client backed by a shared OAuth grant.
    #[cfg(feature = "oauth")]
    pub fn from_session(session: crate::oauth::Session) -> Result<Self> {
        Self::from_async(crate::Client::from_session(session)?)
    }

    /// REST v3 client sharing the grant and token rotation with [`Self::from_session`].
    #[cfg(feature = "oauth")]
    pub fn from_session_v3(session: crate::oauth::Session) -> Result<Self> {
        Self::from_async(crate::Client::from_session_v3(session)?)
    }

    /// Configure a REST v1 client for a shared OAuth grant, for example with
    /// a call timeout or a proxy. See [`crate::Client::session_builder`].
    #[cfg(feature = "oauth")]
    pub fn session_builder(session: crate::oauth::Session) -> ClientBuilder {
        ClientBuilder(crate::Client::session_builder(session))
    }

    /// Configure a REST v3 client for a shared OAuth grant.
    /// See [`crate::Client::session_v3_builder`].
    #[cfg(feature = "oauth")]
    pub fn session_v3_builder(session: crate::oauth::Session) -> ClientBuilder {
        ClientBuilder(crate::Client::session_v3_builder(session))
    }

    /// Wrap a configured async client and start a dedicated runtime for it.
    pub fn from_async(client: crate::Client) -> Result<Self> {
        Ok(Self {
            inner: client,
            driver: Driver::new()?,
        })
    }

    /// The wrapped async client, for passing to [`Self::run`] or elsewhere.
    pub fn as_async(&self) -> &crate::Client {
        &self.inner
    }

    /// See [`crate::Client::with_call_timeout`]. Shares the runtime.
    #[must_use]
    pub fn with_call_timeout(&self, timeout: Duration) -> Self {
        Self {
            inner: self.inner.with_call_timeout(timeout),
            driver: self.driver.clone(),
        }
    }

    /// Whether the base URL addresses REST 3.0.
    pub fn is_v3(&self) -> bool {
        self.inner.is_v3()
    }

    /// Run any async operation of the wrapped client to completion, for
    /// example a typed method: `client.run(async |c| c.user().current().await)`.
    /// Fails with [`Error::Blocking`] inside a Tokio runtime without calling `f`.
    pub fn run<T>(&self, f: impl AsyncFnOnce(&crate::Client) -> Result<T>) -> Result<T> {
        Driver::check()?;
        self.driver.block_on(f(&self.inner))?
    }

    /// Drive an arbitrary future on this client's runtime.
    /// Fails with [`Error::Blocking`] inside another Tokio runtime.
    pub fn block_on<F: Future>(&self, future: F) -> Result<F::Output> {
        self.driver.block_on(future)
    }

    /// See [`crate::Client::call`].
    pub fn call<P: Serialize + ?Sized>(&self, method: &str, params: &P) -> Result<CallResult> {
        self.block_on(self.inner.call(method, params))?
    }

    /// See [`crate::Client::call_json`].
    pub fn call_json<T, P>(&self, method: &str, params: &P) -> Result<T>
    where
        T: DeserializeOwned,
        P: Serialize + ?Sized,
    {
        self.block_on(self.inner.call_json(method, params))?
    }

    /// See [`crate::Client::call_opts`].
    pub fn call_opts<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        opts: CallOptions,
    ) -> Result<CallResult> {
        self.block_on(self.inner.call_opts(method, params, opts))?
    }

    /// See [`crate::Client::call_batch`].
    pub fn call_batch(&self, b: &Batch) -> Result<BatchResult> {
        self.block_on(self.inner.call_batch(b))?
    }

    /// See [`crate::Client::call_batch_chunked`].
    pub fn call_batch_chunked(&self, b: &Batch) -> Result<BatchResult> {
        self.block_on(self.inner.call_batch_chunked(b))?
    }

    /// See [`crate::Client::pages`].
    pub fn pages<P: Serialize + ?Sized>(&self, method: &str, params: &P) -> Result<Pager> {
        self.pager(self.inner.pages(method, params)?)
    }

    /// See [`crate::Client::pages_with_cursor`].
    pub fn pages_with_cursor<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        name: &str,
    ) -> Result<Pager> {
        self.pager(self.inner.pages_with_cursor(method, params, name)?)
    }

    /// See [`crate::Client::scan`].
    pub fn scan<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        options: ScanOptions,
    ) -> Result<Pager> {
        self.pager(self.inner.scan(method, params, options)?)
    }

    fn pager(&self, inner: crate::Pager) -> Result<Pager> {
        Ok(Pager {
            inner,
            driver: self.driver.clone(),
        })
    }
}

const _: () = {
    const fn send_sync<T: Send + Sync>() {}
    const fn send<T: Send>() {}
    send_sync::<Client>();
    send::<Pager>();
};

/// Blocking counterpart of [`crate::Pager`] with the same cursor semantics.
pub struct Pager {
    inner: crate::Pager,
    driver: Driver,
}

impl fmt::Debug for Pager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("blocking::Pager").field(&self.inner).finish()
    }
}

impl Pager {
    /// See [`crate::Pager::with_page_timeout`].
    #[must_use]
    pub fn with_page_timeout(self, timeout: Duration) -> Self {
        Self {
            inner: self.inner.with_page_timeout(timeout),
            driver: self.driver,
        }
    }

    /// See [`crate::Pager::row_path`].
    pub fn row_path(self, path: &[&str]) -> Self {
        Self {
            inner: self.inner.row_path(path),
            driver: self.driver,
        }
    }

    /// See [`crate::Pager::total`].
    pub fn total(&self) -> Option<u64> {
        self.inner.total()
    }

    /// See [`crate::Pager::is_exhausted`].
    pub fn is_exhausted(&self) -> bool {
        self.inner.is_exhausted()
    }

    /// See [`crate::Pager::next_page`].
    pub fn next_page(&mut self) -> Result<Option<Vec<Box<RawValue>>>> {
        self.driver.block_on(self.inner.next_page())?
    }

    /// See [`crate::Pager::take`].
    pub fn take(&mut self, n: usize) -> Result<Vec<Box<RawValue>>> {
        self.driver.block_on(self.inner.take(n))?
    }

    /// See [`crate::Pager::take_with_page_limit`].
    pub fn take_with_page_limit(
        &mut self,
        n: usize,
        max_pages: usize,
    ) -> Result<Vec<Box<RawValue>>> {
        self.driver
            .block_on(self.inner.take_with_page_limit(n, max_pages))?
    }
}

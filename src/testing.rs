//! Loopback JSON portal for integration tests with synthetic data.
//!
//! Enable `test-support` on your dev dependency. Keep the portal alive until
//! all requests finish. Call [Portal::verify] before resetting or dropping it.
#![doc = include_str!("../docs/test-portal.md")]

use crate::{endpoint::validate_method, Client, Error, Result};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use wiremock::{matchers::any, Mock, MockServer, Request, ResponseTemplate};

/// Distinguishes routes with the same name in both versions of REST.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[non_exhaustive]
pub enum Version {
    /// Legacy REST endpoint with the `.json` method suffix.
    V1,
    /// REST 3.0 endpoint with a bare method name.
    V3,
}

impl Version {
    fn prefix(self) -> &'static str {
        match self {
            Self::V1 => "/rest/1/local/",
            Self::V3 => "/rest/api/1/local/",
        }
    }
}

/// A complete HTTP response, including the REST envelope.
#[derive(Clone)]
pub struct Reply(ResponseTemplate);

impl Reply {
    /// Wrap a successful result in a REST envelope.
    pub fn ok(result: Value) -> Self {
        Self(ResponseTemplate::new(200).set_body_json(json!({"result": result})))
    }

    /// Provide an entire envelope, for example to set `next` or `error`.
    pub fn json(status: u16, envelope: Value) -> Result<Self> {
        if !(200..=599).contains(&status) || matches!(status, 204 | 205 | 304) {
            return Err(Error::Params(
                "expected a final HTTP status allowing JSON".into(),
            ));
        }
        Ok(Self(ResponseTemplate::new(status).set_body_json(envelope)))
    }
}

/// One JSON request. The body is kept in memory, including any user input.
#[derive(Clone)]
#[non_exhaustive]
pub struct Call {
    /// REST endpoint that received the request.
    pub version: Version,
    /// Method name without the v1 suffix.
    pub method: String,
    /// Decoded JSON request body: an object, or the command array of a
    /// REST v3 batch. Use synthetic values only.
    pub params: Value,
}

/// Request counts only. Does not include any request or response data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("test portal: {unexpected} unexpected requests, {unused} unused replies")]
#[non_exhaustive]
pub struct Mismatch {
    /// Number of requests the portal could not serve from configured routes.
    pub unexpected: usize,
    /// Number of queued replies never consumed by the client.
    pub unused: usize,
}

#[derive(Default)]
struct Route {
    pending: VecDeque<Reply>,
    last: Option<Reply>,
}

impl Route {
    fn respond(&mut self) -> Option<ResponseTemplate> {
        if let Some(next) = self.pending.pop_front() {
            self.last = Some(next);
        }
        self.last.as_ref().map(|r| r.0.clone())
    }
}

#[derive(Default)]
struct State {
    routes: HashMap<(Version, String), Route>,
    calls: Vec<Call>,
    unexpected: usize,
}

impl State {
    fn dispatch(&mut self, request: &Request) -> Option<ResponseTemplate> {
        if request.method.as_str() != "POST" || request.url.query().is_some() {
            return None;
        }
        let path = request.url.path();
        let (version, method) = match path.strip_prefix(Version::V1.prefix()) {
            Some(rest) => (Version::V1, rest.strip_suffix(".json")?),
            None => (Version::V3, path.strip_prefix(Version::V3.prefix())?),
        };
        let params: Value = serde_json::from_slice(&request.body).ok()?;
        // Only the REST v3 batch sends an array of commands.
        let batch = version == Version::V3 && method == "batch";
        if !(params.is_object() || batch && params.is_array()) {
            return None;
        }
        self.calls.push(Call {
            version,
            method: method.into(),
            params,
        });
        self.routes.get_mut(&(version, method.into()))?.respond()
    }
}

/// An isolated HTTP server and its scripted responses.
pub struct Portal {
    server: MockServer,
    state: Arc<Mutex<State>>,
}

impl Portal {
    /// Bind to an ephemeral loopback port. Requires a Tokio runtime.
    pub async fn start() -> Self {
        let server = MockServer::builder()
            .disable_request_recording()
            .start()
            .await;
        let state = Arc::new(Mutex::new(State::default()));
        let portal = Self { server, state };
        portal.mount().await;
        portal
    }

    async fn mount(&self) {
        let handler = self.state.clone();
        Mock::given(any())
            .respond_with(move |request: &Request| {
                let mut state = handler.lock().unwrap();
                state.dispatch(request).unwrap_or_else(|| {
                    state.unexpected += 1;
                    ResponseTemplate::new(501).set_body_json(json!({"error": "UNEXPECTED_METHOD"}))
                })
            })
            .mount(&self.server)
            .await;
    }

    /// Build an SDK client with synthetic webhook credentials and proxies disabled.
    pub fn client(&self, version: Version) -> Result<Client> {
        Client::builder(format!("{}{}", self.server.uri(), version.prefix()))
            .allow_http_loopback()
            .no_proxy()
            .build()
    }

    /// Append a response. Each route repeats its last reply until a new one is queued.
    /// Pass the method name without the v1 `.json` suffix. For
    /// [Client::call_batch_v3] use lowercase `batch` on [Version::V3] (other
    /// spellings are refused) and reply with
    /// `Reply::ok(json!([...]))`, one element per command in order.
    pub fn enqueue(&self, version: Version, method: &str, reply: Reply) -> Result<()> {
        validate_method(method)?;
        // The client always sends `batch`; another case would never match.
        if version == Version::V3 && method.eq_ignore_ascii_case("batch") && method != "batch" {
            return Err(Error::Params(
                "use the lowercase REST v3 batch route".into(),
            ));
        }
        self.state
            .lock()
            .unwrap()
            .routes
            .entry((version, method.into()))
            .or_default()
            .pending
            .push_back(reply);
        Ok(())
    }

    /// Snapshot JSON calls, including calls to unconfigured methods.
    pub fn calls(&self) -> Vec<Call> {
        self.state.lock().unwrap().calls.clone()
    }

    /// Snapshot JSON calls to one route, in arrival order.
    pub fn calls_to(&self, version: Version, method: &str) -> Vec<Call> {
        self.state
            .lock()
            .unwrap()
            .calls
            .iter()
            .filter(|c| c.version == version && c.method == method)
            .cloned()
            .collect()
    }

    /// Check for unexpected requests and replies that have never been consumed.
    /// To check an exact count, also assert the length of [Self::calls_to].
    pub fn verify(&self) -> std::result::Result<(), Mismatch> {
        let state = self.state.lock().unwrap();
        let unused = state.routes.values().map(|r| r.pending.len()).sum();
        if state.unexpected == 0 && unused == 0 {
            Ok(())
        } else {
            Err(Mismatch {
                unexpected: state.unexpected,
                unused,
            })
        }
    }

    /// Discard history, routes and mismatches while keeping clients connected.
    /// Finish outstanding requests first. Await this before reusing the client.
    pub async fn reset(&mut self) {
        // Mounted mocks keep their own request copies even with global recording disabled.
        self.server.reset().await;
        *self.state.lock().unwrap() = State::default();
        self.mount().await;
    }
}

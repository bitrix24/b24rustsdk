use std::fmt;

/// Error codes the SDK itself acts on or that callers commonly match.
pub mod codes {
    /// A top-level gateway refusal for a single call allows the SDK to retry.
    /// The same code inside a BI Connector result can follow a write. Check
    /// the actual state before resending it. A REST v3 batch can also have
    /// partial results. See [crate::Client::call_batch_v3].
    pub const QUERY_LIMIT_EXCEEDED: &str = "QUERY_LIMIT_EXCEEDED";
    /// The access token has expired. A session may be able to refresh it.
    pub const EXPIRED_TOKEN: &str = "expired_token";
    /// The supplied token is invalid.
    pub const INVALID_TOKEN: &str = "invalid_token";
    /// The portal did not receive authentication data.
    pub const NO_AUTH_FOUND: &str = "NO_AUTH_FOUND";
    /// The grant lacks a scope required for the requested method.
    pub const INSUFFICIENT_SCOPE: &str = "insufficient_scope";
    /// The requested REST method is unavailable.
    pub const METHOD_NOT_FOUND: &str = "ERROR_METHOD_NOT_FOUND";
}

/// One entry of the REST 3.0 `error.validation` array.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ValidationError {
    /// Request field or integer validation identifier, represented as text.
    pub field: String,
    /// Portal-provided explanation. It may contain submitted values.
    pub message: String,
}

/// An error the portal reported: a code in the body, or a bare HTTP failure.
#[derive(Clone, Default)]
#[non_exhaustive]
pub struct ApiError {
    /// REST method, or command method for a batch sub-error.
    pub method: String,
    /// HTTP attempt within this request or chunk, starting at one.
    pub attempt: u32,
    /// Empty when the body carried no code (a proxy page, a gateway 502).
    pub code: String,
    /// Human-readable detail returned by the portal, potentially including private data.
    pub description: String,
    /// 0 for a sub-error of a batch: those have no status of their own.
    pub http_status: u16,
    /// Field-specific validation details when supplied by REST v3.
    pub validation: Vec<ValidationError>,
    /// Original response text, potentially sensitive. Avoid logging it.
    pub raw_body: String,
    /// Retry-After in seconds when sent by the REST gateway.
    pub retry_after: Option<u64>,
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.method.is_empty() {
            write!(f, "{} attempt {}: ", self.method, self.attempt)?;
        }
        write!(f, "http {}", self.http_status)?;
        if !self.code.is_empty()
            && self.code.len() <= 96
            && self
                .code
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            write!(f, " ({})", self.code)?;
        }
        Ok(())
    }
}

impl fmt::Debug for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

impl std::error::Error for ApiError {}

/// Location and category of a JSON error. Serde's original message can
/// contain payload values and is deliberately excluded from the error chain.
#[derive(Debug, thiserror::Error)]
#[error("{category:?} at line {line} column {column}")]
#[non_exhaustive]
pub struct DecodeError {
    /// JSON error class without the original message or input values.
    pub category: serde_json::error::Category,
    /// Line number reported by the JSON decoder.
    pub line: usize,
    /// Column reported by the JSON decoder.
    pub column: usize,
}

impl From<serde_json::Error> for DecodeError {
    fn from(source: serde_json::Error) -> Self {
        Self {
            category: source.classify(),
            line: source.line(),
            column: source.column(),
        }
    }
}

/// Why an HTTP attempt failed. The request URL is removed from every message.
pub struct TransportError(reqwest::Error);

impl TransportError {
    pub(crate) fn new(source: reqwest::Error) -> Self {
        Self(source.without_url())
    }

    /// This attempt exceeded a timeout. It may have run the method on the
    /// portal, unless [Self::is_connect] is true as well.
    pub fn is_timeout(&self) -> bool {
        self.0.is_timeout()
    }

    /// This attempt failed to establish a connection, for example because
    /// [crate::ClientBuilder::connect_timeout] expired. Earlier attempts of the
    /// same call may have reached the portal.
    pub fn is_connect(&self) -> bool {
        self.0.is_connect()
    }
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

impl fmt::Debug for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.0, f)
    }
}

impl std::error::Error for TransportError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

/// Everything the SDK can fail with.
///
/// Transport errors carry the cause with its URL removed: the URL of a
/// webhook holds its secret, so it must never reach a log through `Display`.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// OAuth exchange, session or token store failure.
    #[cfg(feature = "oauth")]
    #[error("bitrix24: {0}")]
    OAuth(#[from] crate::oauth::OAuthError),

    /// The portal reported a REST error or returned an unsuccessful HTTP status.
    #[error("bitrix24: {0}")]
    Api(#[source] Box<ApiError>),

    /// Overall REST call deadline expired. A write may have taken effect.
    /// The attempt count excludes OAuth exchanges and is zero before send.
    #[error("bitrix24: {method}: call timed out (REST attempts: {attempts})")]
    #[non_exhaustive]
    CallTimeout {
        /// REST method whose deadline elapsed.
        method: String,
        /// Number of HTTP attempts started before the deadline.
        attempts: u32,
    },

    /// A transport failure with an uncertain server-side outcome.
    #[error("bitrix24: request {method} failed: {source}")]
    #[non_exhaustive]
    Transport {
        /// Name of the method being sent.
        method: String,
        /// Underlying request error with the request URL removed.
        #[source]
        source: TransportError,
    },

    /// The SDK could not decode the server response.
    #[error("bitrix24: {method}: response did not decode: {source}")]
    #[non_exhaustive]
    Decode {
        /// Method whose response failed to decode.
        method: String,
        /// Redacted JSON error details.
        #[source]
        source: DecodeError,
    },

    /// Invalid input parameters or a request serialization failure.
    #[error("bitrix24: params: {0}")]
    Params(String),

    /// Command count of a batch that exceeded the single-request limit.
    #[error(
        "bitrix24: batch holds {0} commands, the server runs at most 50 — use call_batch_chunked"
    )]
    BatchTooLong(usize),

    /// A batch reference is invalid or crosses a chunk boundary.
    #[error("bitrix24: bad $result reference: {0}")]
    BadRef(String),

    /// The batch or a requested command result is invalid.
    #[error("bitrix24: batch: {0}")]
    Batch(String),

    /// One batch chunk failed. Inspect `partial` for confirmed IDs,
    /// unknown outcomes, and commands that were never sent.
    #[error("bitrix24: chunked batch stopped at chunk {chunk}: {source}")]
    #[non_exhaustive]
    Chunked {
        /// Zero-based index of the chunk that stopped execution.
        chunk: usize,
        /// Results and command states available at the point of failure.
        partial: Box<crate::BatchResult>,
        /// Reason the chunk could not be completed.
        #[source]
        source: Box<Error>,
    },

    /// A REST v3 batch failed as a whole. The portal returns no per-command
    /// outcome, so `partial` marks every command `Unknown` once a request was
    /// attempted, or `NotSent` when it failed earlier. Reconcile before replay.
    #[error("bitrix24: REST v3 batch failed: {source}")]
    #[non_exhaustive]
    BatchV3 {
        /// Command states in submission order.
        partial: Box<crate::BatchV3Result>,
        /// Original REST, transport or protocol error.
        #[source]
        source: Box<Error>,
    },

    /// Operation requires a REST v3 client.
    #[error("bitrix24: {0} requires REST v3")]
    V1Unsupported(&'static str),

    /// A response violated the expected method contract.
    #[error("bitrix24: invalid protocol response: {0}")]
    Protocol(&'static str),

    /// Operation requires a REST v1 client.
    #[error("bitrix24: {0} works with REST v1 only")]
    V3Unsupported(&'static str),

    /// The cursor did not advance or an empty page advertised a continuation.
    #[error("bitrix24: {method}: the cursor did not move (next={next})")]
    #[non_exhaustive]
    CursorStalled {
        /// Method being paginated.
        method: String,
        /// Value of `next` on the rejected page.
        next: u64,
    },

    /// Pagination could not locate the expected rows in the response.
    #[error("bitrix24: {method}: no row array in result")]
    #[non_exhaustive]
    NoRows {
        /// Method whose response did not contain rows.
        method: String,
    },

    /// The endpoint is invalid or the HTTP client could not be built.
    #[error("bitrix24: invalid base url: {0}")]
    Url(String),

    /// The blocking client was used inside a Tokio runtime or could not
    /// start its own runtime.
    #[cfg(feature = "blocking")]
    #[error("bitrix24: blocking: {0}")]
    Blocking(&'static str),
}

impl From<ApiError> for Error {
    fn from(api: ApiError) -> Self {
        Self::Api(Box::new(api))
    }
}

impl Error {
    /// The portal's error, if this is one.
    pub fn api(&self) -> Option<&ApiError> {
        match self {
            Error::Api(e) => Some(e),
            _ => None,
        }
    }

    /// The portal's error code, if any.
    pub fn code(&self) -> Option<&str> {
        self.api()
            .map(|e| e.code.as_str())
            .filter(|c| !c.is_empty())
    }

    /// Whether this is the portal error `code`.
    pub fn is_code(&self, code: &str) -> bool {
        self.code() == Some(code)
    }

    /// The executor calls this only for transport and top-level errors.
    /// Embedded method errors bypass the retry policy, even when their code
    /// matches a gateway rejection. Transport failures and code-less 5xx
    /// responses allow retries only for calls declared idempotent.
    pub(crate) fn retryable(&self, idempotent: bool) -> bool {
        match self {
            Error::Transport { .. } => idempotent,
            Error::Api(e) if e.code == codes::QUERY_LIMIT_EXCEEDED => true,
            Error::Api(e) if e.code.is_empty() && e.http_status >= 500 => idempotent,
            _ => false,
        }
    }
}

/// Result of a Bitrix24 call or a local SDK operation.
pub type Result<T, E = Error> = std::result::Result<T, E>;

//! Parse Bitrix24 page requests and events without a web framework.
//!
//! Parsed fields are untrusted. Supply a [Verifier] with your configured
//! client ID. For an event, load the current [Installation] by that ID and
//! the claimed member ID. Only persist a [Verified::replacement] after
//! verification succeeds. The application owns storage and session revocation.
//!
//! ```no_run
//! # use bitrix24::app::{AppError, AppEvent, Installation, Verifier, EventKind};
//! # async fn handle(verifier: &Verifier, saved: Option<&Installation>,
//! #                 content_type: &str, body: &[u8]) -> Result<(), AppError> {
//! let event = AppEvent::parse(content_type, body)?;
//! let verified = verifier.verify_event(event, saved).await?;
//! if let Some(next) = verified.replacement() {
//!     // Atomically persist next, checking that saved is still current.
//! } else if verified.get().kind() == EventKind::Uninstall {
//!     // Deactivate this installation and revoke its sessions.
//! }
//! # Ok(()) }
//! ```

mod parse;
mod verify;

pub use parse::{AppAuth, AppEvent, AppRequest, EventKind};
pub use verify::{AppInfo, Installation, Verified, Verifier};

/// Maximum byte length of a callback body or an app.info response.
pub const MAX_BODY_BYTES: usize = 1 << 20;

/// Callback errors never include field values, tokens or response bodies.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum AppError {
    /// The callback exceeded [MAX_BODY_BYTES].
    #[error("app callback body too large")]
    TooLarge,
    /// The request was neither form data nor JSON.
    #[error("unsupported app callback content type")]
    ContentType,
    /// Missing, malformed or ambiguous callback fields.
    #[error("invalid app callback: {0}")]
    Invalid(&'static str),
    /// No saved installation was supplied for an event requiring one.
    #[error("missing app installation")]
    NoInstallation,
    /// The callback does not match the configured or confirmed identity.
    #[error("app identity mismatch: {0}")]
    Mismatch(&'static str),
    /// Both regions explicitly rejected the token as unknown.
    #[error("app.info: unknown token")]
    UnknownToken,
    /// The authorization service recognized an expired token.
    #[error("app.info: expired token")]
    ExpiredToken,
    /// The authorization service refused the request.
    #[error("app.info rejected the request (HTTP {0})")]
    Rejected(u16),
    /// Invalid, incomplete or oversized authorization service response.
    #[error("invalid app.info response")]
    InvalidInfo,
    /// No usable HTTP response was received.
    #[error("app.info unavailable")]
    Unavailable,
}

type Result<T> = std::result::Result<T, AppError>;

// Callback metadata and arbitrary event data may also contain credentials.
macro_rules! redacted {
    ($($name:ident),+ $(,)?) => {$(
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(concat!(stringify!($name), "([redacted])"))
            }
        }
    )+};
}
redacted!(
    AppRequest,
    AppAuth,
    AppEvent,
    AppInfo,
    Installation,
    Verifier
);

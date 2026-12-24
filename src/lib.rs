//! Async Bitrix24 REST client for server applications.
//!
//! [Client::call] accepts REST methods by name. Enable `typed` for user, department,
//! CRM and task methods, `oauth` for shared sessions and typed event methods
//! when paired with `typed`, and `app` for callback
//! verification and `multipart` for buffered uploads. Enable `blocking` for a
//! synchronous client in the `blocking` module.
//!
//! ```no_run
//! # async fn example() -> bitrix24::Result<()> {
//! let client = bitrix24::Client::new(&std::env::var("B24_TEST_WEBHOOK_URL").unwrap())?;
//! let user = client.call("user.current", &()).await?;
//! # Ok(()) }
//! ```
//!
//! # Compatibility
//!
//! The portal adds fields and values over time, so minor releases may add:
//!
//! - fields to responses and errors, and variants to the enums marked
//!   `non_exhaustive`. Match them with `..` and a `_` arm;
//! - optional fields to request types. Finish their literals with
//!   `..Default::default()` or `..Type::new(...)` and patterns with `..`.
//!
//! Request types are not `non_exhaustive`, so the compiler also accepts code
//! that lists every field. The compatibility guarantee does not cover such
//! code: it can stop compiling after a minor update.
//!
//! ```
//! # #[cfg(feature = "typed")] {
//! use bitrix24::{typed::restv3::GetParams, Id};
//!
//! let params = GetParams {
//!     select: Some(vec!["id".into(), "title".into()]),
//!     ..GetParams::new(Id(42))
//! };
//! # }
//! ```

mod batch;
mod batch_v3;
mod client;
mod endpoint;
mod error;
mod execute;
mod id;
mod multifield;
#[cfg(feature = "multipart")]
mod multipart;
mod pager;
mod phpq;
mod request;
mod response;
mod transport;

#[cfg(feature = "test-support")]
pub mod testing;

pub use batch::{result_ref, Batch, BatchChunk, BatchResult, CmdId, CmdState, MAX_BATCH_COMMANDS};
pub use batch_v3::{BatchV3, BatchV3Result, BatchV3Slot, MAX_BATCH_V3_COMMANDS};
pub use client::{CallOptions, Client, ClientBuilder, Retry};
pub use error::{codes, ApiError, DecodeError, Error, Result, TransportError, ValidationError};
pub use id::Id;
pub use multifield::Multifield;
pub use pager::{Pager, ScanOptions};
pub use response::{is_empty, lookup, unwrap_key, CallResult};

#[cfg(feature = "typed")]
pub mod typed;

/// Default payload limit for `Upload` and template files built from bytes.
#[cfg(any(feature = "typed", feature = "multipart"))]
pub(crate) const UPLOAD_LIMIT: usize = 16 * 1024 * 1024;

#[cfg(feature = "multipart")]
pub use multipart::Upload;

#[cfg(feature = "oauth")]
pub mod oauth;

#[cfg(feature = "app")]
pub mod app;

#[cfg(feature = "blocking")]
pub mod blocking;

#[cfg(all(doctest, feature = "typed"))]
#[doc = include_str!("../README.md")]
struct QuickStart;

#[cfg(all(doctest, feature = "typed"))]
#[doc = include_str!("../README.ru.md")]
struct QuickStartRu;

#[cfg(all(doctest, feature = "app", feature = "multipart"))]
#[doc = include_str!("../docs/recipes.md")]
struct Recipes;

#[cfg(all(doctest, feature = "typed"))]
#[doc = include_str!("../docs/typed-templates.md")]
struct TypedTemplates;

#[cfg(all(test, feature = "typed"))]
mod parity_tests;

#[cfg(all(doctest, feature = "oauth"))]
#[doc = include_str!("../docs/oauth-v3.md")]
struct OAuthV3;

#[cfg(all(doctest, feature = "blocking", feature = "typed"))]
#[doc = include_str!("../docs/blocking.md")]
struct Blocking;

#[cfg(doctest)]
#[doc = include_str!("../docs/call-timeout.md")]
struct CallTimeout;

#[cfg(doctest)]
#[doc = include_str!("../CHANGELOG.md")]
struct Migration;

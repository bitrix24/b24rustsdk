# Change log

## Unreleased

- The documentation on docs.rs covers every feature, including `typed`, `oauth`, `app`, `blocking`, `multipart` and `test-support`. The 0.1.0 and 0.2.0 pages show only the default API.
- The documents in `docs/` are now in English.

## 0.2.0

This release prepares the public API for 1.0. After 1.0, minor releases may add fields to responses and errors, values to most enums, and optional fields to request types.

Request types still accept struct literals, so the guarantee for them covers only literals that end with `..Default::default()` or `..Type::new(...)` and patterns that end with `..`. Code that lists every field of a request type can stop compiling after a minor update.

- `ClientBuilder` has its own settings: `proxy`, `no_proxy`, `add_root_certificate_pem`, `pool_max_idle_per_host` and `pool_idle_timeout`. They replace `http_builder`, so the SDK no longer dictates the reqwest version of your application.
- `Error::Transport` carries `TransportError` with `is_timeout` and `is_connect`.
- Responses, errors and most enums are `non_exhaustive`.
- An unknown event delivery mode, numerator reset period or preset field kind decodes as `Unknown` instead of failing the whole response. The original value stays in `raw`.
- `Subscription::offline` and `offline_for_connector` build offline subscriptions. `TokenSet`, `Installation` and `ValidationError` implement `Default`.
- Added constructors for `FieldValueInput`, `SetRow`, `RelationInput`, `SettingsInput`, `BindOptions`, `tasks::AddParams` and `categories::Filter`.
- Treat `total = -1` as an unknown count for `im.recent.list`, including REST v1 batches. To page through chats, omit `LAST_MESSAGE_DATE`, start at `OFFSET = 0` and increase `OFFSET` by `LIMIT` while `hasMore` is true. `Pager` follows `next`, which can repeat chats after a short page.
- Report nested BI Connector errors for REST v1 connector, source, dataset and table methods in direct calls and individual batch commands. This includes numeric code zero, empty codes with an error description and codes without a description. Check the server state before retrying writes.
- Preserve integer REST v3 validation fields as decimal strings, including Booking error identifiers.

### Migration from 0.1

| 0.1 | 0.2 |
| --- | --- |
| `.http_builder(reqwest::Client::builder().no_proxy())` | `.no_proxy()` |
| `.http_builder(...)` with an HTTP proxy, root certificates or pool limits | The `ClientBuilder` methods listed above. Other reqwest settings, such as SOCKS proxies, client certificates or a custom DNS resolver, have no replacement yet |
| A proxy URL that reqwest cannot use, ignored without an error | `build` returns `Error::Params` |
| `reqwest::Error` in `Error::Transport` | `TransportError`. The remaining details are in its message and `source()` |
| `Error::Chunked { chunk, partial, source }` | `Error::Chunked { chunk, partial, source, .. }`, likewise for other variants with named fields |
| `let ListResult { items, next, total } = page` and other exhaustive response patterns | Add `..` |
| Exhaustive `match` on `CmdState`, `EventKind`, `YesNo` and other extendable enums | Add a `_` arm |
| `Subscription::Online { .. }` and `Subscription::Offline { .. }` literals | `Subscription::online`, `online_for_user`, `offline` or `offline_for_connector` |
| Struct literals for `ApiError` and `ValidationError`, for example in tests | Start with `default()` and assign fields |
| Struct literals for responses, for example in tests | Decode a record from JSON. Get list pages and other method results from the [local test portal](docs/test-portal.md). Only `Verifier` creates `AppInfo`, so pass the fields you need to the code under test |
| Building `Error::CallTimeout`, `Transport` and other variants with named fields | Only the SDK builds them. For tests, a zero `with_call_timeout` gives `CallTimeout` and a closed loopback port gives `Transport` |

## 0.1.0

First release. See [support in 0.1.0](https://github.com/bitrix24/b24rustsdk/blob/v0.1.0/README.md#support-in-010).

- Asynchronous client for REST v1 and v3 with webhooks and OAuth, retries, call deadlines, v1 batches with per-command states and pagination.
- [Typed methods](docs/typed-0.1.md): 203 operations with `typed` and 216 with `typed,oauth`, including CRM, tasks, users, departments, currencies, product rows and [application info, settings and placements](docs/typed-app.md).
- Server applications: OAuth sessions shared by REST v1 and v3, install, update and uninstall callbacks, event verification and subscriptions.
- [REST v3 batch](docs/batch-v3-probe.md) with `BatchV3` and `call_batch_v3`. Results are read by position. A failed batch marks every command `NotSent` or `Unknown`; the SDK never resends it.
- `TemplateFile::from_bytes` encodes DOCX bytes for [CRM document templates](docs/typed-templates.md). Binary multipart parts for template writes are rejected before HTTP because the portal answers HTTP 400.
- Opt-in [synchronous client](docs/blocking.md) under the `blocking` feature. The minimum Tokio version is 1.39.
- [Local test portal](docs/test-portal.md) for downstream tests with `test-support`.
- Lower CPU and memory cost on hot paths, measured with [synthetic benchmarks](benches/results/comparison.md) (`tools/bench.sh`). Preparing a 50-command batch is about 3x faster with 155 instead of 13,659 allocations. A 5,000-command batch runs 65% faster. `scan` over 100,000 rows is 27% faster. Retries no longer copy the request body. Wire bytes and the public API are unchanged.

### Migration from 0.0.0-spike

| Spike | 0.1 |
| --- | --- |
| Rust 1.75 declared | Rust 1.88 minimum with the checked-in lock file |
| `http_client` | `http_builder` in 0.1, replaced by `ClientBuilder` settings in 0.2. SDK applies timeouts and disables redirects |
| Local HTTP | Explicit `allow_http_loopback()` for mock servers. Portal URLs require HTTPS |
| Batch references | Enable `batch.halt = true` and keep dependencies within a single chunk |
| Batch request failure | Match `Error::Chunked` for both single and chunked requests. Inspect the source and confirmed partial results |
| `Error::Api(ApiError)` | `Error::Api(Box<ApiError>)` keeps the result type small. Access the details through `error.api()` |
| Struct literals for `ApiError` | Supply `method`, `attempt` and `retry_after`, or start with `ApiError::default()` as below |
| Serde error text | `DecodeError` provides category and position without exposing values |

For a synthetic REST error in application tests, the new fields have defaults.
Use `Error::from` to construct the boxed variant.

```rust
use bitrix24::{ApiError, Error};

let mut api = ApiError::default();
api.code = "ACCESS_DENIED".into();
api.description = "Example".into();
api.http_status = 403;
let error = Error::from(api);
let details = error.api().unwrap();
assert_eq!(details.code, "ACCESS_DENIED");
assert_eq!(details.method, "");
assert_eq!(details.attempt, 0);
assert_eq!(details.retry_after, None);
```

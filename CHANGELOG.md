# Change log

## Unreleased

- Treat `total = -1` as an unknown count for `im.recent.list`, including REST v1 batches. To page through chats, omit `LAST_MESSAGE_DATE`, start at `OFFSET = 0` and increase `OFFSET` by `LIMIT` while `hasMore` is true. `Pager` follows `next`, which can repeat chats after a short page.
- Report nested BI Connector errors for REST v1 connector, source, dataset and table methods in direct calls and individual batch commands. This includes numeric code zero, empty codes with an error description and codes without a description. Check the server state before retrying writes.
- Preserve integer REST v3 validation fields as decimal strings, including Booking error identifiers.

## 0.1.0

First release. See [support in 0.1.0](README.md#support-in-010).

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
| `http_client` | Supply a reqwest builder via `http_builder`. SDK applies timeouts and disables redirects |
| Local HTTP | Explicit `allow_http_loopback()` for mock servers. Portal URLs require HTTPS |
| Batch references | Enable `batch.halt = true` and keep dependencies within a single chunk |
| Batch request failure | Match `Error::Chunked` for both single and chunked requests. Inspect the source and confirmed partial results |
| `Error::Api(ApiError)` | `Error::Api(Box<ApiError>)` keeps the result type small. Access the details through `error.api()` |
| Struct literals for `ApiError` | Supply `method`, `attempt` and `retry_after`, or use struct update syntax as below |
| Serde error text | `DecodeError` provides category and position without exposing values |

For a synthetic REST error in application tests, the new fields have defaults.
Use `Error::from` to construct the boxed variant.

```rust
use bitrix24::{ApiError, Error};

let error = Error::from(ApiError {
    code: "ACCESS_DENIED".into(),
    description: "Example".into(),
    http_status: 403,
    validation: Vec::new(),
    raw_body: String::new(),
    ..ApiError::default()
});
let details = error.api().unwrap();
assert_eq!(details.code, "ACCESS_DENIED");
assert_eq!(details.method, "");
assert_eq!(details.attempt, 0);
assert_eq!(details.retry_after, None);
```

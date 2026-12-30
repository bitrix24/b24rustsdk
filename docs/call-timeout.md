# REST call timeout

`Client::with_call_timeout` returns a copy of the client with the same connection pool and the same OAuth session. The original client keeps its settings. By default there is no overall timeout.

```no_run
use bitrix24::{Client, Result};
use std::time::Duration;

async fn read(client: &Client) -> Result<()> {
    let limited = client.with_call_timeout(Duration::from_secs(8));
    let _profile = limited.call("profile", &()).await?;

    let mut pages = limited.pages("crm.deal.list", &())?
        .with_page_timeout(Duration::from_secs(12));
    let _rows = pages.take(100).await?;
    Ok(())
}
```

Each call of `call`, `call_opts`, `call_json`, a typed method and `call_multipart` has its own deadline. It is counted from the start of execution of the prepared REST request and includes all HTTP attempts, reading the response, delays between attempts, `Retry-After` and waiting for an OAuth refresh. The Tokio timer does not interrupt synchronous parameter preparation and result conversion.

## What happens when the deadline expires

`Error::CallTimeout { method, attempts, .. }` contains the method name and the number of REST attempts started. An OAuth exchange is not included in this count. With `Duration::ZERO`, a valid request ends with `attempts = 0` before sending. Local validation errors for the parameters and the method are still returned. For example, with OAuth v1 and v3, a manually passed `auth` key at the top level of the JSON causes `Error::Params` even with a zero limit.

After waiting for an HTTP response or an OAuth refresh, the client compares the time with the call deadline. If the deadline has already expired, the client returns `Error::CallTimeout`, even when a response or an error is already available.

- **Writes.** The SDK stops retries even with `CallOptions::idempotent()`. If sending has started, the server may have performed the write. Reconcile the result before a retry.
- **OAuth.** The call stops waiting. A session refresh that has already started continues for the other clients.
- **Pages.** In `pages` and `scan`, each fetch gets the full limit, including fetches within one `take`. The cursor, `total` and accumulated rows are kept. Repeat `take` or `next_page` on the same object. Use `pager = pager.with_page_timeout(duration)` to change the limit of the following fetches. Reading the buffer needs no request.
- **Batch.** Each chunk gets its own limit. In `Error::Chunked`, the `source` field contains `CallTimeout`, and `partial` keeps the confirmed results. Commands of the current chunk have the status `NotSent` with zero attempts and `Unknown` after sending has started. The following chunks stay `NotSent`.

## How the HTTP attempt timeout differs

`ClientBuilder::timeout` limits each attempt separately (90 seconds by default). If it expires before the overall deadline, the [regular retry policy](architecture-0.1.md#4-retries-and-limits) applies. After a transport error or HTTP 5xx without a code, retries are allowed only for idempotent calls. Typed reads and pagination enable them automatically. A top-level `QUERY_LIMIT_EXCEEDED` allows a retry for writes too. The overall deadline does not move in this case.

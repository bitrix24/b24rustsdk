# Synchronous client

The `blocking` feature (off by default) adds the `bitrix24::blocking` module for scripts and applications without async. It brings in no new dependencies: it enables the `rt`, `rt-multi-thread` and `net` features in Tokio, which is already used. The minimum Tokio version in the crate is 1.39.

| Cargo feature | Available operations |
| --- | --- |
| `blocking` | Synchronous `bitrix24::blocking::Client`: `call`, `call_json`, `call_opts`, v1 batches, pagination and `run` for any typed method. Can be combined with `typed`, `oauth`, `app` and `multipart` |

```toml
[dependencies]
bitrix24 = { version = "0.2.0", features = ["blocking", "typed"] }
serde_json = "1"
```

## How it works

`blocking::Client` wraps the asynchronous `bitrix24::Client` and owns its own Tokio runtime with one worker thread. A call runs on the thread that made it, while the worker thread drives background tasks, such as an OAuth token refresh, between calls and after them. Clones, including those from `with_call_timeout`, share the connection pool, OAuth session and runtime. The client is `Send + Sync`, `Pager` is `Send`. Calls of clones from several threads run concurrently.

The constructors mirror the asynchronous client: `new` and `builder` for v1 and v3 webhooks, `from_session`, `from_session_v3`, `session_builder` and `session_v3_builder` with the `oauth` feature. The builder accepts the same settings: retries, timeouts, proxy, root certificates and connection pool. `from_async` wraps an already configured `bitrix24::Client`. Errors, batches, page cursors and timeouts behave the same way as in the asynchronous API.

```no_run
use bitrix24::blocking::Client;
use bitrix24::{Batch, Result};

fn main() -> Result<()> {
    let client = Client::new(&std::env::var("B24_TEST_WEBHOOK_URL").unwrap())?;

    let _profile = client.call("profile", &())?;

    let mut batch = Batch::new();
    let me = batch.add("user.current", &())?;
    let _result = client.call_batch(&batch)?.decode::<serde_json::Value>(&me)?;

    let mut pages = client.pages("crm.deal.list", &serde_json::json!({"select": ["ID"]}))?;
    while let Some(rows) = pages.next_page()? {
        println!("{} rows", rows.len());
    }
    Ok(())
}
```

## Typed methods

Typed methods have no separate synchronous wrappers. `run` executes an asynchronous closure over the inner client to completion, so the whole [catalog](typed-0.1.md) is available:

```no_run
# fn example(client: &bitrix24::blocking::Client) -> bitrix24::Result<()> {
let me = client.run(async |c| c.user().current().await)?;
let deals = client.run(async |c| {
    let first = c.call("crm.deal.list", &()).await?;
    let second = c.call("crm.deal.list", &serde_json::json!({"start": 50})).await?;
    Ok((first, second))
})?;
# let _ = (me, deals);
# Ok(()) }
```

Asynchronous closures (`async |c| ...`) are stable since Rust 1.85. For an arbitrary future there is `block_on`. It returns the result of the future wrapped in `bitrix24::Result`.

## Inside an asynchronous runtime

The synchronous client does not block a thread of an asynchronous runtime. If a call is made inside Tokio, including on a `spawn_blocking` thread, the client immediately returns `Error::Blocking` and does not send the request. In asynchronous code, use `bitrix24::Client`. Call a synchronous library from an asynchronous application on a separate `std::thread`.

The last owner of the client can drop it inside a runtime too, without a panic. If the client runtime still has background tasks, the drop neither waits for them nor cancels them: the runtime shuts down on a separate thread when the tasks finish, but after 60 seconds at the latest. Exiting the process interrupts them, as in the asynchronous client.

## OAuth

`from_session` and `from_session_v3` work as in the asynchronous client. The refresh token exchange runs as a task on the worker thread of the client runtime and does not depend on the call that started it. If the call is interrupted by `with_call_timeout` or a page timeout and the client is dropped, the exchange still completes and the new pair is saved in `TokenStore`. Other clients of the same `Session`, synchronous and asynchronous, receive it without waiting for the next call.

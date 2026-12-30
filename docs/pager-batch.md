# Pagination and command IDs in REST v1

## Offset parameter name

The regular `client.pages(method, &params)` uses `start`. If a method takes the offset in another field, pass its name to `pages_with_cursor`. In both cases, the client takes the next offset from `next` in the response. Do not calculate it from the number of rows received. For example, the [list of colleagues](https://apidocs.bitrix24.com/api-reference/chats/departments/im-department-colleagues-list.html) takes `OFFSET` and returns IDs by default.

```no_run
use bitrix24::{Client, Pager, Result};
use serde_json::json;
use std::time::Duration;

fn colleagues(client: &Client) -> Result<Pager> {
    let params = json!({"OFFSET": 0});
    let pager = client.pages_with_cursor("im.department.colleagues.list", &params, "OFFSET")?;
    Ok(pager.with_page_timeout(Duration::from_secs(15)))
}
```

- The name matches `[A-Za-z_][A-Za-z0-9_]*`. The names `auth`, `filter`, `order`, `sort` and `select` are reserved in any case.
- The initial offset is set in the selected field as a number or a string of decimal digits in the `u64` range. By default, zero is sent. The key lookup is case-insensitive, and the request uses exactly the spelling given in the third argument.
- When you choose another cursor, remove `start` and `auth` from the top level. Two variants of one key, for example `OFFSET` and `offset`, give `Error::Params` before any HTTP request. Nested keys stay unchanged.
- If `next` is missing, the current page is the last one. A repeated or decreasing offset gives `Error::CursorStalled`. Automatic pagination is not available on REST v3. A separate `BatchV3` runs REST v3 batch requests, see the [batch v3 check](batch-v3-probe.md#ru).

## Limit the work per call

`take_with_page_limit(n, max_pages)` returns up to `n` rows and loads no more than `max_pages` new pages. The next call gets its own limit. With zero pages, only rows from the buffer are available, and with zero rows, the buffer is kept. `take(n)` still works without a limit on the number of pages. `next_page()` returns the rest of the buffer first.

```no_run
use bitrix24::{Client, Result, ScanOptions};
use serde_json::json;

async fn count_deals(client: &Client) -> Result<usize> {
    let params = json!({"select": ["ID", "TITLE"]});
    let mut scan = client.scan("crm.deal.list", &params, ScanOptions::desc())?;
    let mut count = 0;
    while !scan.is_exhausted() {
        let rows = scan.take_with_page_limit(100, 2).await?;
        count += rows.len();
    }
    Ok(count)
}
```

A short portion may mean that the limit ran out. Check `is_exhausted()`: it returns `true` when the end of the list is confirmed and the buffer is empty. The limit counts logical page loads. One load may need several HTTP attempts. Read retries and waiting for OAuth are included in the [page timeout](call-timeout.md).

`scan` needs a unique numeric ID. With an explicit `select`, include it in the selection. The client sends `start=-1`. In ascending order, the next page is requested with `>ID`, in descending order with `<ID`. The last row of a fully validated page sets the boundary. Even after a single row, another request is needed. An empty array without `next` confirms the end. If data changes on the server at the same time, the scan does not guarantee a snapshot of the data at one point in time.

In both modes, an empty page with `next` means `Error::CursorStalled`. After an error, the cursor and `total` stay at the last accepted page. Rows that are already loaded are kept. Repeat the call on the same `Pager` or take the accumulated rows with `take_with_page_limit(n, 0)`.

## Match IDs to commands

`BatchResult::ids_by_position()` returns a `Vec<Option<Id>>` of length `order().len()`, including all commands in `Error::Chunked.partial`. The index matches the order in which the commands were added. The familiar `ids()` keeps decoding and command errors and skips `Unknown` and `NotSent`.

```no_run
use bitrix24::{Batch, BatchResult, Client, CmdId, Error, Id, Result};

async fn submit(
    client: &Client,
    batch: &Batch,
    mut save: impl FnMut(&CmdId, Option<Id>),
) -> Result<BatchResult> {
    let outcome = client.call_batch_chunked(batch).await;
    let result = match &outcome {
        Ok(result) => result,
        Err(Error::Chunked { partial, .. }) => partial.as_ref(),
        Err(_) => return outcome,
    };
    for (command, id) in result.order().iter().zip(result.ids_by_position()) {
        save(command, id);
    }
    outcome
}
```

A position contains `Some(Id)` only if the command successfully returned a positive ID as a bare number or decimal string. Zero, `null`, `true`, an object with a nested ID and other responses without such an ID give `None`. To examine them, use `state()`, `get()` and `decode()`. The `Failed`, `Skipped`, `Unknown` and `NotSent` statuses also give `None`.

For example, if the response to the second chunk of a 101-command batch is lost, the first 50 positions keep their confirmed IDs, positions 51–100 get the `Unknown` status, and position 101 gets `NotSent`. If part of the response could be confirmed, its IDs stay in their places. Before retrying a write with an unknown outcome, reconcile the state on the server.

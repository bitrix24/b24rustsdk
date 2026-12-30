# Integration examples

In all examples, async code runs on Tokio. The first three use the default build. The following ones require `oauth`, `app` or `multipart`. For typed v1 and v3 reads, see the [separate example](typed-0.1.md).

## Read a profile

```rust,no_run
use bitrix24::{Client, Id, Result};
use serde::Deserialize;

#[derive(Deserialize)]
struct User {
    #[serde(rename = "ID")]
    id: Id,
}

async fn user_id(client: &Client) -> Result<Id> {
    let user: User = client.call_json("user.current", &()).await?;
    Ok(user.id)
}
```

## Export deals in ascending ID order

Process the data page by page. If records change during the read, the result set may change.

```rust,no_run
use bitrix24::{Client, Result, ScanOptions};
use serde_json::json;

async fn export(client: &Client) -> Result<usize> {
    let params = json!({"select":["ID","TITLE"]});
    let mut scan = client.scan("crm.deal.list", &params, ScanOptions::asc())?;
    let mut count = 0;
    while let Some(rows) = scan.next_page().await? {
        // Save the page to the target system here.
        count += rows.len();
    }
    Ok(count)
}
```

## Handle a partial batch result

In this example, each command creates a record and returns a positive ID. The function saves the confirmed IDs together with the command names in the supplied vector. In your application, keep this log separately for each batch. Before retrying a write, check `Unknown` outcomes and responses without the expected ID.

If there are references, enable `batch.halt`. Each reference must point to an earlier command in the same chunk. Use at least one non-numeric character in your own command names.

```rust
use bitrix24::{Batch, BatchResult, Client, CmdId, Error, Id};

#[derive(Debug)]
enum RunError {
    Partial(BatchResult),
    Sdk(Error),
}

async fn run(
    client: &Client,
    batch: &Batch,
    saved: &mut Vec<(CmdId, Id)>,
) -> Result<BatchResult, RunError> {
    let before = saved.len();
    let mut save = |result: &BatchResult| {
        for (cmd, id) in result.order().iter().zip(result.ids_by_position()) {
            if let Some(id) = id {
                saved.push((cmd.clone(), id));
            }
        }
    };
    let result = client
        .call_batch_chunked(batch)
        .await
        .inspect_err(|error| {
            if let Error::Chunked { partial, .. } = error {
                save(partial);
            }
        })
        .map_err(RunError::Sdk)?;
    save(&result);
    if result.has_errors() || saved.len() - before != result.order().len() {
        return Err(RunError::Partial(result));
    }
    Ok(result)
}
# include!(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/acceptance/recipe.rs"));
# fn main() { check_recipe(); }
```

On `RunError::Partial(result)`, check `result.state(id)`, `result.errors()` and `result.ids_by_position()`. On `RunError::Sdk(Error::Chunked { partial, chunk, source, .. })`, the same states are available in `partial`, and the chunk number and the cause of the failure are preserved. For example, if command 52 of 120 fails with `halt = true`, the log contains 51 IDs, another 48 commands are skipped and 20 are not sent.

## Exchange a code and save the first pair

Use a one-time random `state` bound to the sign-in attempt. Take the expected value from the user's session and delete it before the call. Pass a store for the new grant with initial version 0. The `TokenStore` implementation atomically saves the pair and increments the version. For an example of an in-memory implementation, see the [OAuth tests](../src/oauth/tests.rs).

```rust,no_run
use bitrix24::{Client, oauth::{self, OAuthError, Session, TokenStore}};
use std::sync::Arc;

async fn complete_login(
    oauth: oauth::Client,
    store: Arc<dyn TokenStore>,
    expected: String,
    returned: &str,
    code: &str,
) -> bitrix24::Result<Client> {
    if expected.is_empty() || expected != returned {
        return Err(OAuthError::Invalid.into());
    }
    let pair = oauth.exchange_code(code).await?;
    store.save(0, &pair).await.map_err(|_| OAuthError::Storage)?;
    let session = Session::load(oauth, store).await?;
    Client::from_session(session)
}
```

Separate stores by application, installation, user and grant. To start again, load the saved pair with `Session::load`. When several processes use one grant, the application coordinates the refresh between them.

## Verify an incoming event

Select the active installation by application ID and `member_id`. The installation may be absent on the first `ONAPPINSTALL`. After verification, the application itself saves the replacement or disables the installation on uninstall. Validate the event payload separately.

```rust,no_run
use bitrix24::app::{AppEvent, AppError, Installation, Verified, Verifier};

async fn event(
    verifier: &Verifier, saved: Option<&Installation>, mime: &str, body: &[u8]
) -> Result<Verified<AppEvent>, AppError> {
    let event = AppEvent::parse(mime, body)?;
    verifier.verify_event(event, saved).await
}
```

## Send a file

Pass the method name, the fields and the file according to the contract of the specific v1 method. Make sure that the method supports multipart. By default, the SDK limits the data size to 16 MiB.

```rust,no_run
use bitrix24::{Client, CallResult, Result, Upload};

async fn upload(client: &Client, method: &str, field: &str, bytes: Vec<u8>) -> Result<CallResult> {
    let form = Upload::new().file(field, "sample.docx", bytes);
    client.call_multipart(method, form).await
}
```

### Upload a DOCX to a CRM template

The `crm.documentgenerator.template.add` and `crm.documentgenerator.template.update` methods read the file only as a `[name, base64]` pair in `fields.file`. The server responds with HTTP 400 to a separate binary part `fields[file]`. With the `typed` Cargo feature, pass the file bytes to `TemplateFile::from_bytes`, and the SDK encodes them itself.

```rust,no_run
# #[cfg(feature = "typed")]
async fn add_template(client: &bitrix24::Client, numerator: bitrix24::Id, docx: &[u8])
    -> bitrix24::Result<bitrix24::typed::templates::Template>
{
    use bitrix24::typed::templates::{TemplateFields, TemplateFile, YesNo};
    // let docx = std::fs::read("contract.docx")?;
    let file = TemplateFile::from_bytes("contract.docx", docx)?;
    let mut fields = TemplateFields::new("Contract", file, numerator, "ru", vec!["2".into()]);
    fields.active = Some(YesNo::No);
    client.templates().add(&fields).await
}
```

The same `TemplateFile` replaces the file through `update(id, &fields)`. `from_bytes` returns `Error::Params` if the name and encoded content exceed 16 MiB, the same as the default `Upload` limit. For a multipart form, use `Upload::base64_file`: it creates the text fields `fields[file][0]` and `fields[file][1]` and counts the length of the encoded text toward the limit.

```rust,no_run
use bitrix24::{CallResult, Client, Result, Upload};

async fn add_template(client: &Client, fields: Upload, bytes: Vec<u8>) -> Result<CallResult> {
    let form = fields.base64_file("fields[file]", "sample.docx", bytes);
    client.call_multipart("crm.documentgenerator.template.add", form).await
}
```

`call_multipart` rejects `Upload::file` for these two methods before any HTTP request and suggests `Upload::base64_file`. For other methods, such as `disk.*`, the binary part is sent as before. The client does not change the transfer format after a write error.

[Full form and content check](../examples/acceptance/files.rs) · [Create a CRM template](https://apidocs.bitrix24.com/api-reference/crm/document-generator/templates/crm-document-generator-template-add.html) · [Upload formats](https://apidocs.bitrix24.com/api-reference/files/how-to-upload-files.html)

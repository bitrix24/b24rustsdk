# OAuth for REST 3.0

Enable `oauth`. Load one `Session` per application, installation and user. Pass its clone to the second client so that both use one token pair and refresh it together.

```rust
use bitrix24::{oauth::Session, Client, Result};

fn clients(session: Session) -> Result<(Client, Client)> {
    let v1 = Client::from_session(session.clone())?;
    let v3 = Client::from_session_v3(session)?;
    Ok((v1, v3))
}
```

To configure the transport and retries, use `Client::session_v3_builder(session)`. It returns a regular `ClientBuilder`. The `.build()?` call checks the v1 endpoint and adds the `api` segment only to the path of v3 requests. The scheme, host, port and prefix are kept. `TokenStore` keeps the original `client_endpoint` of the form `https://example.test/site/rest/`. An address ending in `/rest/api/` in an OAuth response or in the store is rejected.

Following the [REST 3.0 rules](https://apidocs.bitrix24.com/api-reference/rest-v3.html), the client sends a POST with `Content-Type: application/json` to `…/rest/api/{method}` without `.json`. The session itself adds the `auth` field to the JSON. A manually passed `auth` causes `Error::Params` before sending.

With `typed`, [CRM and task methods](typed-0.1.md) are available. [Getting a deal](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-get-rest-v3.html) reads `result.item`, the [list](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-list-rest-v3.html) reads one page of `result.items`. Set the sort priority with the key order in `Order` and the page through `Pagination`. A v3 client rejects typed v1 methods, `pages`, `scan`, batch v1 and multipart before any HTTP request. For a batch, use `call_batch_v3` with `BatchV3`: the body is an array of commands, so the token is passed in the `Authorization: Bearer` header and not in the `auth` field.

On HTTP 401 with `expired_token` and an available attempt, the client can refresh the tokens once per call. Both clients check the same installation, user and v1 endpoint. If the store temporarily could not write the new pair, both clients return `OAuthError::Storage`. After the store recovers, call `session.retry_save().await?` on a saved clone of the session. It retries the write without a new token exchange. Between processes, the application coordinates the refresh.

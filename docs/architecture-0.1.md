# Bitrix24 Rust SDK 0.1. Architecture

[Method catalog](typed-0.1.md) · [Checks](../CONTRIBUTING.md)

**The goal of version 0.1.0** is to give developers of server integrations one asynchronous client for webhooks and applications. The first scenario exports a stable CRM selection without gaps and keeps the results of a partially executed batch. The second installs an application, verifies incoming events and survives the rotation of an OAuth token pair.

See the [crate exports](../src/lib.rs), the [webhook check scenarios](acceptance.md) and the [application acceptance](app-acceptance.md).

Currencies, localizations and product rows are available through REST v1. The base currency applies to the whole portal. Use a separate test environment to check changes. Before a full replacement of product rows, check the owner and the current list. The contracts are in the [catalog](typed-0.1.md).

## 1. Scope of the first version

| Capability | Webhook v1 | OAuth v1 application | Webhook or OAuth v3 |
| --- | --- | --- | --- |
| Single JSON call, decoding of the result and errors | Yes | Yes | Yes |
| Named commands, references, partial errors, batch splitting | Yes | Yes | Rejected before the request |
| [`call_batch_v3`](batch-v3-probe.md), up to 50 commands read by position | Rejected before the request | Rejected before the request | Yes |
| [`pages`, `pages_with_cursor`, `take_with_page_limit`, `scan`](pager-batch.md) | Yes | Yes | One page through `ListParams` or `call` |
| Multipart files with a size limit | Yes | Yes | Rejected before the request |
| [Typed methods](typed-0.1.md) | Users, departments, CRM, application info | The same groups. With `oauth`, also event subscriptions, options and placements | CRM and tasks |
| Application install, opening, update, uninstall | — | Yes | — |

For v3, the SDK supports single methods with a parameter object and a batch. v3 lists use their own pagination. The official documentation shows a v3 batch with an array at the root of the request, while the local Go test `TestV3BatchThroughCall` uses an object of named commands. [In RU, both formats kept the order for reads](batch-v3-probe.md#ru). For a failing request, the portal returned no separate results. The SDK sends the array through a separate interface, `BatchV3` and `call_batch_v3`. `call("batch", …)` on a v3 client is rejected. [OAuth v3](oauth-v3.md) passed local checks and a [live read in RU](acceptance.md#oauth-v3-ru). In Global, a read and a v3 batch succeeded over OAuth on December 20, 2026. Automatic v3 pagination and `Idempotency-Key` are deferred until separate acceptance testing. The retry-safety flag in the SDK does not create an idempotency key on the server. Source: [REST 3.0 overview](https://apidocs.bitrix24.com/api-reference/rest-v3.html).

**Deferred.** WASM, method catalog generation, ready-made token stores, web framework integrations, a distributed rate limiter and streaming of large files. The [synchronous client](blocking.md) is available with the `blocking` feature.

### Typed REST methods

The reference points for the [comparison with the Go SDK](go-parity.md) are `main` at `cc2c420` and the snapshot of PR #25 at `235c4a7` with the packages `user`, `crm`, `tasks`, `restv3`. In Rust, the `typed` Cargo feature exposes method groups that borrow `&Client`. With `oauth` enabled, the groups for events, options and placements are also available. Each group selects the REST method name, checks the version, serializes the parameters and extracts the expected result. The transport, session and attempt budget are shared. New or rare operations are available through `call` and `call_json` regardless of `typed`.

| Group | Methods | Details |
| --- | --- | --- |
| `client.user()` · v1 | `profile`, `current`, `get`, `search`, `fields`, `admin` | `GetResult` keeps users, `next` and `total`. An empty profile array gives `None` |
| `client.department()` · v1 | `get`, `fields`, `add`, `update`, `delete` | [Department directory](typed-directory.md) |
| `client.items()` · v1 | `get`, `list`, `fields`, `add`, `update`, `delete` | [CRM items](typed-items.md) by `EntityTypeId`, including smart processes |
| `client.crm_types()` · v1 | `get`, `get_by_entity_type_id`, `list`, `fields`, `add`, `update`, `delete` | [Smart process settings](typed-crm-types.md). The settings ID and the item type are passed separately |
| `client.categories()` · v1 | `get`, `list`, `fields`, `add`, `update`, `delete` | [CRM categories (pipelines)](typed-categories.md), including the zero ID of the general category |
| `client.templates()` · v1 | `get`, `list`, `fields`, `add`, `update`, `delete` | [Templates](typed-templates.md). Separate add and update variants through multipart use the same REST methods |
| `client.numerators()` · v1 | `get`, `list`, `add`, `update`, `delete` | [Numerators](typed-numerators.md). The offset of the next page is calculated from the size of the current page |
| `client.statuses()` · v1 | `get`, `list`, `fields`, `entity_types`, `entity_items`, `add`, `update`, `delete` | [CRM dictionaries](typed-statuses.md). The status code and the record ID are passed separately |
| `client.bank_details()` · v1 | `fields`, `get`, `list`, `add`, `update`, `delete` | [Bank details](typed-bank-details.md). Own ID and a link to the parent requisite |
| `client.addresses()` · v1 | `fields`, `types`, `list`, `add`, `update`, `delete` | [Addresses](typed-addresses.md). To read by a composite key, use the list with a filter |
| `client.requisites()` · v1 | `fields`, `get`, `list`, `add`, `update`, `delete` | [CRM requisites](typed-requisites.md), including user fields |
| `client.requisite_links()` · v1 | `fields`, `get`, `list`, `register`, `unregister` | [Requisite links](typed-requisite-links.md). For deals, see also `selection()` in v3 |
| `client.requisite_presets()` · v1 | `fields`, `get`, `list`, `countries`, `add`, `update`, `delete` | [Requisite presets and countries](typed-requisite-presets-v1.md) |
| `client.preset_fields()` · v1 | `fields`, `available_to_add`, `get`, `list`, `add`, `update`, `delete` | [Preset fields](typed-preset-fields.md). The field key includes the preset ID |
| `client.requisite_userfields()` · v1 | `get`, `list`, `add`, `update`, `delete` | [Definitions of requisite user fields](typed-requisite-userfields.md) |
| `client.currencies()` · v1 | `fields`, `get`, `list`, `add`, `update`, `delete`, `base_get`, `base_set` | [CRM currencies](typed-currencies.md) |
| `client.currency_localizations()` · v1 | `fields`, `get`, `set`, `delete` | [Currency localizations](typed-currency-localizations.md) |
| `client.product_rows()` · v1 | `fields`, `get`, `list`, `get_available_for_payment`, `add`, `update`, `delete`, `set` | [CRM product rows](typed-product-rows.md). `set` replaces all rows of the owner |
| `client.application()` · v1 | `info`, `scopes`, `method`, `feature` | [Application and portal info](typed-app.md), webhook or OAuth |
| `client.crm().addresses(owner)` · v3 | `get`, `list`, `add`, `update`, `delete` | [Direct addresses](typed-owner-addresses.md) of a company and a contact. The owner type determines the route |
| `client.crm().lead_addresses()` · v3 | `get`, `set`, `delete` | [The lead address](typed-lead-addresses.md) is identified by the lead ID |
| `client.crm().address_list(…)` · v3 | `crm.address.list` | [General address list](typed-lead-addresses.md), one page per call |
| `client.crm().registration()` · v3 | [Search and registration by INN](typed-registration.md) | The INN is kept as a string. An error after the company is created is handled separately |
| `client.crm().requisite_directory()` · v3 | [General requisite list and bank details by owner](typed-requisite-directory.md) | For `crm.requisite.list` in v1, use `client.requisites().list` |
| `client.crm().selection()` · v3 | [Requisite selection in a deal](typed-requisite-selection.md) | Separate operations for the client and the seller. Clearing sends a zero ID |
| `client.crm().requisites(owner)` · v3 | Reading [presets](typed-requisite-presets.md) and CRUD for three groups | [Requisites](typed-owner-requisites.md), [bank details](typed-bank-requisites.md) and [addresses](typed-requisite-addresses.md) for a company or a contact |
| `client.events()` · v1 OAuth | `available`, `get`, `bind`, `unbind`, `test` | [Subscriptions](typed-events.md). Confirming delivery requires an incoming event |
| `client.options()` · v1 OAuth | `app_get`, `app_set`, `user_get`, `user_set` | [Application and user options](typed-app.md#application-and-user-options) |
| `client.placements()` · v1 OAuth | `list`, `get`, `bind`, `unbind` | [Placements](typed-app.md#placements) |
| `client.crm()` · v3 | `get`, `list`, `add`, `update`, `delete` for deals, contacts, companies and [leads](typed-leads.md) | Creation returns a positive `Id`. [Update and delete](typed-crm-writes.md) read `result.result` |
| `client.tasks()` · v3 | `get`, `list`, `add`, `update`, `delete`, five [result methods](typed-task-actions.md) | Creating a task and writing a result read `result.item`. Task update and delete read `result.result`, including `false` |

The URL determines the version. A call on an unsuitable client gives `V1Unsupported` or `V3Unsupported` before any HTTP request. There is no automatic switching between versions. Reads use `CallOptions::idempotent()`. Writes keep the default retry policy.

- Input and output are separate. `Option<T>` lets you send false and zero or omit a field. Support for user fields and JSON `null` in `extra` depends on the method. For example, [REST v1 addresses](typed-addresses.md) reject both. A typed field takes precedence. The original record stays in `raw` and can contain personal data.
- The common `typed::restv3` types describe field selection, filter, sorting and pagination. A list returns one page of `result.items`. The key order in `Order` sets the priority, so the SDK serializes the parameters directly into bytes. A duplicate key is rejected. A test checks the key sequence in the received HTTP body.
- Adding a method requires parameter and result types, a request example, response shape tests, version and retry checks and an entry in the [catalog](typed-0.1.md). The generic call remains available where coverage is incomplete.

## 2. Crate structure

One package, one version and one HTTP client per authorization context. Clones of `Client` share the pool and state through `Arc<Inner>`. The state of an active pagination and its row buffer belong to a specific `Pager`. Clients of different portals and users do not share token state.

| Component | Public surface | What it does internally |
| --- | --- | --- |
| `lib.rs`, `client.rs` | `Client`, `ClientBuilder`, `CallOptions`, `Retry` | Selects the endpoint and authorization mode, creates the call plan |
| `endpoint.rs`, `request.rs` | Hidden | Validate the URL and method, normalize parameters, describe a body that can be rebuilt |
| `execute.rs`, `transport.rs` | Hidden | The first manages attempts and token refresh. The second makes one HTTP attempt through reqwest with rustls |
| `response.rs`, `error.rs`, `id.rs` | `CallResult`, `Error`, `ApiError`, `Id`, `unwrap_key`, `is_empty` | Decode the envelope and metadata, keep the original result value |
| `batch.rs`, `phpq.rs` | `Batch`, `BatchChunk`, `CmdId`, `CmdState`, `result_ref`, `BatchResult` | Validate the reference graph, encode commands and match responses. The PHP codec is internal |
| `batch_v3.rs` | `BatchV3`, `BatchV3Slot`, `BatchV3Result`, `Client::call_batch_v3` | Sends an array of commands once, without retries, and matches results by position |
| `pager.rs`, `multifield.rs` | `Pager`, `ScanOptions`, `Multifield` | Offset and ID strategies, a buffer, constructors for PHONE and EMAIL rows |
| `multipart.rs` | `Upload`, `Client::call_multipart` | Builds a limited set of fields and files again for each allowed attempt |
| [`typed/`](../src/typed/mod.rs) | A module for each method group, such as `user`, `crm` and `tasks`, and the common `restv3` types | Check the contract of a specific REST method |
| `oauth/` | `oauth::Client`, `TokenSet`, `TokenStore`, `Session` | Exchanges the code, refreshes tokens and coordinates their persistence |
| `app/` | `AppRequest`, `AppEvent`, `Verifier`, `Verified<T>` | Parses incoming data, checks which installation it belongs to and returns a verified context |
| `blocking.rs` | `blocking::Client` | Wraps the asynchronous client and owns a Tokio runtime |
| `testing.rs` | `testing::Portal`, `Reply`, `Call` | Runs a [local portal](test-portal.md) for tests with prepared responses |

### Dependencies and build

- The default build without additional Cargo features includes webhooks, JSON, batch, both pagination modes and multifields. The core uses Tokio, reqwest, rustls, http, serde, serde_json, url and thiserror. An external project can connect the [local portal](test-portal.md) through `test-support`. `wiremock` then becomes a dependency of the library.
- In [Cargo.toml](../Cargo.toml), `oauth` adds sessions, `app` includes `oauth` and event verification, `multipart` includes `reqwest/multipart` and `base64`. `typed` includes `base64`. `blocking` enables more Tokio features and adds no dependencies. [CI](../.github/workflows/ci.yml) checks 26 library configurations without dev dependencies: 24 combinations of authorization, files, typed methods and the synchronous client, a separate `test-support` and all features together.
- Rust edition 2021, minimum compiler version 1.88 for the locked dependencies. MSRV and stable are checked on Linux, stable also on macOS and Windows.
- The package is published on [crates.io](https://crates.io/crates/bitrix24) as `bitrix24`. The import name is the same.

### Call flow

```mermaid
flowchart TD
    U["Integration code"] --> C["Client.call / call_opts"]
    U --> T["typed: user / department / items / crm / tasks"] --> C
    C --> P["Input validation and request plan"]
    B["Batch / Pager / Upload"] --> P
    P --> E["Executor and attempt budget"]
    E --> A["Authorization snapshot"]
    A --> H["Body assembly and one HTTP attempt"]
    H --> D["Parsing of status, headers and envelope"]
    D --> R["Result or error"]
    D -->|allowed retry| E
    D -->|expired_token| S["Shared OAuth session"]
    S -->|pair saved| E
    S -->|error| R
```

`Batch` and `Pager` use the internal executor of the client. The plan stores the method, body type, parameters without authorization and the retry policy. The batch codec keeps the command order when it adds `auth`. The token snapshot is taken again before each send. Independent requests do not hold a shared lock during network I/O. Code exchange, refresh and application verification requests go through a dedicated authorization transport without recursive REST retries.

## 3. Client contract

The main path of the spike is kept. The example compiles with the current interface.

```rust
use bitrix24::{Client, Id};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Profile {
    #[serde(rename = "ID")]
    id: Id,
}

async fn current_user(client: &Client) -> bitrix24::Result<Id> {
    let profile: Profile = client.call_json("user.current", &json!({})).await?;
    Ok(profile.id)
}
```

| Operation | Version 0.1 contract |
| --- | --- |
| `Client::new(url)`, `Client::builder(url)` | Webhook. The URL is parsed once by path segments. v1 gets a single `.json` suffix, v3 takes the name without a suffix |
| `Client::from_session_v3(session)` | The OAuth v3 client uses the same session and keeps the v1 endpoint in the store |
| `Client::from_session(session)` | OAuth v1 constructor. The endpoint is bound to the session. A user-supplied top-level `auth` parameter is forbidden |
| `call`, `call_opts` | `Serialize` → `Result<CallResult>`. An object is passed as is, `()` and `null` become `{}`. An array and a scalar are rejected |
| [`lookup`](result-helpers.md), `CallResult::path` | Reading by path without copying the value, check for ambiguous keys |
| `call_json`, `CallResult::decode<T>` | Decode only `result`. For lists, `next`, `total`, `time` stay accessible through `call` |
| `call_batch`, `call_batch_chunked` | `Result<BatchResult>`. On partial success, the original order and the result of each command are available |
| `pages`, `scan` | Return `Result<Pager>`. `next_page()`, `take(n)` and `take_with_page_limit(n, max_pages)` are available. `pages_with_cursor` sets the offset name |

**Identifiers and responses.** `Id` accepts a JSON integer or a decimal string within `u64`. There is no conversion through `f64` and no rounding. The result is stored as `Box<RawValue>`. An explicit `result: null` is allowed. The absence of both a result and a recognizable error gives a protocol error. A non-empty error block without a code never becomes a success. If a corrupted cursor is present, the SDK returns an error with the field name. The contents of CRM fields, including formatted COMMENTS, are not rewritten.

**Errors.** `Error` stays extensible, with the categories of parameters, transport, REST, decoding and partial execution. Protocol, authorization, token persistence and application verification errors are added. `ApiError` keeps the HTTP status, original code, description, validation details and `Retry-After`, if present. The code can be empty. In both v1 and v3, the JSON determines the error shape. For a group write, the SDK returns the confirmed results and separately marks commands with an unknown outcome.

`Client::with_call_timeout` sets the [call deadline](call-timeout.md), and `Pager::with_page_timeout` is available for a single page. Each batch chunk gets its own deadline.

**Transport.** HTTPS is required for the portal and OAuth. For tests with a local server, `ClientBuilder::allow_http_loopback` permits plain HTTP on loopback addresses only. The REST base URL contains no query, fragment or userinfo. The method name is one path segment. The proxy, root certificates and pool are configured with `ClientBuilder` methods, and reqwest types are not part of the public API. In 0.1 the `http_builder` method did this, in 0.2 it was removed. When it is built, the client disables redirects and applies the SDK timeouts. The defaults are 10 s to connect and 90 s per REST attempt, both configurable. The caller sets the total deadline of the operation. Interrupting a request does not cancel a write that has already started on the portal.

## 4. Retries and limits

There is one budget for all REST attempts of one request, including the retry after an authorization refresh. By default, up to four sends including the first attempt, with delays of 1, 2, 4 s for temporary errors. For pagination the budget applies to a page, for a v1 batch to one chunk. A v3 batch is an exception: it is [sent once](batch-v3-probe.md) and never resent. After `expired_token` the session refreshes the pair, but the call still returns the error. The `Retry-After` value is not shortened to fit a local limit. When the wait is longer than allowed, the SDK returns an error with a hint for the calling code.

| Situation | Executor decision |
| --- | --- |
| Top-level `QUERY_LIMIT_EXCEEDED` | Retry within the budget, including writes. The refusal of an individual command stays in the batch result |
| `OPERATION_TIME_LIMIT`, v3 `RATELIMITEXCEPTION`, SQL `QUERYTIMELIMITEXCEPTION` | Return the cause and, if the response provides one, the delay. The application decides when to resume the method |
| Transport failure or 5xx without a code | Retry only with an explicit `CallOptions::idempotent()`. The read helpers set it for lists. A regular write, multipart and batch are not retried by default |
| Top-level `401 expired_token` with OAuth | If an attempt is available, request a valid pair once and rebuild the body. If the token expires again, return an error |
| Command, permission, response structure or data error | Keep the execution details and return a result or an error without a new request |

A specific API code takes precedence. The proposed timeouts and budget are SDK policy. The server limits are described in the [limits documentation](https://apidocs.bitrix24.com/limits.html).

## 5. Batches, pagination and files

**Batch v1.** Before the first send, the SDK validates and encodes all commands, including the last chunk. It splits them by 50 in the original order. Fully numeric command names are forbidden because PHP can return a positional array. `$result[id][…]` markers must refer to an earlier command of the same chunk. References require `halt=true`, so that a dependent write with an unresolved value is not sent after an error. A forward reference, a missing ID or a reference across a batch boundary is rejected before any HTTP request. This rule checks the command order but does not guarantee that the field is present in the response. The command list sets the order, and sorting of JSON keys does not affect it. Nested values are encoded once. For PHP brackets, the SDK keeps the distinction between `false` → `0`, `null` → an empty value and an empty container → no key.

The result distinguishes five states. The order and IDs of commands are kept for the whole original plan.

| State | When it is used |
| --- | --- |
| `Success` | A result was received, including an explicit null |
| `Failed` | The portal reported an error for this command |
| `Skipped` | A command in a sent chunk after an error with `halt=true` |
| `Unknown` | The request may have run, there is no confirmation |
| `NotSent` | The chunk had not been sent yet when execution stopped |

`halt` also stops the following chunks. Sections accept an object and an empty array. An unexplained missing result or any other section shape gives a protocol error with the available confirmed responses. `Error::Chunked` carries the zero-based chunk index, its cause and the partial result. If a response is lost, the application reconciles the state of the data before a retry. The partial result is available if execution returned an error, including on an internal HTTP timeout. If the future is cancelled from outside, there is no return value. For long jobs with checkpoints, save the result of each chunk separately after validating the whole plan through `Batch::prepare()`. It returns a validated plan with an ordered set of chunks for sequential execution. The SDK does not promise a rollback of executed commands. [Batch v1 protocol](https://apidocs.bitrix24.com/settings/how-to-call-rest-api/batch.html).

**v1 pagination.** `pages` respects the initial `start` and uses `next`. Zero is allowed as a start. A repeated zero after a request with zero means no progress. The absence of `next` marks the end. A repeat, a step back or an empty page with a continuation gives an error. The page is checked before the cursor and buffer change. After a `take` error, the rows read earlier are available for the next attempt. `take(0)` does not access the network.

`scan` supports lists with a unique numeric ID. The first release fixes the `crm.deal.list` profile and explicit settings for the path to the rows, the ID field name and the sort/filter key. It uses `start=-1` and the pairs `ASC / >ID` or `DESC / <ID`. The letter case of top-level `filter`, `order`, `start` is ignored, while duplicates and conflicts with the sorting or the filter bound are rejected. In batch v1, `serde_json` with `preserve_order` keeps the key order. The SDK requires a strict ID order and finishes on an empty page. The scan does not guarantee a snapshot of the database under concurrent changes.

**CRM and files.** `Multifield::add/set/delete` serializes one row. Update and delete require the row ID, delete sends `DELETE=Y`. Multipart needs a field name, a file name, bytes and a limit on the total size that is checked before sending. The default limit is 16 MiB for the sum of text values and file contents without MIME framing. It is changed through `Upload::limit`. On an OAuth refresh, the form is created again from the same bytes. Methods with base64 in JSON are called through the regular `call`. For [CRM templates](typed-templates.md), use `TemplateFile::from_bytes` in JSON or `Upload::base64_file` in multipart. The limit includes the name and the size after encoding.

## 6. OAuth and applications

### Session and rotation

1. The application creates a one-time `state`, checks it in the callback and calls `oauth::Client::exchange_code`. The client secret is available only to the authorization transport. Trusted application configuration selects the region.
2. `TokenSet` stores the full pair, the lifetime, the confirmed endpoint and the identifiers. The storage key includes `client_id`, `member_id`, `user_id` and the identifier of an independent grant if the user has several sessions. A separate installation key for events consists of `client_id` and `member_id`.
3. `TokenStore: Send + Sync` provides asynchronous loading and conditional saving of the **entire** pair by version. The store is passed as `Arc<dyn TokenStore>`, and its methods return `Pin<Box<dyn Future<Output = Result<T, StoreError>> + Send + 'a>>`. The refresh task owns a clone of the Arc and the request data, so it satisfies `Send + 'static`. The calling application implements the store. An in-memory implementation is enough for examples. `Session` connects the store, the trusted configuration and the current token generation. `TokenStore::before_refresh` is called before an automatic refresh or `Session::refresh_now()`. By default it does nothing. The acceptance example saves a mark that the exchange has started, clears it together with writing the new pair and blocks reuse of the previous pair after an interruption.
4. When the token expires, one request initiates the refresh for its generation. The others wait for the same result. A late response of an old generation uses the pair that has already been refreshed. The pair is rotated in a shared Tokio task, which is not cancelled when the first waiter leaves. A separate mutex serializes only the refresh tasks. The state read lock is released before the network operation and the store access.
5. Before publishing a new pair, the SDK checks the installation and the user and saves the pair. On a version conflict, it rereads the confirmed state. On a write error, it holds the received pair for another save, blocks new calls with the outdated pair and returns an error. Retrying the save through `Session::retry_save()` does not make another exchange. If the process ended before the save or the exchange response was lost, the application restores the session from the last confirmed version. If it cannot be restored, a new login is needed.

The guarantee of a single refresh applies to clones of one `Session` within a process. Between processes, the application serializes the exchange before contacting the server. A conditional write by itself protects only the store. Lifetimes and scenarios: [full OAuth](https://apidocs.bitrix24.com/settings/oauth/) and [pair refresh](https://apidocs.bitrix24.com/settings/oauth/auto-renewal.html).

### Incoming requests

`app` works with the query, Content-Type and body bytes and is not tied to a server framework. The default body limit is 1 MiB. For an application page, only `DOMAIN`, `PROTOCOL`, `LANG` and `APP_SID` are read from the query. Tokens are read only from the body. Events arrive as JSON or form-urlencoded with PHP brackets. Parsing returns unverified types. Only the verifying module can create `Verified<T>`.

| Source | What the SDK checks | What the application does after the check |
| --- | --- | --- |
| Page opening | `app.info` on the trusted authorization server, match of the application, portal, domain and, if present, the endpoint | Uses the confirmed context for the current user |
| `ONAPPINSTALL`, reinstall | The same check, including the match of `client_endpoint` | Saves the installation and a non-empty `application_token` |
| `ONAPPUPDATE` | Confirms that the new authorization context belongs to the same installation. If data is insufficient, rejects automatic replacement | Atomically replaces the event token after the check |
| Regular event, `ONAPPUNINSTALL` | Looks up the expected installation through the application, compares non-empty event tokens in constant time | Handles the event or deactivates the installation and the related sessions |

For the check through `app.info`, the regional addresses `oauth.bitrix24.tech` and `oauth.bitrix.info` are fixed, following the local Go SDK. The incoming `server_endpoint` can determine only the order. The second region is allowed only when the token is unknown. Support for each declared zone requires a check on a corresponding test application. Event matching is based on the [event handling rules](https://apidocs.bitrix24.com/api-reference/events/safe-event-handlers.html).

**Ambiguous response.** A contradiction between `result` and `error`, a repeated error code or a positional array instead of an envelope stops the call. In a batch, a corrupted cursor keeps the confirmed IDs in `partial`. A result after a `halt` stop turns the skipped commands of the sent chunk into `Unknown`.

**Diagnostics.** The standard `Debug`, `Display` and error chains show the method, attempt number, status and code when they are available. For a decoding error, the category, line and column remain. The webhook URL, OAuth parameters, form values, response bodies and nested data of a partial success are excluded. Detailed data is available through explicit read methods. The SDK keeps no request log and does not contact external telemetry services.

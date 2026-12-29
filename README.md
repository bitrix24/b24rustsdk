# Bitrix24 Rust SDK

[Русская версия](README.ru.md) · [Typed methods](docs/typed-0.1.md) · [Architecture](docs/architecture-0.1.md) · [CI](https://github.com/bitrix24/b24rustsdk/actions)

`bitrix24` is an asynchronous Rust client for Bitrix24 REST: webhook and OAuth calls to REST v1 and v3, typed methods, batches, pagination, server applications with events, and an optional synchronous client.

## Quick start

Use Rust 1.88 or later. Add the dependency from crates.io. To install the same release from Git, replace `version = "0.2.0"` with `git = "https://github.com/bitrix24/b24rustsdk", tag = "v0.2.0"`. Version 0.2 has breaking changes, see [migration from 0.1](CHANGELOG.md#migration-from-01).

```toml
[dependencies]
bitrix24 = { version = "0.2.0", features = ["typed"] }
tokio = { version = "1", features = ["macros", "rt-multi-thread"] }
```

```rust,no_run
use bitrix24::Client;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::var("B24_TEST_WEBHOOK_URL")?;
    let client = Client::new(&url)?;
    let user = client.user().current().await?;
    println!("User ID: {:?}", user.id);
    Ok(())
}
```

Supply a dedicated HTTPS v1 webhook with user permissions. Treat the entire URL as a secret. For a v3 webhook, construct a separate client with the URL issued for that version. The library rejects a typed call on the wrong REST version before sending it.

## Support in 0.2.0

The portal checks below were made on 0.1.0 or earlier builds. On December 23, 2026, webhook calls to REST v1 and v3, v1 batch, pagination and the new connection settings were also checked in RU on a 0.2.0 pre-release build. Other changes in 0.2.0 are covered by local tests.

| Scenario | Status |
| --- | --- |
| REST v1 and v3 calls with a webhook, v1 batch and pagination | Supported, checked on a RU test portal |
| REST v3 batch, `call_batch_v3` | Supported, checked in RU with a webhook and OAuth. The portal does not roll back a failed batch: commands before the failing one may have run, so the SDK marks every command `Unknown` and never resends the batch |
| OAuth for server applications: code exchange, token refresh, restart with a stored session | Supported, checked in RU and Global |
| Application install, page verification and event delivery | Supported, checked in RU and Global. Live delivery checked with `ONAPPTEST` |
| `ONAPPUNINSTALL` handling | Supported. Live delivery [checked in RU](docs/acceptance.md#oauth-ru) with a test version of a Market application. In Global, only registration was checked |
| `ONAPPUPDATE` handling | Supported, covered by local tests. Registration checked in RU and Global. Live delivery and token rotation have not been checked |
| [Application info, settings and placements](docs/typed-app.md) | Supported, checked in RU: `app.info` with a webhook and OAuth; `scope` and `method.get` with a webhook; `app.option`, `user.option` and `placement.*` with OAuth |
| Global (bitrix24.com) portals | Supported by the same code paths. Checked live on 20 December 2026: application install and page, OAuth, `ONAPPTEST` delivery, REST v3 calls and batch, settings and placements. Webhook scenarios were checked in RU only |
| DOCX templates from file bytes, `TemplateFile::from_bytes` | Supported, checked in RU. The SDK encodes the file as base64, the only form the portal accepts |
| [Synchronous client](docs/blocking.md), `blocking` feature | Supported, checked in RU with a webhook |

## Choose features

| Cargo feature | Available API |
| --- | --- |
| Default | `call`, `call_json`, REST v1 and v3 webhook requests, v1 batch, [REST v3 batch](docs/batch-v3-probe.md), offset and ID pagination, CRM multifields |
| `typed` | 203 REST operations for v1 [application info and feature checks](docs/typed-app.md), users, departments, CRM items, [product rows](docs/typed-product-rows.md), [currencies](docs/typed-currencies.md), [localizations](docs/typed-currency-localizations.md), requisites, [user fields](docs/typed-requisite-userfields.md), [links](docs/typed-requisite-links.md), [presets](docs/typed-requisite-presets-v1.md), [preset fields](docs/typed-preset-fields.md), [bank details](docs/typed-bank-details.md), [addresses](docs/typed-addresses.md), smart process settings, categories, statuses, document templates and numerators, plus v3 CRM (including requisite presets, bank details, [company and contact addresses](docs/typed-owner-addresses.md), [lead addresses and directory](docs/typed-lead-addresses.md), registration by INN and deal requisite selection) and tasks. [Full catalog](docs/typed-0.1.md) · [RU checks](docs/acceptance.md#crm-ru-wave7) · [Go SDK comparison](docs/go-parity.md) |
| `typed` + `oauth` | Thirteen more methods for v1 application sessions: [events](docs/typed-events.md), [application and user settings, placements](docs/typed-app.md), 216 in total |
| `oauth` | Server-side authorization and [shared v1 and v3 sessions](docs/oauth-v3.md). [A live v3 read passed in RU](docs/acceptance.md#oauth-v3-ru). Implement `TokenStore` for your application |
| `app` | Includes `oauth`. Parse and verify application pages, events and lifecycle callbacks |
| `test-support` | [Local test portal](docs/test-portal.md) with queued JSON responses and request history for downstream tests |
| `blocking` | [Synchronous client](docs/blocking.md) with its own runtime. Runs any typed method through `run` |
| `multipart` | Buffered v1 uploads including [DOCX templates](docs/recipes.md) with a configurable payload limit, 16 MiB by default |

See [named cursors, bounded reads and positional batch IDs](docs/pager-batch.md) and [JSON paths](docs/result-helpers.md).

Keep a client per authorization context. Clones share the connection pool. Use [with_call_timeout](docs/call-timeout.md) to limit the time spent across attempts and retries. For a lost response to a write, reconcile it with the portal before retrying. For batch errors, check `Error::Chunked.partial` and each `CmdState`. Response fields, raw payloads and tokens can contain personal or confidential data.

See the [OAuth and event acceptance guide](docs/app-acceptance.md) and [RU results](docs/acceptance.md#oauth-ru). Exchange, rotation, restarts and event delivery passed.

## Development

See [examples](docs/recipes.md), [contribution checks](CONTRIBUTING.md), [change log](CHANGELOG.md), [portal checks](docs/acceptance.md) and [handling sensitive data](SECURITY.md). The normal test suite uses local HTTP fixtures. The [live examples](docs/acceptance.md) can write to a portal. CI runs offline scenarios only.

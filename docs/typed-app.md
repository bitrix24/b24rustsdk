# Application, options and placements in REST v1

In addition to [event subscriptions](typed-events.md), a server application needs information about itself and the portal, a store for options and placement registration. These methods work only in REST v1. On a REST v3 client, each call returns `Error::V3Unsupported` with the method name before parameter validation and before any HTTP request.

| Service | SDK method | REST method | Authorization | Result |
| --- | --- | --- | --- | --- |
| `client.application()` | `info()` | [app.info](https://apidocs.bitrix24.com/api-reference/common/system/app-info.html) | webhook or OAuth | `AppInfo` |
| | `scopes(full)` | [scope](https://apidocs.bitrix24.com/api-reference/common/system/scope.html) | webhook or OAuth | `Vec<String>` |
| | `method(name)` | [method.get](https://apidocs.bitrix24.com/api-reference/common/system/method-get.html) | webhook or OAuth | `MethodInfo` |
| | `feature(code)` | [feature.get](https://apidocs.bitrix24.com/api-reference/common/system/feature-get.html) | webhook or OAuth | `bool` |
| `client.options()` | `app_get(key)`, `app_set(&options)` | [app.option.get](https://apidocs.bitrix24.com/api-reference/common/settings/app-option-get.html), [app.option.set](https://apidocs.bitrix24.com/api-reference/common/settings/app-option-set.html) | OAuth only; writes by an administrator only | `Options`, `()` |
| | `user_get(key)`, `user_set(&options)` | [user.option.get](https://apidocs.bitrix24.com/api-reference/common/settings/user-option-get.html), [user.option.set](https://apidocs.bitrix24.com/api-reference/common/settings/user-option-set.html) | OAuth only | `Options`, `()` |
| `client.placements()` | `list(&params)`, `get()` | [placement.list](https://apidocs.bitrix24.com/api-reference/widgets/placement-list.html), [placement.get](https://apidocs.bitrix24.com/api-reference/widgets/placement-get.html) | OAuth only | `Vec<String>`, `Vec<Binding>` |
| | `bind(&params)`, `unbind(&params)` | [placement.bind](https://apidocs.bitrix24.com/api-reference/widgets/placement-bind.html), [placement.unbind](https://apidocs.bitrix24.com/api-reference/widgets/placement-unbind.html) | OAuth only | `()`, `u64` |

`client.application()` is available with the `typed` feature. The `options()` and `placements()` services also require `oauth` and a client created from an OAuth session: on a webhook they return `Error::Params` with the method name before any HTTP request. Reads are retried after ambiguous failures, like other SDK reads. Writes follow the write policy: after a 502 response or a dropped connection, the SDK does not retry the request.

## Application and portal info

```no_run
use bitrix24::{Client, Result};

async fn inspect(client: &Client) -> Result<()> {
    let app = client.application();
    let info = app.info().await?;
    println!("{:?} {:?}", info.code, info.license);
    let granted = app.scopes(false).await?;
    let crm = app.method("crm.item.list").await?;
    let connectors = app.feature("rest_auth_connector").await?;
    println!("{} {} {connectors}", granted.len(), crm.available);
    Ok(())
}
```

For an application, `AppInfo` contains `id`, `code`, `version`, `status`, `installed`, `payment_expired`, `days`, `language_id` and the license fields. A webhook receives only `scope` and `license`, the other fields are `None`. The `installed` and `payment_expired` flags are read from a JSON boolean, from `"Y"`/`"N"` and from `1`/`0` as a number or a string. `days` has the type `Days(i64)`: after the subscription expires, the portal sends a negative number. The SDK accepts an integer as a number or a string, and a decimal without a fractional part, such as `12.0`. A fractional value such as `1.5` causes an error. `id` and `version` accept a number and a numeric string. The original JSON is kept in `raw`.

`scopes(true)` sends `full: true` and returns all scopes of the portal, `scopes(false)` returns only those granted to the current authorization. `method(name)` sends `name` and requires both flags, `isExisting` and `isAvailable`, in the response. A missing flag or a non-existent method with `isAvailable: true` gives `Error::Protocol`. `feature(code)` sends `CODE` and accepts only a `value` of `Y` or `N`. An empty method name or feature code gives `Error::Params` before any HTTP request.

## Application and user options

`app.option.*` stores values at the application level, `user.option.*` stores them separately for the current user. The `Options` type is `serde_json::Map<String, Value>`.

**Only a portal administrator can call `app.option.set`.** For other users, the portal responds with an `ACCESS_DENIED` error, and the SDK returns it with the code. Any user of the application can read application options and call `user.option.*`.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::options::Options;
use serde_json::json;

async fn remember(client: &Client) -> Result<Options> {
    let store = client.options();
    let mut options = Options::new();
    options.insert("sync_mode".into(), json!("daily"));
    store.app_set(&options).await?;
    store.app_get(Some("sync_mode")).await
}
```

Without a name, `app_get(None)` returns all options. An empty PHP array `[]` means an empty map, any other response type gives `Error::Protocol`. With a name, the SDK puts the value into a map under that name and returns `null` as an empty map. Values are passed without conversion. A write accepts a non-empty map with non-empty names and is confirmed only by the result `true`. Any other result gives `Error::Protocol`, even if the portal may have saved the values.

## Placements

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::placements::{BindParams, UnbindParams};

async fn tab(client: &Client) -> Result<u64> {
    let placements = client.placements();
    let mut params = BindParams::new("CRM_DEAL_DETAIL_TAB", "https://example.com/tab");
    params.title = Some("Calculation".into());
    placements.bind(&params).await?;
    let bound = placements.get().await?;
    println!("{}", bound.len());
    placements
        .unbind(&UnbindParams::handler("CRM_DEAL_DETAIL_TAB", "https://example.com/tab"))
        .await
}
```

`BindParams` is sent flat in uppercase: `PLACEMENT`, `HANDLER`, `TITLE`, `DESCRIPTION`, `GROUP_NAME`, `LANG_ALL`, `OPTIONS`, `USER_ID`. Empty optional fields are not sent. An empty placement code or URL gives `Error::Params` before any HTTP request. The portal rejects a repeated registration of the same handler, and the SDK returns its error with the code.

**`UnbindParams` without `handler` removes all of the application's handlers at this placement.** To remove one handler, use `UnbindParams::handler`. The result of `unbind` is `result.count`, a non-negative integer as a number or a numeric string. An array, string or number instead of an object with the counter, as well as a negative, fractional or non-numeric counter, gives `Error::Protocol`.

A `Binding` row from `placement.get` contains `placement`, `handler`, `user_id`, `title`, `description`, `group_name`, `options` and `lang_all`. Missing fields and `null` give `None`. `ListParams` for `placement.list` sends `SCOPE` and `FULL` only if they are set.

## What was checked on a portal

The contracts are based on the apidocs.bitrix24.ru documentation and checked by local tests on wiremock. The following also passed on test portals:

- in RU, `app.info` with a webhook and OAuth, and `scope` and `method.get` with a webhook;
- in Global, `app.info` over OAuth;
- in RU and Global over OAuth, writing one string to `app.option` and `user.option` and reading it back by name;
- in RU and Global over OAuth, `placement.list` with the `crm` scope, then binding `CRM_DEAL_DETAIL_TAB`, finding its code and handler in `placement.get` and unbinding it.

These checks did not cover `feature.get`, reading an option by a name that does not exist, option values other than strings, whether `placement.list` applies `SCOPE` and `FULL`, or the other fields of `placement.get`.

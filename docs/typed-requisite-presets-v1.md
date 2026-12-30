# CRM requisite presets in REST v1

Enable the Cargo feature `typed`. Use `client.requisite_presets()` with a REST v1 client and the `crm` scope. The types are in `bitrix24::typed::requisite_presets`. On a REST v3 client, all seven methods return `Error::V3Unsupported` before checking the parameters or sending a request.

In the official documentation, `fields`, `get` and `list` are marked as deprecated (`DEPRECATED`). To read the active presets of a company or contact, there are [REST v3 methods](typed-requisite-presets.md). The v1 version is needed for compatibility, including filtering and reading `ACTIVE` and `XML_ID`. Different methods describe the properties of the preset itself and configure [the set of its fields](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/index.html).

| SDK call | Official method and parameters | SDK result |
| --- | --- | --- |
| `fields()` | [crm.requisite.preset.fields](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/crm-requisite-preset-fields.html) without parameters | `Fields` with descriptions by field code |
| `get(id)` | [crm.requisite.preset.get](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/crm-requisite-preset-get.html) takes `id` | `Preset` with the requested ID |
| `list(&params)` | [crm.requisite.preset.list](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/crm-requisite-preset-list.html) takes `select`, `filter`, `order`, `start` | `ListResult` with `presets`, `next` and `total` |
| `countries()` | [crm.requisite.preset.countries](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/crm-requisite-preset-countries.html) without parameters | `Vec<Country>` in response order |
| `add(&fields)` | [crm.requisite.preset.add](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/crm-requisite-preset-add.html) takes `fields` | Positive `Id` of the new preset |
| `update(id, &fields)` | [crm.requisite.preset.update](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/crm-requisite-preset-update.html) takes `id` and `fields` | `bool`, including `false` |
| `delete(id)` | [crm.requisite.preset.delete](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/crm-requisite-preset-delete.html) takes `id` | `bool`, including `false` |

## Choose a country and read a page

Find the country by its two-letter code `CODE`. In `COUNTRY_ID`, pass the numeric `ID` from the portal's country dictionary (`countries()`). `TITLE` contains the localized country name. When creating a [requisite](typed-requisites.md), specify the ID of the selected preset in `PRESET_ID`.

The examples run on local HTTP responses with synthetic data.

```rust
use bitrix24::{Client, Error, Id};
use bitrix24::typed::requisite_presets::{ListParams, Order, Sort};
use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback().no_proxy().build()?;
# for (action, body) in [
#     ("countries", json!({"result":[{"ID":"1","CODE":"RU","TITLE":"Russia"}]})),
#     ("fields", json!({"result":{"COUNTRY_ID":{"type":"integer","isImmutable":true}}})),
#     ("list", json!({"result":[{"ID":"41","NAME":"Example"}],"total":1})),
#     ("get", json!({"result":{"ID":41,"COUNTRY_ID":"1","SORT":"0"}})),
# ] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.preset.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(body)).expect(1).mount(&server).await;
# }
let api = client.requisite_presets();
let fields = api.fields().await?;
assert_eq!(fields["COUNTRY_ID"].is_immutable, Some(true));
let country = api.countries().await?.into_iter()
    .find(|row| row.code.as_deref() == Some("RU"))
    .and_then(|row| row.id)
    .ok_or(Error::Protocol("country unavailable"))?;
let query = ListParams {
    select: Some(vec!["ID".into(), "NAME".into()]),
    filter: Some([("=COUNTRY_ID".into(), json!(country))].into_iter().collect()),
    order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
    start: Some(0),
};
let page = api.list(&query).await?;
if let Some(id) = page.presets.first().and_then(|row| row.id) {
    let preset = api.get(id).await?;
    assert_eq!(preset.country_id, Some(country));
}
# assert_eq!(page.presets[0].id, Some(Id(41)));
# assert_eq!((page.next, page.total), (None, Some(1)));
# Ok(())
# }
```

A page has up to 50 records. For the next request, pass the value of `page.next` in `start`. Stop at `None`. A missing `total` count is different from `Some(0)`. The filter accepts preset field codes with REST v1 operators. For `@ID` and `!@ID`, pass an array. The order of the elements in `Order` sets the sorting priority.

An empty or omitted `select` selects all fields. In this case, and also when `ID` or `*` is selected, each row must contain a positive ID. With another projection, the ID may be absent. Omitted optional fields and JSON `null` give `None`. An empty string in `DATE_MODIFY` is preserved. IDs and `SORT` are read from numbers and decimal strings. `Preset`, `Country` and `Field` have the original JSON in `raw`. Do not log it.

With an exact filter `ID` or `=ID`, the SDK compares each returned ID by its numeric value. The string `"041"` and the number `41` match. If the projection allows the ID to be absent, the SDK does not substitute it from the filter. The arrays `@ID` and `!@ID` accept numbers and decimal strings. An invalid element or a contradiction between two exact conditions causes `Error::Params` before any HTTP request.

## Create, update and delete a test preset

`PresetFields::new` sets the parent type `ENTITY_TYPE_ID = 8` (requisite). Creation also requires a positive `COUNTRY_ID` and a nonempty `NAME`. When updating, pass `NAME` again. The parent type and the country are immutable. Do not use the reserved prefix `#CRM_REQUISITE_PRESET_DEF_` for `XML_ID`.

```rust
use bitrix24::{Client, Id};
use bitrix24::typed::requisite_presets::{PresetFields, YesNo};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback().no_proxy().build()?;
# for (action, value) in [("add", "41"), ("update", "false"), ("delete", "true")] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.preset.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_raw(format!(r#"{{"result":{value}}}"#), "application/json")).expect(1).mount(&server).await;
# }
let api = client.requisite_presets();
let mut fields = PresetFields::new(Id(1), "Training preset");
fields.active = Some(YesNo::No);
fields.sort = Some(0);
let id = api.add(&fields).await?;
let change = PresetFields {
    name: Some("New name".into()),
    ..Default::default()
};
let changed = api.update(id, &change).await?;
let deleted = api.delete(id).await?;
# assert!(!changed && deleted);
# Ok(())
# }
```

Only documented writable fields are allowed in `extra`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. Invalid parameters cause `Error::Params` before any HTTP request. An invalid result shape or an ID mismatch in `get` gives `Error::Protocol`. The value `false` in a response to an update or deletion means that the action was not performed.

On a dropped connection, an attempt timeout or HTTP 502 without an API code, the client can retry only reads. Before manually retrying a write, check the state with `get` or `list`. On an explicit rejection before execution, for example `QUERY_LIMIT_EXCEEDED`, the general SDK retry policy applies.

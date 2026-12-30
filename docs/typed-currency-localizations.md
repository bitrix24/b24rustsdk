# CRM currency localizations in REST v1

Enable `typed` and call `client.currency_localizations()` on a REST v1 client with the `crm` scope. Writing requires permission to change CRM settings. A localization sets how an amount looks in one language. Changing the format does not change the exchange rate.

| Method | REST parameters | What the SDK returns from `result` |
| --- | --- | --- |
| [crm.currency.localizations.fields](https://apidocs.bitrix24.com/api-reference/crm/currency/localizations/crm-currency-localizations-fields.html) | `{}` | `Fields` with descriptions by field code, for example `DECIMALS` |
| [crm.currency.localizations.get](https://apidocs.bitrix24.com/api-reference/crm/currency/localizations/crm-currency-localizations-get.html) | `{"id":"CLF"}` | `Localizations` with `Localization` settings by language code |
| [crm.currency.localizations.set](https://apidocs.bitrix24.com/api-reference/crm/currency/localizations/crm-currency-localizations-set.html) | `{"id":"CLF","localizations":{"ru":{"FORMAT_STRING":"# CLF","DECIMALS":4}}}` | `bool` for the whole request |
| [crm.currency.localizations.delete](https://apidocs.bitrix24.com/api-reference/crm/currency/localizations/crm-currency-localizations-delete.html) | `{"id":"CLF","lids":["ru"]}` | `bool` for the whole request |

You can get the currency code `id` with [crm.currency.list](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-list.html). For [language identifiers](https://apidocs.bitrix24.com/api-reference/crm/data-types.html#lang-ids), use the codes of your Bitrix24. For example, `br` corresponds to Brazilian Portuguese.

## Add a language and check the format

In the example, a local server simulates adding a Russian localization, reading the result and deleting only that localization.

```rust
use std::collections::BTreeMap;
use bitrix24::Client;
use bitrix24::typed::currency_localizations::{
    DecimalPlaces, LocalizationFields, ThousandsVariant, YesNo,
};
# use serde_json::json;
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# let server = MockServer::start().await;
# for (action, result) in [
#     ("fields", json!({"DECIMALS":{"type":"int"}})),
#     ("set", json!(true)),
#     ("get", json!({"ru":{"DECIMALS":"4","FORMAT_STRING":"# CLF","HIDE_ZERO":"N"}})),
#     ("delete", json!(true)),
# ] {
#     Mock::given(path(format!("/rest/1/test/crm.currency.localizations.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
# let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
#     .allow_http_loopback().no_proxy().build()?;
let api = client.currency_localizations();
let fields = api.fields().await?;
assert_eq!(fields["DECIMALS"].field_type.as_deref(), Some("int"));

let ru = LocalizationFields {
    format_string: Some("# CLF".into()),
    dec_point: Some(",".into()),
    decimals: Some(4),
    thousands_variant: Some(ThousandsVariant::NonBreakingSpace),
    hide_zero: Some(YesNo::No),
    ..Default::default()
};
let changes = BTreeMap::from([("ru".into(), ru)]);
assert!(api.set("CLF", &changes).await?);

let rows = api.get("CLF").await?;
assert_eq!(rows["ru"].decimals, Some(DecimalPlaces(4)));
assert_eq!(rows["ru"].hide_zero, Some(YesNo::No));
assert!(api.delete("CLF", &["ru"]).await?);
# Ok(())
# }
```

## What is sent to the server

`set` adds a localization or updates an existing one. Only the fields that are set go into the request. Languages that are not in the map stay unchanged. For a new language, pass `FORMAT_STRING` with the `#` character in place of the amount. On update, you can change only the number of decimal places. The SDK does not read beforehand, so the server checks whether the localization exists.

The [description of localization fields](https://apidocs.bitrix24.com/api-reference/crm/data-types.html#crm_currency_localization) lists the digit grouping rules. A nonempty `THOUSANDS_VARIANT` takes precedence over `THOUSANDS_SEP`. To disable grouping, specify `Some(ThousandsVariant::None)`. For a custom separator, pass its HTML code, for example `&#8239;`, in `thousands_sep`. On add, specify `Some(ThousandsVariant::Custom)` to send an empty variant code. On update, leave `thousands_variant` equal to `None`.

`DECIMALS` sets the number of digits after the separator. The SDK sends an integer, including zero, and reads an integer or a string of digits into `DecimalPlaces(u64)`. On read, an omitted field and `null` give `None`. The original JSON of each localization and each field description is available in `raw`, including unknown fields. Do not log it. To write additional fields, use `extra` with `Box<serde_json::value::RawValue>` values. This way even a long decimal fraction is sent without rounding.

## Errors and retries

The client rejects REST v3 with `Error::V3Unsupported` before any HTTP request. A currency requires three Latin letters, a language requires two. The SDK does not check the codes against a fixed list. A language repeated on write (ignoring case), a template without `#`, an empty thousands separator string and an attempt to replace a known field through `extra` give `Error::Params`, and no part of the request is sent.

`set` and `delete` return `Ok(false)` if the server sent `false`. This happens when nothing changed, including with empty `localizations` or `lids`. The SDK sends these collections as `{}` and `[]`. An invalid result type, a repeated map key, or `result` and `error` present at the same time give `Error::Protocol`. For a REST error with an empty code, details are available in `ApiError.description`.

After HTTP 502 without a REST code, the client can retry `fields` and `get`. It does not retry `set` and `delete` when the outcome is unknown. An explicit `QUERY_LIMIT_EXCEEDED` rejection allows a retry within the configured number of attempts. If the outcome of a write is unknown, check the languages with `get` before a manual retry.

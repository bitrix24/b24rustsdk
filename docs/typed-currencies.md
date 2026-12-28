# CRM currencies in REST v1

Enable the Cargo feature `typed` and call `client.currencies()` on a REST v1 client. The types are available in `bitrix24::typed::currencies`. The `crm` scope is required. Reading requires access to at least one CRM object, writing requires permission to change CRM settings. On REST v3, all eight methods return `Error::V3Unsupported` with the method name before checking the parameters or sending an HTTP request.

| SDK method | REST method and parameters | Result inside `bitrix24::Result` |
| --- | --- | --- |
| `fields()` | [crm.currency.fields](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-fields.html) without parameters | `Fields` from `result`, descriptions by field name |
| `get(id)` | [crm.currency.get](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-get.html) takes `id` | `Currency` with the requested code |
| `list(&params)` | [crm.currency.list](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-list.html) takes an optional `order` | `ListResult` with the `currencies` array from `result` and the outer `total` |
| `add(&fields)` | [crm.currency.add](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-add.html) takes `fields` | `String` with the code of the created currency |
| `update(id, &fields)` | [crm.currency.update](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-update.html) takes **`ID`** and `fields` | `bool` |
| `delete(id)` | [crm.currency.delete](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-delete.html) takes `id` | `bool` |
| `base_get()` | [crm.currency.base.get](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-base-get.html) without parameters | `String` with the base currency code |
| `base_set(id)` | [crm.currency.base.set](https://apidocs.bitrix24.com/api-reference/crm/currency/crm-currency-base-set.html) takes `id` | `bool` |

## Read an exchange rate

A currency code consists of three Latin letters. The SDK sends the case as is, compares the codes in `get` and `add` responses case-insensitively and returns the spelling from the response. Bitrix24 determines the list of allowed currencies.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::currencies::{Currency, ListParams, ListResult, Order, Sort};

async fn base(client: &Client) -> Result<Currency> {
    let api = client.currencies();
    let code = api.base_get().await?;
    api.get(&code).await
}

async fn by_name(client: &Client) -> Result<ListResult> {
    let params = ListParams {
        order: Order(vec![Sort::asc("name")]),
    };
    client.currencies().list(&params).await
}
```

The `list` method returns all currencies in one request. Specify `sort`, `currency` or `name` to sort. The order of the keys is preserved, and Bitrix24 uses the first one. `ListParams::default()` omits `order`. The `total` count is taken from the response without recalculation. A missing count returns `None`, a zero count returns `Some(0)`.

Each row must contain the `CURRENCY` code. A repeated code, two base currencies and a zero number of units give `Error::Protocol`. For the other fields, a missing value and `null` give `None`. The number of units is represented by the `Count` type, the number of decimal places by `DecimalPlaces`, and the sorting index by `SortIndex`. These types read integers and their string form. Nested settings use the same types as the [separate localization service](typed-currency-localizations.md). Top-level fields describe the current language. In a `get` response, all languages are available in `lang`. The object `{}` and the empty array `[]` mean an empty localization map. A currency, a localization and a field description have `raw` with the original JSON, including unknown fields. Do not log it.

## Create a currency and change its rate

Specify the number of currency units in `AMOUNT_CNT` and their price in the base currency in `AMOUNT`. Both values must be greater than zero. `Rate` reads a JSON number or a string with a number in it. The SDK sends the rate as a JSON number without converting it to `f64` and keeps trailing zeros. For the [rate in Bitrix24](https://apidocs.bitrix24.com/api-reference/crm/data-types.html#crm_currency), the stated precision is four decimal places. For small values, you can increase the number of units.

```rust
use bitrix24::typed::currencies::Rate;

let rate = "12.3400".parse::<Rate>()?;
assert_eq!(rate.as_str(), "12.3400");
assert_eq!(serde_json::to_string(&rate)?, "12.3400");
# Ok::<(), Box<dyn std::error::Error>>(())
```

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::currencies::{AddFields, LocalizationFields, UpdateFields};

async fn create(client: &Client) -> Result<String> {
    let mut fields = AddFields::new("CNY", 1, "12.2251".parse()?);
    fields.lang.insert("ru".into(), LocalizationFields {
        full_name: Some("Юань".into()),
        decimals: Some(2),
        ..LocalizationFields::new("# CNY")
    });
    client.currencies().add(&fields).await
}

async fn change_rate(client: &Client) -> Result<bool> {
    let fields = UpdateFields {
        amount: Some("15.3400".parse()?),
        ..Default::default()
    };
    client.currencies().update("CNY", &fields).await
}
```

A [new localization](https://apidocs.bitrix24.com/api-reference/crm/data-types.html#crm_currency_localization) requires `FORMAT_STRING` with the `#` character in place of the amount. When a currency is created, the SDK checks the template of each supplied language. When updating an existing localization, you can pass only the changed settings. If the language is new, add the template on update too. Bitrix24 checks whether the language exists. To remove the thousands separator, use `ThousandsVariant::None`. For a custom separator on add, pass `ThousandsVariant::Custom` and the HTML code of the character in `thousands_sep`.

Bitrix24 ignores `BASE` on creation and update. The SDK rejects an empty change and a change of `BASE` alone. To change the base currency, use `base_set`. **After changing the base currency, you must update the rates of the other currencies.** There is no automatic recalculation. The base currency and the reporting currency cannot be deleted.

## Errors and retries

- `update`, `delete` and `base_set` return the boolean value from the response. `Ok(false)` does not confirm that the operation was performed. A number or a string instead of a boolean value causes a protocol error.
- An omitted or `null` result, a conflict between the result and an error, and a currency code mismatch in `add` or `get` cause `Error::Protocol`.
- `fields`, `get`, `list` and `base_get` use `CallOptions::idempotent()`. After HTTP 502 without an API code, the client retries only reads, within the attempt budget. The standard SDK policy applies to writes. On an explicit `QUERY_LIMIT_EXCEEDED` rejection, a retry is possible. If the outcome of a write is ambiguous, check the state of the currency before a manual retry.

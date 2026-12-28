# CRM product rows in REST v1

Enable the `typed` Cargo feature and use `client.product_rows()` with a REST v1 client and `crm` permissions. The official documentation marks these eight methods as deprecated. They are available in the SDK for compatibility. With a REST 3.0 endpoint, the SDK returns `Error::V3Unsupported` before checking the parameters and before any HTTP request.

`Owner::new("D", Id(21))` points to deal 21. In `ownerType`, pass the short type code, for example `L`, `D`, `Q`, `SI`, or `T80` for a smart process with `entityTypeId` 128. Each product row has its own `id`. The separate `productId` field links the row to a catalog product.

| Call | Method and JSON parameters | Successful result |
| --- | --- | --- |
| `fields()` | [crm.item.productrow.fields](https://apidocs.bitrix24.com/api-reference/crm/universal/product-rows/crm-item-productrow-fields.html) without parameters | `Fields` from `result.fields`, a map of `Field` descriptions by code |
| `get(id)` | [crm.item.productrow.get](https://apidocs.bitrix24.com/api-reference/crm/universal/product-rows/crm-item-productrow-get.html) takes the row `id` | `ProductRow` from `result.productRow` |
| `list(&params)` | [crm.item.productrow.list](https://apidocs.bitrix24.com/api-reference/crm/universal/product-rows/crm-item-productrow-list.html) requires a `filter` with `=ownerType` and `=ownerId`, supports `order` and `start` | `ListResult` with `product_rows` from `result.productRows` and the outer `next`, `total` |
| `add(&owner, &fields)` | [crm.item.productrow.add](https://apidocs.bitrix24.com/api-reference/crm/universal/product-rows/crm-item-productrow-add.html) takes `ownerType`, `ownerId` and the row values inside `fields` | The created `ProductRow` from `result.productRow` |
| `update(id, &fields)` | [crm.item.productrow.update](https://apidocs.bitrix24.com/api-reference/crm/universal/product-rows/crm-item-productrow-update.html) takes `id` and `fields` | `Some(ProductRow)` from `result.productRow`. For empty `fields`, the server returns `result: null` and the SDK returns `None` |
| `delete(id)` | [crm.item.productrow.delete](https://apidocs.bitrix24.com/api-reference/crm/universal/product-rows/crm-item-productrow-delete.html) takes the row `id` | `()` only for an explicit `"result": null` |
| `set(&owner, &rows)` | [crm.item.productrow.set](https://apidocs.bitrix24.com/api-reference/crm/universal/product-rows/crm-item-productrow-set.html) takes `ownerType`, `ownerId` and the `productRows` array at the top level | The entire saved set `Vec<ProductRow>` from `result.productRows` |
| `get_available_for_payment(&owner)` | [crm.item.productrow.getAvailableForPayment](https://apidocs.bitrix24.com/api-reference/crm/universal/product-rows/crm-item-productrow-get-available-for-payment.html) takes `ownerType` and `ownerId` at the top level | `Vec<ProductRow>` from `result.productRows` without splitting into pages. `quantity` holds the quantity that can still be included in a payment |

## Reading

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::product_rows::{ListParams, ListResult, Order, Owner, Sort};

async fn page(client: &Client, start: Option<i64>) -> Result<ListResult> {
    let mut query = ListParams::new(Owner::new("D", Id(21)));
    query.filter.insert(">id".into(), serde_json::json!(30));
    query.order = Order(vec![Sort::asc("sort"), Sort::desc("id")]);
    query.start = start;
    client.product_rows().list(&query).await
}
```

The SDK adds the owner conditions. In `filter`, you can set comparisons on `id` and `productId` with the prefixes `=`, `!=`, `>`, `>=`, `<`, `<=` or without a prefix. Only `@id` takes an array of IDs. The portal can silently skip an unsupported condition or sort key. The SDK checks the keys before sending and checks the received IDs against the exact conditions and the `@id` list. The method has no `select` parameter.

The page size is 50 records. For the next page, pass the offset from `next`. An absent `next` means the end of the selection. With `start: Some(-1)`, the portal skips counting `total`. An empty array gives an empty vector, an omitted count gives `None`, a zero count gives `Some(0)`.

In responses, IDs arrive as numbers and decimal strings. The SDK requires a positive row `id`. For `get` and a non-empty `update`, it checks the ID against the requested one. If the request sets the owner, the SDK checks `ownerType` and `ownerId` against it, both inside the row and in the `result` object itself. On `add` and `update`, the SDK compares `productId` if it is present in both the request and the response. An omitted optional field and JSON `null` become `None`. `ProductRow.raw` and `Field.raw` keep the original JSON with all additional fields. Do not log it. Pass `ProductRowFields` to the write methods so that only the fields that can be changed are sent.

## Price, quantity and tax

`Decimal` accepts a JSON number or a string with a number in the same format. The SDK keeps the notation of the number without converting it to `f64` and sends it as a number. For exact values, supply the decimal text directly. Conversion through `serde_json::Value` can round the fraction.

```rust
use bitrix24::typed::product_rows::Decimal;

let price: Decimal = "123456789012345.678900".parse()?;
assert_eq!(price.as_str(), "123456789012345.678900");
assert_eq!(serde_json::to_string(&price)?, price.as_str());
# Ok::<(), Box<dyn std::error::Error>>(())
```

For `add` and for each `set` row, specify `product_id` or `product_name`. If only the name was sent, the SDK rejects a response with a nonzero `productId`. In a partial `update`, an absent `product_id` keeps the current link. A free-form row can have only a name, even if `productId` is marked as required in the metadata. Set the price explicitly. Otherwise, on creation CRM sets it to zero even for a catalog product. Discount type `1` means an amount, `2` means a percentage.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::product_rows::{Owner, ProductRow, ProductRowFields, YesNo};

async fn add_service(client: &Client) -> Result<ProductRow> {
    let fields = ProductRowFields {
        product_name: Some("Consulting".into()),
        price: Some("1500.00".parse()?),
        quantity: Some("0.75".parse()?),
        tax_rate: Some(Some("0".parse()?)),
        tax_included: Some(YesNo::No),
        ..Default::default()
    };
    client.product_rows().add(&Owner::new("D", Id(21)), &fields).await
}

async fn remove_tax(client: &Client, id: Id) -> Result<Option<ProductRow>> {
    client.product_rows().update(id, &ProductRowFields {
        tax_rate: Some(None),
        ..Default::default()
    }).await
}
```

On update, the SDK sends only the fields that are set. For `tax_rate`, the value `None` keeps the current rate, `Some(None)` removes the tax, and `Some(Some("0".parse()?))` sets a zero rate. The name of the rate, `tax_name`, is set separately. `YesNo` flags are passed as `Y` and `N`.

## Full replacement and deletion

**`set` replaces all rows of the owner. A call with `&[]` clears the entire set.** Deleting a row with `delete` or leaving it out of `set` also affects its rows in payments. To add one product, use `add`. To change one row, use `update`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::product_rows::{Owner, ProductRow, ProductRowFields, SetRow};

async fn replace_all(client: &Client, owner: &Owner) -> Result<Vec<ProductRow>> {
    let rows = [SetRow {
        id: Some(Id(31)),
        ..SetRow::new(ProductRowFields {
            product_id: Some(Id(7)),
            quantity: Some("2".parse()?),
            price: Some("99.90".parse()?),
            ..Default::default()
        })
    }];
    client.product_rows().set(owner, &rows).await
}
```

In `SetRow.id`, you can pass the ID of an existing row. If it belongs to another object or is stale, the portal can create a new row. Use the ID from the response. The SDK checks the entire set before any HTTP request, allows several rows with the same product, and checks the number of saved rows and the uniqueness of their IDs.

The order of rows in the `set` response can change. For rows whose `id` was kept, the SDK checks the product on that row. For the others, it takes into account how many times each product occurs in the set. If a row in the response has no `productId`, it can match one requested row. The SDK returns the rows in response order and does not fill in omitted values from the request.

The `set` and `get_available_for_payment` methods return the entire set at once. Any `next` value, including zero, or a mismatch between `total` and the number of received rows leads to `Error::Protocol`. An absent `total` is allowed.

## Errors and retries

`fields`, `get`, `list` and `get_available_for_payment` use `CallOptions::idempotent()`. After a dropped connection or HTTP 502 without an API code, the client can retry a read. `add`, `update`, `delete` and `set` follow the standard write policy. On such a failure, no retry is made. An explicit `QUERY_LIMIT_EXCEEDED` rejection can be retried within the attempt limit.

A contradictory response, an unsuitable result structure or `null` after a non-empty update gives `Error::Protocol`. The write may have been performed. Before you retry manually, check the state with `get` or `list`.

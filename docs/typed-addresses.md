# Requisite and lead addresses in REST v1

Enable the Cargo feature `typed`. `client.addresses()` calls use REST v1 and the `crm` scope. The types are in `bitrix24::typed::addresses`. Bitrix24 marks the [address method group](https://apidocs.bitrix24.com/api-reference/crm/requisites/addresses/index.html) and the address type dictionary as `DEPRECATED`. A REST v3 client returns `Error::V3Unsupported` before it checks the parameters or sends a request.

| SDK call | Method and parameters | What the SDK returns |
| --- | --- | --- |
| `fields()` | [crm.address.fields](https://apidocs.bitrix24.com/api-reference/crm/requisites/addresses/crm-address-fields.html) without parameters | `Fields` from `result` with descriptions by field code |
| `types()` | [crm.enum.addresstype](https://apidocs.bitrix24.com/api-reference/crm/auxiliary/enum/crm-enum-address-type.html) without parameters | `Vec<AddressType>` from `result`, the `ID` field identifies the address type |
| `list(&params)` | [crm.address.list](https://apidocs.bitrix24.com/api-reference/crm/requisites/addresses/crm-address-list.html) takes optional `select`, `filter`, `order`, `start` | `ListResult` with the `addresses` array from `result` and the outer `next`, `total` |
| `add(key, &fields)` | [crm.address.add](https://apidocs.bitrix24.com/api-reference/crm/requisites/addresses/crm-address-add.html) takes the key and data in `fields` | `bool` from `result` |
| `update(key, &fields)` | [crm.address.update](https://apidocs.bitrix24.com/api-reference/crm/requisites/addresses/crm-address-update.html) takes the key and data in `fields` | `bool` from `result` |
| `delete(key)` | [crm.address.delete](https://apidocs.bitrix24.com/api-reference/crm/requisites/addresses/crm-address-delete.html) takes only the key in `fields` | `bool` from `result` |

## How to find an address

One requisite can have one address of each type. `AddressKey` combines the address type `TYPE_ID`, the owner type `ENTITY_TYPE_ID` and the owner ID `ENTITY_ID`. For a requisite, use `REQUISITE` (8) and the ID of the requisite itself. For a lead, use `EntityTypeId::LEAD` (1) and the lead ID. To get one address, call `list` with a filter on the three fields.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::addresses::{Address, AddressKey, ListParams, REQUISITE};

async fn legal_address(client: &Client, requisite: Id) -> Result<Option<Address>> {
    let key = AddressKey::new(Id(6), REQUISITE, requisite);
    let page = client.addresses().list(&ListParams::for_key(key)?).await?;
    Ok(page.addresses.into_iter().find(|row| row.key() == Some(key)))
}
```

To find the addresses of all requisites of a company or contact, filter by `ANCHOR_TYPE_ID` and `ANCHOR_ID`. Bitrix24 fills in these fields itself. For compatibility, you can specify a contact (3) or a company (4) in `ENTITY_TYPE_ID` in a filter and when adding. In that case the filter applies to the primary owner, and on add Bitrix24 selects or creates a requisite. To update or delete, take the key of the stored record from `row.key()`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::addresses::{EntityTypeId, ListParams, ListResult, Order, Sort};
use serde_json::json;

async fn company(client: &Client, id: Id) -> Result<ListResult> {
    let params = ListParams {
        filter: Some([
            ("ANCHOR_TYPE_ID".into(), json!(EntityTypeId::COMPANY)),
            ("ANCHOR_ID".into(), json!(id)),
        ].into_iter().collect()),
        order: Order(vec![Sort::asc("ENTITY_ID"), Sort::asc("TYPE_ID")]),
        ..Default::default()
    };
    client.addresses().list(&params).await
}
```

The server can ignore an unknown filter field. The SDK rejects such conditions before sending, including typos after operators such as `@TYPE_ID`. For `@` and `!@`, pass an array.

A page contains up to 50 records. For the next page, pass `next` in `start` with a checked conversion, `i64::try_from(next)`. In normal mode, a missing `next` ends pagination. With `start: Some(-1)` the server returns the first page without `total` and `next`, even if there are more than 50 matches. An omitted `total` gives `None`, a zero one gives `Some(0)`.

An empty or omitted `select` requests all fields. The SDK requires all three parts of the key for a full row, and only the selected ones for a projection. The SDK checks every key part it receives. If the key is incomplete, `row.key()` returns `None`. In optional fields, a missing value and JSON `null` give `None`. An empty string and leading zeros in a postal code are preserved. ID values arrive as numbers or decimal strings. For addresses, types and field descriptions, `raw` holds the original JSON, including unknown fields. Do not log it.

## How to write an address

All write operations pass the key inside `fields`. For example, to delete the legal address of requisite 42, the SDK sends the following object.

```json
{"fields":{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42}}
```

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::addresses::{AddressFields, AddressKey, REQUISITE};

async fn create(client: &Client, requisite: Id) -> Result<bool> {
    let key = AddressKey::new(Id(6), REQUISITE, requisite);
    let fields = AddressFields {
        address1: Some("1 Example Street".into()),
        city: Some("Exampleville".into()),
        postal_code: Some("001234".into()),
        ..Default::default()
    };
    client.addresses().add(key, &fields).await
}
```

To create an address, fill in at least one of the fields `ADDRESS_1`, `ADDRESS_2`, `CITY`, `POSTAL_CODE`, `REGION`, `PROVINCE`, `COUNTRY`. You can omit all seven and specify a positive `LOC_ADDR_ID` of an existing address in the Location module that has data filled in. `COUNTRY_CODE` alone is not enough. Bitrix24 saves the country code when the name in `COUNTRY` matches the code in the country dictionary. **A `true` response confirms that the request was executed. Verify the creation with `list`.**

**On a partial update, Bitrix24 clears the omitted CRM text fields.** Get the full address and pass to `update` all values that must be kept. To clear a field explicitly, including in Location, pass an empty string. If you omit all seven fields, Bitrix24 may restore the values from the linked Location address on its own.

The SDK checks that IDs are positive and that the owner type is allowed. For `update`, specify at least one mutable field. The same rules apply in `extra`. Pass field codes in uppercase, and pass strings, or a positive ID for `LOC_ADDR_ID`. The SDK rejects an explicit `null` when writing an address. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. The composite key, system fields, unknown codes and invalid values in `extra` cause `Error::Params` before sending.

### Address field length

For `add` and `update`, the SDK applies the [CRM limits](https://apidocs.bitrix24.com/api-reference/crm/field-length-limits.html) to the values after merging them with `extra`. If the same code is set in both places, only the typed value is checked.

| Fields | Maximum characters |
| --- | ---: |
| `ADDRESS_1`, `ADDRESS_2` | 1024 |
| `CITY`, `REGION`, `PROVINCE`, `COUNTRY` | 128 |
| `COUNTRY_CODE` | 100 |
| `POSTAL_CODE` | 16 |

The SDK counts Unicode characters with `str::chars()`, including spaces. For example, 127 Cyrillic letters and one 📍 character fit within the `CITY` limit. One more space causes `Error::Params` before the request is sent. The SDK keeps strings whole.

## Errors and retries

`fields`, `types` and `list` use `CallOptions::idempotent()`. On an ambiguous failure, for example HTTP 502 without an API code, the client can retry a read. The usual write rules apply to `add`, `update` and `delete`. An explicit `QUERY_LIMIT_EXCEEDED` rejection allows a retry within the attempt limit. After a dropped connection or an ambiguous response, check the state with `list` before a manual retry.

The SDK preserves a boolean `false` in a write response. A missing `result`, a conflict between `result` and `error`, and an invalid result shape cause `Error::Protocol`. If the API returned an empty error code, the explanation is available in `ApiError.description`.

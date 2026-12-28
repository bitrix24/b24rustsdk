# Requisite addresses in REST 3.0

Enable the Cargo feature `typed` and use a REST v3 client with the `crm` scope. In `client.crm().requisites(owner)`, select `Owner::Company` for a company or `Owner::Contact` for a contact. The owner must match the requisite. Reading requires permission to view the owner, writing requires permission to update it. On a REST v1 endpoint, all five calls return `Error::V1Unsupported` before any HTTP request.

The [address key](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/index.html#address-fields) consists of two positive IDs. `requisiteId` points to the requisite, `typeId` identifies the address type. For example, `1` means the actual address, `6` means the legal address. A requisite can have one address of each type.

| SDK method and official contract | Request parameters | Result |
| --- | --- | --- |
| [address_get](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-get-rest-v3.html) | `requisiteId`, `typeId` and an optional `select` | `Address` from `result.item` |
| [address_list](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-list-rest-v3.html) | Required `filter`, optional `select`, `order`, `pagination` | `Vec<Address>` from `result.items`, including an empty array |
| [address_add](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-add-rest-v3.html) | Both IDs and the address data inside `fields` | `AddressId` from `result.id`, both parts must match the request |
| [address_update](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-update-rest-v3.html) | Both IDs at the top level, changes inside `fields` | `bool` from `result.result` |
| [address_delete](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-delete-rest-v3.html) | `requisiteId` and `typeId` at the top level | `bool` from `result.result` |

## Read an address

By default, `address_get` and `address_list` request all fields. With an explicit field selection, you can omit part of the key or the whole key. The SDK checks the selected IDs and compares all received IDs with the request. A number and a decimal string are read as `Id`. An absent field and `null` give `None`, an empty string is preserved. The original JSON in `raw` includes additional fields. Do not log it.

```rust
use bitrix24::Id;
use bitrix24::typed::crm::requisites::addresses::{Address, AddressGetParams, AddressId};
use serde_json::json;

let id = AddressId::new(Id(42), Id(6));
assert_eq!(serde_json::to_value(AddressGetParams::new(id))?,
           json!({"requisiteId":42,"typeId":6}));
let row: Address = serde_json::from_str(
    r#"{"requisiteId":"42","typeId":6,"postalCode":"00123","address2":""}"#,
)?;
assert_eq!(row.requisite_id, Some(id.requisite_id));
assert_eq!(row.postal_code.as_deref(), Some("00123"));
assert_eq!(row.address2.as_deref(), Some(""));
# Ok::<(), serde_json::Error>(())
```

## Get a page of contact addresses

`address_list` adds the condition `["requisiteId","=",42]` for requisite 42. Specify only additional conditions in `ListParams.filter`. A repeated filter by `requisiteId` is forbidden, including inside groups. The service sends the directions `asc` and `desc` in order of priority. The default page size is 50, the allowed `limit` is from 1 to 1000. Use the `offset`. The `page` parameter is not supported for addresses.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, addresses::Address};
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};

async fn addresses(client: &Client, requisite: Id) -> Result<Vec<Address>> {
    let params = ListParams {
        select: Some(vec!["typeId".into(), "city".into(), "postalCode".into()]),
        order: Order(vec![Sort::asc("typeId")]),
        pagination: Some(Pagination { limit: Some(50), offset: Some(0), page: None }),
        ..Default::default()
    };
    client.crm().requisites(Owner::Contact).address_list(requisite, &params).await
}
```

## Create and update a company address

On creation, fill in at least one address field. On update, pass at least one change. `extra` lets you pass additional fields and an explicit `null`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. Pass the IDs only through `AddressId`. The portal checks `countryCode` against the country name in `country`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, addresses::{AddressFields, AddressGetParams, AddressId}};

async fn create(client: &Client, requisite: Id) -> Result<bool> {
    let api = client.crm().requisites(Owner::Company);
    let key = AddressId::new(requisite, Id(6));
    let fields = AddressFields { city: Some("Example".into()), ..Default::default() };
    let id = api.address_add(key, &fields).await?;
    let _address = api.address_get(&AddressGetParams::new(id)).await?;
    let changes = AddressFields { address2: Some("Office 5".into()), ..Default::default() };
    api.address_update(id, &changes).await
}
```

The call `api.address_delete(id)` deletes only the address of the specified type. The requisite and the other addresses are kept. `address_update` and `address_delete` return the server flag, including `false`. An invalid result shape or a key mismatch causes `Error::Protocol`.

After HTTP 502 without an API code, the client retries only reads, within the attempt budget. Before manually retrying a write with an unknown outcome, check the address with `address_get` or `address_list`.

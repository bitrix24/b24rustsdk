# Lead address and CRM address export in REST 3.0

To [work with addresses](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/index.html), enable the `typed` Cargo feature and use a REST v3 client with the `crm` scope. The examples run against a local HTTP server with synthetic data.

## How to change, check or delete a lead address

A lead has one address. In the `id` parameter of all three methods, pass the **lead ID**. Reading requires permission to view the lead, and writing and deleting require permission to edit it.

| Call through `client.crm().lead_addresses()` | What the SDK sends | What it returns |
| --- | --- | --- |
| [`set(lead_id, &fields)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-lead-address-set-rest-v3.html) | `id` and a non-empty `fields` object | `bool` from `result.result` |
| [`get(lead_id)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-entity-address-get-rest-v3.html) | `id` | `LeadAddress` from `result.item` |
| [`delete(lead_id)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-entity-address-delete-rest-v3.html) | `id` | `bool` from `result.result` |

`set` creates the address or changes only the supplied fields. Specify at least one of the eight string fields. To clear a field, pass an empty string. For example, this call sets the city and postal code, clears the office number and keeps the rest of the data.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::lead_addresses::LeadAddressFields;
# use serde_json::json;
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::{body_json, path}};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/api/1/test/", server.uri())).allow_http_loopback()
#     .no_proxy().build()?;
# let item = json!({"address1":"","address2":"","city":"Exampleville","postalCode":"00123",
#     "region":"","province":"","country":"","countryCode":""});
# for (method, body, result) in [
#     ("set", json!({"id":42,"fields":{"city":"Exampleville","postalCode":"00123","address2":""}}), json!({"result":true})),
#     ("get", json!({"id":42}), json!({"item":item})),
#     ("delete", json!({"id":42}), json!({"result":true})),
# ] {
#     Mock::given(path(format!("/rest/api/1/test/crm.lead.address.{method}")))
#         .and(body_json(body))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
let addresses = client.crm().lead_addresses();
let lead_id = Id(42);
let fields = LeadAddressFields {
    city: Some("Exampleville".into()),
    postal_code: Some("00123".into()),
    address2: Some(String::new()),
    ..Default::default()
};
let saved = addresses.set(lead_id, &fields).await?;
assert!(saved);
let address = addresses.get(lead_id).await?;
assert_eq!(address.postal_code.as_deref(), Some("00123"));
assert_eq!(address.address2.as_deref(), Some(""));
// If you need to delete the entire address, the lead itself remains.
let deleted = addresses.delete(lead_id).await?;
assert!(deleted);
# Ok(())
# }
```

`get` returns all eight fields: `address1`, `address2`, `city`, `postalCode`, `region`, `province`, `country` and `countryCode`. Even in an unset address, each field contains the string `""`. An omitted field or `null` is a protocol error. A lead address has no separate `id`, `typeId` or `requisiteId` in this response.

For compatibility with new fields, the SDK passes keys from `extra` together with at least one known address field. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. The portal determines which additional keys are supported. If `AddressDto` does not know the field, the [write method](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-lead-address-set-rest-v3.html) returns HTTP 400. The SDK keeps the code `BITRIX_REST_V3_EXCEPTION_UNKNOWNDTOPROPERTYEXCEPTION` in `Error::Api`.

Specify `countryCode` together with the matching country name in `country`, in the portal language. If they do not match, the portal can save the address without the country code.

## How to export addresses of several owners

[`crm.address.list`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-address-list-rest-v3.html) requires **Bitrix24 administrator** permissions. CRM administrator permissions are not enough. The method returns one page from `result.items`. Without `select`, the server sends only the address `id`. To find the owner, select both fields, `ownerTypeId` and `ownerId`. The type is 1 for a lead, 3 for a contact and 4 for a company. Owners of different types can have the same ID.

The example selects lead addresses after address 100. For the next request, put the last received `id` into the `>` condition. When the type of an address changes, its ID changes too, so rows can be skipped or repeated during the export.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::lead_addresses::DirectoryAddress;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use serde_json::json;
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::{body_json, path}};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/api/1/test/", server.uri())).allow_http_loopback()
#     .no_proxy().build()?;
# Mock::given(path("/rest/api/1/test/crm.address.list"))
#     .and(body_json(json!({"select":["id","ownerTypeId","ownerId","requisiteId","city"],
#         "filter":[["ownerTypeId","=",1],["id",">",100]],"order":{"id":"asc"},"pagination":{"limit":50}})))
#     .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":{"items":[
#         {"id":101,"ownerTypeId":1,"ownerId":42,"requisiteId":0,"city":""}
#     ]}}))).expect(1).mount(&server).await;
let params = ListParams {
    select: Some(vec!["id".into(), "ownerTypeId".into(), "ownerId".into(),
                      "requisiteId".into(), "city".into()]),
    filter: Some(vec![json!(["ownerTypeId", "=", 1]), json!(["id", ">", 100])]),
    order: Order(vec![Sort::asc("id")]),
    pagination: Some(Pagination { limit: Some(50), ..Default::default() }),
};
let page: Vec<DirectoryAddress> = client.crm().address_list(&params).await?;
assert_eq!(page[0].id, Some(Id(101)));
assert_eq!(page[0].owner_id, Some(Id(42)));
assert_eq!(page[0].requisite_id, Some(Id(0)));
assert_eq!(page[0].city.as_deref(), Some(""));
# Ok(())
# }
```

- `select` accepts the eight string address fields and five identifiers: `id`, `typeId`, `ownerTypeId`, `ownerId`, `requisiteId`. For a lead, `requisiteId` is zero. In the [example response for contacts](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-address-list-rest-v3.html) it is also zero. Determine the owner type by `ownerTypeId`. Fields outside the selection stay `None` if the server omitted them. The SDK takes exact conditions and `in` lists into account when it checks nested groups. For each hidden field, it checks the allowed values separately. These values are not filled into the result.
- In [REST 3.0 filters](https://apidocs.bitrix24.com/api-reference/rest-v3.html), use `id`, `typeId`, `ownerTypeId` and `ownerId`. Comparisons take a number, `in` takes a non-empty array of numbers, `between` takes two bounds. Nested `conditions` groups with `and` or `or` logic are supported. Sorting is available only by `id`, in the `asc` or `desc` direction.
- For `pagination`, specify a positive `limit` (50 by default), a `page` number from 1 or an `offset` from 0. If both are passed, the server uses `page`. An empty `items` array gives an empty `Vec`. An access error is kept as `Error::Api`.

## How to handle errors

A REST v1 client returns `Error::V1Unsupported`. A zero lead ID, invalid fields or invalid selection parameters give `Error::Params` before any HTTP request. An invalid response wrapper, a missing selected field or conflicting identifiers lead to `Error::Protocol` for the whole call. The original of each record, with its additional fields, is available in `raw`. Do not log it. The `Debug` format hides the values.

Check the result of a write and of a deletion: the SDK preserves an explicit `false`. After an ambiguous failure, for example HTTP 502, only reads can be retried automatically. `set` and `delete` follow the regular write policy. Before you send such an operation again, check the state with `get`.

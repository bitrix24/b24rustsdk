# Company and contact addresses in REST 3.0

Enable the `typed` Cargo feature and use a REST v3 client with a `/rest/api/…/` path and the `crm` scope. Reading requires permission to view the company or contact, and writing requires permission to edit it. `client.crm().addresses(owner)` selects the owner type. For `Owner::Company`, the SDK calls `crm.company.address.*` and uses the `companyId` field. For `Owner::Contact`, it calls `crm.contact.address.*` and uses `contactId`.

[An address has its own ID](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/index.html). For example, address 42 of company 17 can be stored in requisite 83. To change this address, pass `Id(42)`. On adding, CRM itself selects or creates the requisite. If you need to specify a particular requisite, use the [requisite address methods](typed-requisite-addresses.md) with a key made of `requisiteId` and `typeId`.

| SDK call and REST contract | POST body in JSON | Result |
| --- | --- | --- |
| [`get(id)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-entity-address-get-rest-v3.html) | `id` of the address | `Address` from `result.item` |
| [`list(&params)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-entity-address-list-rest-v3.html) | `filter` by owner and, optionally, by type. Optional `order` and `pagination` | One page of `Vec<Address>` from `result.items` |
| [`add(owner_id, type_id, &fields)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-entity-address-add-rest-v3.html) | The owner ID, `typeId` and the address data are passed inside `fields` | Positive `Id` of the address from `result.id` |
| [`update(id, &fields)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-entity-address-update-rest-v3.html) | `id` of the address and `fields` with the changes | `bool` from `result.result`, including `false` |
| [`delete(id)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/addresses/crm-entity-address-delete-rest-v3.html) | `id` of the address. The requisite is kept | `bool` from `result.result`, including `false` |

## Find the legal address of a company

`ListParams::new(Id(17))` sets the filter `[["companyId","=",17]]` for a company. The `type_id` condition is added with AND. The service covers all requisites of one owner. The filter supports only equality. For sorting, specify `id` and `typeId` in priority order, or one of these fields. The SDK sends the directions `asc` and `desc`.

By default, the server returns up to 50 addresses. Specify a positive `limit` and select the page with `page` from 1 or an `offset` from 0. According to the [REST 3.0 rules](https://apidocs.bitrix24.com/api-reference/rest-v3.html), if `page` is passed, the server ignores `offset`. An empty `items` array gives an empty vector. A missing array or an incomplete row causes `Error::Protocol`. An access error or an owner lookup error remains an API error.

Both examples run against a local HTTP server with synthetic data.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::{owner_addresses::ListParams, requisites::Owner};
use bitrix24::typed::restv3::{Order, Pagination, Sort};
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/api/1/test/", server.uri())).allow_http_loopback()
#     .no_proxy().build()?;
# let row = json!({"id":42,"companyId":17,"typeId":6,"requisiteId":83,"city":"Example",
#     "address1":"","address2":"","postalCode":"00123","region":"","province":"","country":"","countryCode":""});
# for (method, result) in [("list", json!({"items":[row]})), ("get", json!({"item":row}))] {
#     Mock::given(path(format!("/rest/api/1/test/crm.company.address.{method}")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
let api = client.crm().addresses(Owner::Company);
let params = ListParams {
    type_id: Some(Id(6)),
    order: Order(vec![Sort::asc("id")]),
    pagination: Some(Pagination { limit: Some(10), offset: Some(0), page: None }),
    ..ListParams::new(Id(17))
};
let rows = api.list(&params).await?;
if let Some(first) = rows.first() {
    let address = api.get(first.id).await?;
    assert_eq!(address.owner_id, Id(17));
    assert_eq!(address.requisite_id, Id(83));
    assert_eq!(address.postal_code, "00123");
}
# Ok(())
# }
```

Both methods always return all fields, so the SDK does not send `select`. Empty strings are preserved. The SDK reads numeric IDs and decimal strings, and checks the owner type against the route, the address ID against the request and the page rows against the filter. Each record must have exactly one owner field. `owner` gives its type, and `owner_id` gives the identifier. `extra` contains the additional fields, and `raw` contains the original address JSON. Do not log them.

## Add, change and delete a contact address

An owner can have one address of each type. For creation and for the filter, the SDK accepts `1` (actual), `4` (registration), `6` (legal), `9` (beneficiary) and `11` (delivery). On creation, fill in at least one of the fields `address1`, `address2`, `city`, `postalCode`, `region`, `province`, `country`. If you specify `countryCode`, CRM checks it against the country name in the portal language.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::{owner_addresses::AddressFields, requisites::Owner};
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/api/1/test/", server.uri())).allow_http_loopback()
#     .no_proxy().build()?;
# for (method, result) in [("add", json!({"id":42})), ("update", json!({"result":true})),
#                          ("delete", json!({"result":true}))] {
#     Mock::given(path(format!("/rest/api/1/test/crm.contact.address.{method}")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
let api = client.crm().addresses(Owner::Contact);
let fields = AddressFields {
    city: Some("Example".into()),
    address2: Some("Office 5".into()),
    ..Default::default()
};
let id = api.add(Id(23), Id(11), &fields).await?;
let patch = AddressFields { address2: Some(String::new()), ..Default::default() };
let updated = api.update(id, &patch).await?;
assert!(updated);
let deleted = api.delete(id).await?;
assert!(deleted);
# Ok(())
# }
```

On update, `None` omits the field, and an empty string clears it. An empty `fields` object is allowed and changes nothing. The owner and the type are set only on creation. The `id` and `requisiteId` fields are read-only. You can pass additional fields through `extra`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence.

The SDK checks the version and the parameters before any HTTP request. On REST v1, it returns `Error::V1Unsupported`. On invalid input, it returns `Error::Params`. Only `get` and `list` use `CallOptions::idempotent()`. After a lost response or HTTP 5xx without an API code, a write is not retried automatically. Before you retry manually, check the result with `get` or `list`.

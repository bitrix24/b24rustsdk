# Links between requisites and CRM objects in REST v1

Enable the `typed` feature and use `client.requisite_links()` with a REST v1 client and the `crm` scope. The types are available in `bitrix24::typed::requisite_links`. Reading and changing links require the corresponding permissions on the CRM object.

This group exists for compatibility. In the Bitrix24 reference, `fields`, `get` and `register` are marked **DEPRECATED**. For new integrations with deals, use [requisite selection in REST v3](typed-requisite-selection.md). For quotes and smart processes, selecting the requisite of "my company" remains available through REST v1.

| SDK call | REST v1 parameters | Result |
| --- | --- | --- |
| [`fields()`](https://apidocs.bitrix24.com/api-reference/crm/requisites/links/crm-requisite-link-fields.html) | Empty object | `Fields` by field codes from `result` |
| [`get(key)`](https://apidocs.bitrix24.com/api-reference/crm/requisites/links/crm-requisite-link-get.html) | `entityTypeId`, `entityId` | `GetResult::Link` with a full row or `GetResult::False` |
| [`list(&params)`](https://apidocs.bitrix24.com/api-reference/crm/requisites/links/crm-requisite-link-list.html) | Optional `select`, `filter`, `order`, `start` | `ListResult` with the `links` array and the outer `next`, `total` |
| [`register(key, &fields)`](https://apidocs.bitrix24.com/api-reference/crm/requisites/links/crm-requisite-link-register.html) | All six fields inside `fields`, uppercase codes | `bool` |
| [`unregister(key)`](https://apidocs.bitrix24.com/api-reference/crm/requisites/links/crm-requisite-link-unregister.html) | `entityTypeId`, `entityId` | `bool` |

## How to read a link

In `LinkKey`, specify the type and positive ID of the CRM object itself. Supported types are deal (2), old-style invoice (`LEGACY_INVOICE`, 5), quote (7), new invoice (31) and smart processes. Take `entityTypeId` from [crm.type.list](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-list.html). For a smart process, the SDK checks the [type ranges](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-add.html): 128 to 191 inclusive, and even values from 1030.

The examples run on a local HTTP server with synthetic responses.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::requisite_links::{EntityTypeId, GetResult, LinkKey, ListParams};
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback()
#     .no_proxy().build()?;
# let row = json!({"ENTITY_TYPE_ID":"2","ENTITY_ID":"42","REQUISITE_ID":"60",
#     "BANK_DETAIL_ID":"0","MC_REQUISITE_ID":"2","MC_BANK_DETAIL_ID":"0"});
# for (method, result) in [("get", row.clone()), ("list", json!([row]))] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.link.{method}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
let links = client.requisite_links();
let key = LinkKey::new(EntityTypeId::DEAL, Id(42));
match links.get(key).await? {
    GetResult::Link(link) => {
        assert_eq!(link.requisite_id, Some(Id(60)));
        assert_eq!(link.bank_detail_id, Some(Id(0)));
    }
    GetResult::False => return Err(bitrix24::Error::Params("Check the object key".into())),
}
let page = links.list(&ListParams::for_key(key)?).await?;
assert_eq!(page.links.len(), 1);
assert!(page.links[0].key() == Some(key));
# Ok(())
# }
```

The portal can return HTTP 200 and `result: false` for invalid parameters. The SDK keeps this response as a separate variant. An HTTP 400 error with an empty code and the description `Not found` remains `Error::Api`. A row with four zeros means that no requisites are selected. An empty list gives empty `links`.

A full row contains both key components and four selection IDs. The SDK accepts numbers and decimal strings. Zero is preserved as `Some(Id(0))`. Fields omitted from a projection give `None`, and `key()` is available only when both parts of the key are present. The original JSON of a record and of a field description is available in `raw`. Do not log it.

## How to filter links

For an exact query, use `ListParams::for_key`. To check permissions, the portal takes into account the exact keys `ENTITY_TYPE_ID` and `ENTITY_ID`, including those with the `=` prefix. The server can ignore an unknown condition. The SDK checks field names, the shape of the values and the consistency of exact conditions before sending.

An empty or omitted `select` selects all fields. For a projection, list the codes you need. A filter accepts the codes `ENTITY_TYPE_ID`, `ENTITY_ID`, `REQUISITE_ID`, `BANK_DETAIL_ID`, `MC_REQUISITE_ID`, `MC_BANK_DETAIL_ID`. For `@` and `!@`, pass a nonempty array. For `=`, `!=`, `!`, `>`, `>=`, `<`, `<=` or a condition without a prefix, pass one number or decimal string. `Order` sets the sorting in order of priority.

A page contains up to 50 rows. If `next` is present, pass it in `start` after a check with `i64::try_from`. A negative `start` requests the first page without counting `total`. The SDK checks the selected fields and compares all received IDs with the filter. If the check needs both key components, include them in `select`.

## How to replace or delete a link

**A repeated `register` call replaces the selection for both parties at once.** Also pass the values that must be kept. A bank detail is allowed only with a nonzero requisite of the same party. The portal checks that the requisites belong to the client and to "my company", and checks the ownership of the bank details. To clear both selections, pass `LinkFields::default()`. This sends four zeros. To delete the link itself, call `unregister`.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::requisite_links::{EntityTypeId, LinkFields, LinkKey};
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::{body_json, path}};
# use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback()
#     .no_proxy().build()?;
# Mock::given(path("/rest/1/test/crm.requisite.link.register.json"))
#     .and(body_json(json!({"fields":{"ENTITY_TYPE_ID":31,"ENTITY_ID":315,
#         "REQUISITE_ID":60,"BANK_DETAIL_ID":24,"MC_REQUISITE_ID":2,"MC_BANK_DETAIL_ID":0}})))
#     .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":true})))
#     .expect(1).mount(&server).await;
let key = LinkKey::new(EntityTypeId::SMART_INVOICE, Id(315));
let fields = LinkFields {
    requisite_id: Id(60),
    bank_detail_id: Id(24),
    mc_requisite_id: Id(2),
    mc_bank_detail_id: Id(0),
};
let registered = client.requisite_links().register(key, &fields).await?;
assert!(registered);
# Ok(())
# }
```

Write methods return an explicit `false` from the server as is. Check it before you continue. With the wrong client version, the SDK returns `Error::V3Unsupported`. For parameter errors, it returns `Error::Params` before any HTTP request. Contradictory IDs and invalid response shapes cause `Error::Protocol`.

After an ambiguous failure, the client can retry `fields`, `get` and `list`. The usual write rules apply to `register` and `unregister`. An explicit `QUERY_LIMIT_EXCEEDED` rejection allows a retry within the configured limit. After a dropped connection, first check the result with `get` or `list`.

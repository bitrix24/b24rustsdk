# Smart process settings in REST v1

With the `typed` Cargo feature enabled, the methods are available through `client.crm_types()` and the types are in `bitrix24::typed::crm::types`. You need a REST v1 client with a `/rest/…/` endpoint, the `crm` scope and permissions for the operation in question. For a REST v3 endpoint, all seven methods return `Error::V3Unsupported` before any HTTP request.

A smart process has two identifiers. The `id` field of the `bitrix24::Id` type points to the settings record. It is used to change and delete the smart process. The `entityTypeId` field identifies the CRM object type. Its value has the same `EntityTypeId` type that [client.items()](typed-items.md) takes. When read, both identifiers can be numbers or decimal strings. The SDK sends them as numbers.

## Calls and responses

The table lists the request fields and the successful value inside `bitrix24::Result`. The links lead to the official Bitrix24 reference.

| SDK call | REST method | Request fields | Result |
| --- | --- | --- | --- |
| `list(&ListParams)` | [crm.type.list](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-list.html) | Optional `filter`, `order`, `start` | `ListResult` with `result.types` and the outer `next`, `total` |
| `get(id)` | [crm.type.get](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-get.html) | `id` | `CrmType` from `result.type` |
| `get_by_entity_type_id(kind)` | [crm.type.getByEntityTypeId](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-get-by-entity-type-id.html) | `entityTypeId` | `CrmType` from `result.type` |
| `fields()` | [crm.type.fields](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-fields.html) | No parameters | `Fields` from `result.fields`, settings descriptions by name |
| `add(&TypeFields)` | [crm.type.add](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-add.html) | `fields` with a required `title` | The created `CrmType` from `result.type` |
| `update(id, &TypeFields)` | [crm.type.update](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-update.html) | `id` and `fields` with the changes | The saved `CrmType` from `result.type` |
| `delete(id)` | [crm.type.delete](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-delete.html) | `id` | `()` only for `"result": []` |

Only a smart process without items can be deleted. With HTTP 200 and `result: null`, the deletion is not confirmed and the SDK returns `Error::Protocol`. For a response with a single record, the SDK checks that `id` is positive and that the identifier matches the one passed in the request.

## Search and reading

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::crm::types::{CrmType, EntityTypeId, ListParams, ListResult, Order, Sort};

async fn first_page(client: &Client) -> Result<ListResult> {
    client.crm_types().list(&ListParams {
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        start: Some(0),
        ..Default::default()
    }).await
}

async fn settings(client: &Client, kind: EntityTypeId) -> Result<CrmType> {
    client.crm_types().get_by_entity_type_id(kind).await
}
```

- `list` reads one page of up to 50 records. An empty `result.types` array gives an empty vector. If `next` is present, convert the offset to `i64` with `i64::try_from` and pass it in `start`. The value `start: Some(-1)` turns off `next` and `total`. A zero count is kept as `Some(0)`.
- `filter` takes a REST v1 object, for example `{"%title":"Delivery"}`. For a digital workplace, specify a positive `customSectionId` without a prefix and without `logic` at the root of the filter. `Order` preserves the priority of keys. A duplicate key causes `Error::Params` before sending.
- The list does not contain `relations` or `linkedUserFields`. To read the links, use one of the two methods that get the settings by identifier. Descriptions of the fields of the items themselves are available through `client.items().fields(kind)`.
- Omitted record fields and fields equal to `null` become `None`. The original JSON with unknown fields stays in `raw`. It can contain personal data. In [smart process settings](https://apidocs.bitrix24.com/api-reference/crm/data-types.html), the `is*` flags arrive as the strings `"Y"` and `"N"`, while the `fields()` field descriptions use boolean values, including `false`.

## Writes and retries

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::types::{CrmType, TypeFields, YesNo};

async fn create(client: &Client) -> Result<CrmType> {
    client.crm_types().add(&TypeFields::new("Deliveries")).await
}

async fn change(client: &Client, id: Id) -> Result<CrmType> {
    let mut fields = TypeFields {
        is_documents_enabled: Some(YesNo::No),
        ..Default::default()
    };
    fields.extra.insert("daysBeforeClose".into(), serde_json::Value::Null);
    client.crm_types().update(id, &fields).await
}
```

- On creation, the portal can assign `entityTypeId` itself. Explicit values are also allowed: any number from 128 to 191 inclusive, or any even number starting at 1030. On update, this identifier cannot be changed.
- `None` omits the field. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. In `days_before_close`, you can pass from 0 to 365 days. An explicit JSON `null` removes the period.
- For regular flags, use `YesNo`. Inside `RelationInput` and `linked_user_fields`, use `LinkFlag(true)` or `LinkFlag(false)`. They pass the strings `"true"` and `"false"`. When read, the values of these flags are `YesNo`.
- A supplied `parent` or `child` group replaces the list of links in that group. An omitted group is kept. Predefined links cannot be changed. If saving the links fails, the other settings may already have been written.
- Reads use `CallOptions::idempotent()`. Writes use the client's standard policy. On `QUERY_LIMIT_EXCEEDED`, a retry is allowed within the attempt limit. After a dropped connection or HTTP 502 without a REST code, the client does not retry a write. Before you retry manually, check the state of the smart process.

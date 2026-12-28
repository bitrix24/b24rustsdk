# CRM categories (pipelines) in REST v1

Enable the `typed` Cargo feature and use `client.categories()` with a REST v1 client and the `crm` scope. With a REST v3 endpoint, all six methods return `Error::V3Unsupported` before sending an HTTP request. Bitrix24 has [stopped developing the v1 category methods](https://apidocs.bitrix24.com/api-reference/crm/universal/category/index.html). For new integrations, check whether the object type you need is available in REST 3.0. The `categories()` group is intended for compatibility with v1.

The types are available in `bitrix24::typed::categories`. Use the same `EntityTypeId` as in `client.items()`. It determines the CRM object type. A separate `bitrix24::Id` determines the category within that type.

| Call | Method and JSON parameters | Value in `bitrix24::Result` |
| --- | --- | --- |
| `list(&ListParams)` | [crm.category.list](https://apidocs.bitrix24.com/api-reference/crm/universal/category/crm-category-list.html) takes `entityTypeId`, optional `filter.code` and `isCategoryMenu` | `ListResult` with `categories: Vec<Category>` from `result.categories` and the top-level `total` |
| `get(&GetParams)` | [crm.category.get](https://apidocs.bitrix24.com/api-reference/crm/universal/category/crm-category-get.html) takes `entityTypeId` and `id` | `Category` from `result.category` |
| `fields(kind)` | [crm.category.fields](https://apidocs.bitrix24.com/api-reference/crm/universal/category/crm-category-fields.html) takes `entityTypeId` | `Fields` from `result.fields`, a map of `Field` descriptions by name |
| `add(kind, &fields)` | [crm.category.add](https://apidocs.bitrix24.com/api-reference/crm/universal/category/crm-category-add.html) requires `entityTypeId` and `fields` with the name in `name` | The created `Category` from `result.category` |
| `update(kind, id, &fields)` | [crm.category.update](https://apidocs.bitrix24.com/api-reference/crm/universal/category/crm-category-update.html) takes `entityTypeId`, `id` and `fields` | The updated `Category` from `result.category` |
| `delete(kind, id)` | [crm.category.delete](https://apidocs.bitrix24.com/api-reference/crm/universal/category/crm-category-delete.html) takes `entityTypeId` and `id` | `()` only for an explicit `"result": null` |

## Get categories

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::categories::{Category, EntityTypeId, GetParams, ListParams, ListResult};

async fn general(client: &Client) -> Result<Category> {
    client.categories().get(&GetParams::new(EntityTypeId::DEAL, Id(0))).await
}

async fn menu(client: &Client, kind: EntityTypeId) -> Result<ListResult> {
    client.categories().list(&ListParams {
        is_category_menu: Some(true),
        ..ListParams::new(kind)
    }).await
}
```

- The list contains all categories available to the user, without pagination. For an exact search by code, set `filter: Some(Filter::new("CATALOG_CONTRACTOR_CONTACT"))` in `ListParams` for `EntityTypeId::CONTACT`. The `counter` value is available in menu mode.
- An empty `categories` array gives an empty vector. An absent `total` gives `None`, zero gives `Some(0)`. The SDK accepts identifiers and `total` as numbers and decimal strings.
- In `Category` and `Field`, absent fields and JSON `null` become `None`. In the response, `isDefault` and `isSystem` use the strings `Y` and `N`. In the SDK, this is `YesNo`. Field descriptions contain boolean flags, for example `is_read_only: Some(false)`. The original JSON of the record with additional fields stays in `raw`. Do not log it.
- The general category of deals, contacts and companies has the ID `0`. For `get` and `update`, the ID in the response must match the requested one. For `add`, the SDK requires a positive ID. If the response contains `entityTypeId`, the SDK checks that it matches the request.

## Create or change a category

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::categories::{Category, CategoryFields, EntityTypeId};

async fn create(client: &Client, kind: EntityTypeId) -> Result<Category> {
    client.categories().add(kind, &CategoryFields {
        sort: Some(100),
        is_default: Some(false),
        ..CategoryFields::new("Delivery")
    }).await
}

async fn move_to_top(client: &Client, kind: EntityTypeId, id: Id) -> Result<Category> {
    client.categories().update(kind, id, &CategoryFields {
        sort: Some(0),
        ..Default::default()
    }).await
}
```

On creation, the SDK checks that the name contains a non-whitespace character and does not exceed 255 characters. `None` parameters are omitted. Explicit `false`, zero and empty strings are passed. For additional values and an explicit JSON `null`, use `extra`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence.

Writing requires permission to manage categories. Check field availability with `fields(kind)`. In deals, `isDefault` cannot be changed. Additional deal categories have `originId` and `originatorId`. In a smart process, assigning a new default category removes this flag from the previous one.

## Deletion restrictions

The [crm.category.delete](https://apidocs.bitrix24.com/api-reference/crm/universal/category/crm-category-delete.html) method does not allow deleting system categories or categories that contain items.

- In deals, the general default category (`Id(0)`) cannot be deleted, even if it is empty.
- In a smart process, the default category cannot be deleted while this smart process has at least one item. This restriction applies even if all items are in other categories.

## Retries

The reads `list`, `get`, `fields` use `CallOptions::idempotent()`. Writes use the client's standard policy. After a dropped connection or HTTP 5xx without an error code, the client retries only reads. An explicit `QUERY_LIMIT_EXCEEDED` rejection can be retried within the attempt limit. Before you retry a write manually, check the state of the category.

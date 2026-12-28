# Universal CRM methods in REST v1

Enable the `typed` Cargo feature and call `client.items()` on a REST v1 client with a `/rest/…/` endpoint and `crm` permissions. All types below are available in `bitrix24::typed::crm::items`. With a REST v3 `/rest/api/…/` endpoint, each of the six methods returns `Error::V3Unsupported` before sending an HTTP request.

Bitrix24 marks `crm.item.*` as deprecated methods. In REST 3.0, the object type is part of the method name. For example, for a deal, `crm.deal.list` is used instead of `crm.item.list` with `entityTypeId = 2`. For CRM documents and HR documents, the [REST 3.0 migration guide](https://apidocs.bitrix24.com/api-reference/crm/migration.html) still recommends the universal methods of the previous version.

## Parameters and responses

`EntityTypeId` sets the object type, and `bitrix24::Id` identifies a record within that type. For a deal, use `EntityTypeId::DEAL`. For a smart process, pass the value of the `entityTypeId` field from [crm.type.list](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-object-types/crm-type-list.html) to `EntityTypeId::new`. Both identifiers are sent as numbers. The SDK reads them from both numbers and decimal strings.

The table lists JSON field names and successful values inside `bitrix24::Result`. The links lead to the official method descriptions.

| Call | REST | Request parameters | Successful result |
| --- | --- | --- | --- |
| `get(&GetParams)` | [crm.item.get](https://apidocs.bitrix24.com/api-reference/crm/universal/crm-item-get.html) | `entityTypeId`, `id` | `Item` from `result.item` |
| `list(&ListParams)` | [crm.item.list](https://apidocs.bitrix24.com/api-reference/crm/universal/crm-item-list.html) | `entityTypeId`, and if needed `select`, `filter`, `order`, `start` | `ListResult` with records from `result.items` and the top-level `next` and `total` |
| `add(kind, &fields)` | [crm.item.add](https://apidocs.bitrix24.com/api-reference/crm/universal/crm-item-add.html) | `entityTypeId`, `fields` | The created `Item` from `result.item` |
| `update(kind, id, &fields)` | [crm.item.update](https://apidocs.bitrix24.com/api-reference/crm/universal/crm-item-update.html) | `entityTypeId`, `id`, `fields` | The updated `Item` from `result.item` |
| `delete(kind, id)` | [crm.item.delete](https://apidocs.bitrix24.com/api-reference/crm/universal/crm-item-delete.html) | `entityTypeId`, `id` | `()` only for `"result": []` |
| `fields(kind)` | [crm.item.fields](https://apidocs.bitrix24.com/api-reference/crm/universal/crm-item-fields.html) | `entityTypeId` | `Fields` from `result.fields`, a map of `Field` descriptions by field name |

By default, the client omits `useOriginalUfNames`, and the portal uses camelCase. The call `client.items().use_original_uf_names(YesNo::Yes)` passes `"useOriginalUfNames":"Y"` for original names of the form `UF_CRM_…`. The `YesNo::No` mode explicitly passes `"N"`. The setting applies to the selected group of calls. The `delete` method takes only the two identifiers. The SDK preserves the spelling of keys in `select`, `filter`, `order` and `extra`.

## Reading and sorting

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::items::{EntityTypeId, GetParams, Item, ListParams, ListResult, Order, Sort};
use serde_json::json;

async fn deals(client: &Client, owner: Id) -> Result<ListResult> {
    let query = ListParams {
        select: Some(vec!["id".into(), "title".into()]),
        filter: Some([("assignedById".into(), json!(owner))].into_iter().collect()),
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        start: Some(0),
        ..ListParams::new(EntityTypeId::DEAL)
    };
    client.items().list(&query).await
}

async fn smart_item(client: &Client, id: Id) -> Result<Item> {
    let kind = EntityTypeId::new(1268);
    client.items().get(&GetParams::new(kind, id)).await
}
```

- `filter` is a JSON object with conditions of the form `{">id": 10, "@stageId": ["NEW", "WON"]}`. For user fields of the `boolean` type, use `1` and `0` in the filter. The `fm` field cannot be used for filtering or sorting. To read it, use `select: ["*"]` or omit `select`. The `crm.item.list` description allows selecting `fm` explicitly, but the [field reference](https://apidocs.bitrix24.com/api-reference/crm/universal/object-fields.html) restricts this. Check the result on your own portal.
- `Order` preserves the priority of keys. In the example, the server sorts by title first and, for equal titles, by descending ID. A repeated key gives `Error::Params` before the request is sent.
- `list` returns one page of up to 50 records. To continue, convert the offset from `next` with `i64::try_from` and pass it in `start`. If `next` is absent, there is no next page. The SDK distinguishes an absent `total` from `Some(0)`. The value `start: Some(-1)` is passed as is. The limitations of the mode without counting are described in the [recommendations for large selections](https://apidocs.bitrix24.com/settings/performance/huge-data.html).
- An empty page has the form `{"result":{"items":[]}}`. If `items` is absent, has a different type or contains elements that are not objects, the SDK returns `Error::Protocol`.
- In `Item` and `Field`, an omitted field and JSON `null` become `None`. In a list, even `id` can be absent. If a record contains `entityTypeId`, it must match the type from the request. For `get`, `add` and `update`, the SDK requires a positive `result.item.id`. For `get` and `update`, it must match the requested ID.
- `raw` stores the original JSON of the record or field description in `Box<RawValue>`. For example, `bitrix24::unwrap_key(&item.raw, "fm")` extracts multifields. `raw` can contain personal data. Do not log it.

## Changing fields and retries

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::items::{EntityTypeId, Item, ItemFields, YesNo};

async fn update_deal(client: &Client, id: Id) -> Result<Item> {
    let fields = ItemFields {
        title: Some("Equipment delivery".into()),
        opened: Some(YesNo::No),
        ..Default::default()
    };
    client.items().update(EntityTypeId::DEAL, id, &fields).await
}
```

On creation and update, `ItemFields` omits fields with the value `None`. Zero, an empty string and an empty list are sent. For `opened`, use `YesNo`. In `extra`, you can specify additional fields and an explicit JSON `null`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. The portal can ignore an unknown field, so check names and availability with `fields(kind)`.

The reads `get`, `list` and `fields` use `CallOptions::idempotent()` and the client's attempt limit. The writes `add`, `update` and `delete` use the client's standard policy. After a dropped connection or HTTP 502 without a REST code, the client does not retry a write. Before you retry manually, check the state of the item. An explicit `QUERY_LIMIT_EXCEEDED` rejection can be retried within the client's limit.

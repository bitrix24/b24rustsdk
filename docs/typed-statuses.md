# CRM dictionaries and stages in REST v1

Enable the `typed` Cargo feature and use `client.statuses()` with a REST v1 client and the `crm` scope. The types are available in `bitrix24::typed::statuses`. With a REST v3 endpoint, all eight calls return `Error::V3Unsupported` with the method name before any HTTP request.

## Compatibility

The Bitrix24 reference marks seven of the methods below as `DEPRECATED`. The [crm.status.entity.types](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-entity-types.html) page has no such mark. For new integrations, the [crm.status.list documentation](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-list.html) recommends REST 3.0 for dictionaries and for the stages of deals and smart processes. For the stages of leads, quotes and invoices, and for call list statuses, the reference points to REST v1. The SDK uses the version from the client's URL.

| SDK method | REST call and request body | Result inside `bitrix24::Result` |
| --- | --- | --- |
| `get(id)` | [crm.status.get](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-get.html) takes a numeric `id` | `Status` directly from `result`, checked against the requested ID |
| `list(&params)` | [crm.status.list](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-list.html) takes optional `filter` and `order` | `ListResult` with the `statuses` array from `result` and the outer `total` |
| `fields()` | [crm.status.fields](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-fields.html) without parameters | `Fields` from `result`, a map by field name |
| `entity_types()` | [crm.status.entity.types](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-entity-types.html) without parameters | `Vec<EntityType>` from `result`, dictionary types and information about categories (pipelines) |
| `entity_items(code)` | [crm.status.entity.items](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-entity-items.html) takes the `entityId` string | `Vec<EntityItem>` from `result` with codes, names and sorting |
| `add(&fields)` | [crm.status.add](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-add.html) takes a `fields` object | Positive `Id` of the created record |
| `update(id, &fields)` | [crm.status.update](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-update.html) takes `id` and `fields` | `bool` from `result`, including `false` |
| `delete(id)` | [crm.status.delete](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-delete.html) takes `id` and an optional `params` object | `bool` from `result`, including `false` |

## Find a stage

`EntityType.id` contains the dictionary code, for example `DEAL_STAGE`. In a `Status` record, `entity_id` corresponds to it. The `status_id` field stores the symbolic code of the value, for example `NEW`. To read or change the record itself, pass its numeric `id`. The abbreviated result of `entity_items` does not contain this ID.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::statuses::{ListParams, ListResult, Order, Sort};

async fn stages(client: &Client) -> Result<ListResult> {
    let params = ListParams {
        order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
        ..ListParams::for_entity("DEAL_STAGE")
    };
    client.statuses().list(&params).await
}
```

In the filter, the `ENTITY_ID`, `STATUS_ID`, `SORT` and `SEMANTICS` values are passed as strings. For example, `Filter.sort` takes `Some("0".into())`. In a write request, `SORT` is passed as a number. In responses, `SortIndex` reads an integer and its decimal form in a string. The sort priority follows the order of keys in `Order`.

## Create or change a value

Writing requires CRM administrator permissions. On creation, pass non-empty `ENTITY_ID`, `STATUS_ID` and `NAME`. For a stage, you can specify `Semantics::InProgress` (empty string), `Success` (`S`) or `Failure` (`F`). The rules for code length and stage position depend on the dictionary. For a custom category, the portal can add a prefix to the code. You can read the final code with `get`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::statuses::{AddFields, UpdateFields};

async fn create_source(client: &Client) -> Result<Id> {
    let fields = AddFields::new("SOURCE", "EXAMPLE_FAIR", "Trade fair");
    client.statuses().add(&fields).await
}

async fn rename_source(client: &Client, id: Id) -> Result<bool> {
    let fields = UpdateFields {
        name: Some("Industry trade fair".into()),
        ..Default::default()
    };
    client.statuses().update(id, &fields).await
}
```

`NAME`, `COLOR` and `SORT` can be changed. Absent fields are omitted. A regular `delete(id)` leaves out `params`. Only an explicit call to `delete(DeleteParams::forced(id))` passes `params.FORCED` with the value `"Y"` to delete a system item. [Deleting a stage](https://apidocs.bitrix24.com/api-reference/crm/status/crm-status-delete.html) can also delete its automation rules.

## Reading responses and retries

- Omitted record fields and fields equal to `null` become `None`. The original JSON with additional fields is available in `raw`. Do not log it. `get` requires a positive matching ID. A zero record ID in a list is rejected. For a category, `CATEGORY_ID = 0` is allowed.
- An empty array in lists and an empty object of field descriptions are allowed. An omitted `total` gives `None`, zero gives `Some(0)`. An absent method result or one equal to `null` causes an error.
- For a dictionary type, `SEMANTIC_INFO` can be an object or an empty array. In the latter case, the `SemanticInfo` fields are absent, and `raw` keeps `[]`. In a stage record, `EXTRA.SEMANTICS` contains a hint for the interface, for example `process`. The `SEMANTICS` field of the stage itself is stored separately.
- The five reads use `CallOptions::idempotent()`. After a dropped connection or HTTP 502 without an API code, only reads are retried automatically. The three writes follow the SDK's standard policy. An explicit `QUERY_LIMIT_EXCEEDED` rejection can be retried within the attempt budget. If `result` and `error` conflict, the client returns a protocol error. Before you retry a write manually, check the state of the dictionary.

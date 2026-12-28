# Contact and company requisites in REST v1

Enable the Cargo feature `typed` and use `client.requisites()` with a REST v1 endpoint and the `crm` scope. The types are in `bitrix24::typed::requisites`. The Bitrix24 reference marks all six methods as `DEPRECATED`. For a REST v3 client, the SDK returns `Error::V3Unsupported` with the method name before checking the parameters or sending a request.

| SDK call | Method and parameters | Result |
| --- | --- | --- |
| `fields()` | [crm.requisite.fields](https://apidocs.bitrix24.com/api-reference/crm/requisites/universal/crm-requisite-fields.html) without parameters | `Fields` from `result`, a map of descriptions by field code |
| `get(id)` | [crm.requisite.get](https://apidocs.bitrix24.com/api-reference/crm/requisites/universal/crm-requisite-get.html) takes `id` | `Requisite` object from `result` with the requested ID |
| `list(&params)` | [crm.requisite.list](https://apidocs.bitrix24.com/api-reference/crm/requisites/universal/crm-requisite-list.html) takes optional `select`, `filter`, `order` and `start` | `ListResult` with the `requisites` array directly from `result` and the outer `next`, `total` |
| `add(&fields)` | [crm.requisite.add](https://apidocs.bitrix24.com/api-reference/crm/requisites/universal/crm-requisite-add.html) takes the `fields` object | Positive `Id` of the created requisite |
| `update(id, &fields)` | [crm.requisite.update](https://apidocs.bitrix24.com/api-reference/crm/requisites/universal/crm-requisite-update.html) takes `id` and the `fields` object | `bool` from `result` |
| `delete(id)` | [crm.requisite.delete](https://apidocs.bitrix24.com/api-reference/crm/requisites/universal/crm-requisite-delete.html) takes `id` | `bool` from `result` |

## Read company requisites

A page contains up to 50 records. To [go to the next page](https://apidocs.bitrix24.com/settings/how-to-call-rest-api/list-methods-pecularities.html), pass `next` in `start`. A missing `next` ends pagination. The `total` field shows the total number of matches if the server returned it. An omitted count gives `None`, a zero one gives `Some(0)`.

```no_run
use bitrix24::{Client, Error, Id, Result};
use bitrix24::typed::requisites::{EntityTypeId, ListParams, Order, Requisite, Sort};
use serde_json::json;

async fn company(client: &Client, id: Id) -> Result<Vec<Requisite>> {
    let mut params = ListParams {
        select: Some(vec!["ID".into(), "NAME".into(), "RQ_COMPANY_NAME".into()]),
        filter: Some([
            ("ENTITY_TYPE_ID".into(), json!(EntityTypeId::COMPANY)),
            ("ENTITY_ID".into(), json!(id)),
        ].into_iter().collect()),
        order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
        ..Default::default()
    };
    let mut rows = Vec::new();
    loop {
        let page = client.requisites().list(&params).await?;
        rows.extend(page.requisites);
        let Some(next) = page.next else { return Ok(rows) };
        if next <= params.start.unwrap_or(0) {
            return Err(Error::Protocol("non-advancing requisite offset"));
        }
        params.start = Some(next);
    }
}
```

An empty or omitted `select` requests all available fields. For such a request and when `ID` is selected explicitly, the SDK checks that a positive ID is present. If you select only `UF_CRM_*`, a row can contain a single user field. Unknown fields are kept in `raw`. For field descriptions, `statusType` and `settings` are also available in `raw`. Do not log this data.

A numeric ID and its decimal form in a string give the same `Id`. Omitted fields and JSON `null` give `None`. The INN (Russian taxpayer identification number) and other string codes keep leading zeros.

```rust
use bitrix24::Id;
use bitrix24::typed::requisites::{Requisite, SortIndex, YesNo};

let row: Requisite = serde_json::from_str(
    r#"{"ID":"7","ENTITY_ID":21,"SORT":"0","RQ_INN":"00123","CODE":null,"ACTIVE":"Y"}"#,
)?;
assert_eq!((row.id, row.entity_id), (Some(Id(7)), Some(Id(21))));
assert_eq!(row.sort, Some(SortIndex(0)));
assert_eq!(row.rq_inn.as_deref(), Some("00123"));
assert_eq!(row.active, Some(YesNo::Yes));
assert!(row.code.is_none() && row.name.is_none());
# Ok::<(), serde_json::Error>(())
```

## Create and update a requisite

Creation requires the owner type (`3` for a contact, `4` for a company), a positive `ENTITY_ID` and `PRESET_ID`, and a nonempty `NAME`. Use the `RQ_*` fields from the selected preset so that the user sees the values in the requisite form. You can get the field names and their properties with `fields()`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::requisites::{EntityTypeId, RequisiteFields};
use serde_json::json;

async fn create(client: &Client, owner: Id, preset: Id) -> Result<Id> {
    let mut fields = RequisiteFields::new(EntityTypeId::COMPANY, owner, preset, "Branch");
    fields.rq_company_name = Some("Example".into());
    client.requisites().add(&fields).await
}

async fn rename(client: &Client, id: Id) -> Result<bool> {
    let mut changes = RequisiteFields::default();
    changes.name = Some("Head office".into());
    changes.extra.insert("UF_CRM_101".into(), json!(null));
    client.requisites().update(id, &changes).await
}
```

Use the user field code of your own installation instead of `UF_CRM_101`. In `extra` you can pass additional values and an explicit `null`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. For standard fields in `extra`, the SDK checks the case of the code and the type of the value. For an update, specify at least one change. The owner and the preset are immutable. The `ID` field and the fields with the dates and authors of creation and modification are read-only.

`get`, `update` and `delete` require a positive requisite ID. **Deletion also affects links, addresses and bank details.** `update` and `delete` return the server response, including `false`. An invalid `result` shape, an omitted result or a conflict between `result` and `error` causes `Error::Protocol`.

If `list` returned HTTP 400 with the access denied code `0` or `"0"`, `ApiError.code` contains the string `"0"`, and `description` keeps the server explanation.

## Retries

`fields`, `get` and `list` use `CallOptions::idempotent()`. On a dropped connection or HTTP 502 without an API code, the client can retry a read. After such a failure of a write, check the state with `get` or `list` before a manual retry. The client automatically retries a write on an explicit rejection such as `QUERY_LIMIT_EXCEEDED` if attempts remain.

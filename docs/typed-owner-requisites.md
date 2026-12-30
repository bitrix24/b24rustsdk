# Company and contact requisites in REST 3.0

Enable the `typed` feature and use a client with a `/rest/api/…/` endpoint and access to `crm`. Select `Owner::Company` for a company or `Owner::Contact` for a contact. The choice determines the path segment and the name of the owner field. All requests are sent as JSON over POST. On REST v1, the SDK returns `Error::V1Unsupported` before sending.

| Method | REST parameters | Result in `bitrix24::Result` |
| --- | --- | --- |
| [`get(&params)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-get-rest-v3.html) | Requisite ID in `id`, optional `select` | `Requisite` from `result.item` |
| [`list(&params)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-list-rest-v3.html) | Filter by owner, optional `select`, `order`, `pagination` | One page `Vec<Requisite>` from `result.items` |
| [`add(owner_id, &fields)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-add-rest-v3.html) | The owner, `presetId` and `name` are required in `fields` | Positive `Id` from `result.id` |
| [`update(id, &fields)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-update-rest-v3.html) | Requisite ID and the `fields` object with changes | `bool` from `result.result`, including `false` |
| [`delete(id)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-delete-rest-v3.html) | Requisite ID | `bool` from `result.result`, including `false` |

## Read a requisite and a page

`ListParams::new` takes the owner ID. The SDK builds the only filter condition, for example `[["companyId","=",17]]` for a company. For a contact, the key changes to `contactId`. Sorting is available only by `id`. For the next page, increase `offset`. The value of `limit` must be positive. By default, the server returns up to 50 records. Leave the `page` field empty.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, records::{ListParams, Requisite}};
use bitrix24::typed::restv3::{Direction, GetParams, Pagination};

async fn company_page(client: &Client, company_id: Id) -> Result<Vec<Requisite>> {
    let params = ListParams {
        select: Some(vec!["id".into(), "name".into(), "companyId".into(), "presetId".into()]),
        order: Some(Direction::Desc),
        pagination: Some(Pagination { limit: Some(20), offset: Some(0), page: None }),
        ..ListParams::new(company_id)
    };
    client.crm().requisites(Owner::Company).list(&params).await
}

async fn contact_record(client: &Client, requisite_id: Id) -> Result<Requisite> {
    client.crm().requisites(Owner::Contact).get(&GetParams {
        select: Some(vec!["id".into(), "contactId".into(), "addresses.city".into(),
                          "bankRequisites.name".into()]),
        ..GetParams::new(requisite_id)
    }).await
}
```

Without `select`, `id` is expected. An explicit selection can exclude it. Absent fields and `null` give `None`. The SDK checks that the IDs of the requisite, owner and preset are positive, and that the received IDs match the request. The original object with all unknown fields is available in `raw`. It can contain personal data. Do not log it.

## Create and update a requisite

Choose a preset that suits the owner. Check its set of fields against the [field reference](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/index.html). Pass additional preset fields through `extra` in camelCase. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. The server checks the set of fields in the preset.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, records::RequisiteFields};
use serde_json::json;

async fn create(client: &Client, company_id: Id, preset_id: Id) -> Result<Id> {
    let mut fields = RequisiteFields::new(preset_id, "Main");
    fields.extra.insert("vatNumber".into(), json!("EXAMPLE"));
    client.crm().requisites(Owner::Company).add(company_id, &fields).await
}

async fn rename(client: &Client, requisite_id: Id) -> Result<bool> {
    let fields = RequisiteFields {
        name: Some("For contracts".into()),
        ..Default::default()
    };
    client.crm().requisites(Owner::Company).update(requisite_id, &fields).await
}
```

For creation, pass the owner ID separately. On update, the owner is kept, and the preset can be changed. An empty name is not allowed. Fields with the value `None` are omitted. To send an explicit `null` for a field that allows it, use `extra`. Addresses and bank details are written with separate methods. Deleting a requisite also deletes the addresses and bank details linked to it.

Reads use `CallOptions::idempotent()`. On a lost response or HTTP 5xx without a REST code, a write is not retried automatically. Check the state before a manual retry. An explicit `QUERY_LIMIT_EXCEEDED` rejection allows a retry within the attempt budget.

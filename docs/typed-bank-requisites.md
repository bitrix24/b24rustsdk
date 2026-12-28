# Bank details of a company or contact in REST 3.0

Enable the Cargo feature `typed`. The `crm` scope and permissions to view or update the owner are required. Select `Owner::Company` for a company or `Owner::Contact` for a contact. On a v1 endpoint, all five methods return `Error::V1Unsupported` before any HTTP request.

**A bank record and its parent requisite have different IDs.** In the examples, bank record `9` belongs to requisite `37`. Calls go through `client.crm().requisites(owner)` to the path `/rest/api/…/crm.<type>.requisite.bankrequisite.*`.

| SDK method | JSON parameters | Result |
| --- | --- | --- |
| [`bank_get(&params)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-get-rest-v3.html) | `{"id":9,"select":["name","bik"]}` | `BankRequisite` from `result.item` |
| [`bank_list(requisite_id, &params)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-list-rest-v3.html) | `{"filter":["requisiteId","=",37]}`, optionally `select`, `order`, `pagination` | One page `Vec<BankRequisite>` from `result.items` |
| [`bank_add(requisite_id, &fields)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-add-rest-v3.html) | `{"fields":{"requisiteId":37,"name":"Main account"}}` | The created record from `result.item` |
| [`bank_update(id, &fields)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-update-rest-v3.html) | `{"id":9,"fields":{"comments":"For payments"}}` | The updated record from `result.item` |
| [`bank_delete(id)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-delete-rest-v3.html) | `{"id":9}` | `bool` from `result.result`, including `false`. The parent requisite is kept |

## Get the accounts of one requisite

`bank_list` builds the only filter condition itself, without an outer array. Leave `ListParams.filter` empty (`None`). For a page, specify a positive `limit` and, if necessary, `offset`. The `page` parameter, sorting by `requisiteId` and selecting `companyId` or `contactId` are not available.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, banks::BankRequisite};
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};

async fn accounts(client: &Client, requisite_id: Id) -> Result<Vec<BankRequisite>> {
    let api = client.crm().requisites(Owner::Company);
    api.bank_list(requisite_id, &ListParams {
        select: Some(vec!["id".into(), "requisiteId".into(), "name".into()]),
        order: Order(vec![Sort::asc("name"), Sort::asc("id")]),
        pagination: Some(Pagination { limit: Some(10), ..Default::default() }),
        ..Default::default()
    }).await
}
```

## Add a bank record

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, banks::{BankFields, BankRequisite}};

async fn add_account(client: &Client, requisite_id: Id) -> Result<BankRequisite> {
    let api = client.crm().requisites(Owner::Contact);
    let mut fields = BankFields::new("Main account");
    fields.bank_account_currency = Some("RUB".into());
    api.bank_add(requisite_id, &fields).await
}
```

When adding a record, a nonempty name of up to 255 characters is required. To update, pass at least one field. In `BankFields.extra` you can set additional fields and an explicit `null`. The values of typed fields take precedence. You cannot pass `id` or `requisiteId` in `extra`. Moving a record to another requisite is not available.

The [set of bank fields](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/index.html) depends on the preset country. Omitted values and `null` give `None`. If all selected fields are unavailable, `bank_get` accepts an empty projection `item: []`. If `name` is selected, an empty response causes `Error::Protocol`. The original record remains in `raw`. Do not log it.

In a full record, positive `id` and `requisiteId` are required. With an explicit `select`, you can omit either of them. The SDK compares the received IDs with the request parameters. An invalid shape or a mismatch gives `Error::Protocol` for the whole response.

Reads allow retries under the client policy. After HTTP 502 without a REST code, the SDK does not retry a write. Before manually retrying an add, check the list of accounts.

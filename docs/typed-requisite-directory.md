# Lists of requisites and bank accounts in REST 3.0

Enable the Cargo feature `typed` and use a REST v3 client with the `crm` scope. The `client.crm().requisite_directory()` service returns one page per call.

| SDK method | When to use | Row type |
| --- | --- | --- |
| [`list(&params)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-requisite-list-rest-v3.html) | Search the requisites of all companies and contacts, including your own companies. Administrator permissions are required | `DirectoryRequisite` |
| [`company_banks(company_id, &params)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-bank-requisite-list-rest-v3.html) | Accounts across all requisites of one company. View access to the company is required | `BankRequisite` |
| [`contact_banks(contact_id, &params)`](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-bank-requisite-list-rest-v3.html) | Accounts across all requisites of one contact. View access to the contact is required | `BankRequisite` |

## Find company requisites

In the general list, the pair `ownerTypeId` and `ownerId` identifies the owner. The type is `3` for a contact and `4` for a company. Without `select`, the server returns only `id`. The nested `addresses` and `bankRequisites` are available [when requesting the requisites of a specific owner](typed-owner-requisites.md).

`filter` contains an array of [REST 3.0 conditions and groups](https://apidocs.bitrix24.com/api-reference/rest-v3.html). The SDK sends groups with a `conditions` array unchanged. At any nesting level, you can omit the `type` key. If the key is specified, only the string `"filter"` is allowed. For any other value, including `null`, the SDK returns `Error::Params` before sending a request.

The available fields depend on the method. For example, a filter by `inn` is supported, and a filter by `name` is rejected. Sorting is available by `ownerId` and `id` in the priority order specified in `Order`.

For `ownerTypeId`, a comparison takes one number, `in` takes a nonempty array, and `between` takes two bounds in an array. Only the numbers `3` and `4` are allowed. The short form `["ownerTypeId", [3, 4]]` is equivalent to `["ownerTypeId", "in", [3, 4]]`. An invalid operand shape gives `Error::Params` before any HTTP request, including inside a group.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::crm::requisite_directory::DirectoryRequisite;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use serde_json::json;

async fn companies(client: &Client, offset: u64) -> Result<Vec<DirectoryRequisite>> {
    let params = ListParams {
        filter: Some(vec![json!(["ownerTypeId", "=", 4]), json!(["active", "=", true])]),
        select: Some(vec!["id".into(), "ownerTypeId".into(), "ownerId".into(), "name".into()]),
        order: Order(vec![Sort::asc("ownerId"), Sort::asc("id")]),
        pagination: Some(Pagination { limit: Some(25), offset: Some(offset), ..Default::default() }),
    };
    client.crm().requisite_directory().list(&params).await
}
```

## Get the accounts of an owner

Pass a positive company or contact ID and leave `ListParams.filter` equal to `None`. The SDK builds a single flat condition `["companyId","=",12]` or `["contactId","=",27]`. An outer array and additional conditions are not allowed for these methods.

You can include `requisiteId` in `select` to group accounts by requisite. The fields `companyId` and `contactId` cannot be selected. Without `select`, the set of bank fields depends on the [preset country](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/index.html). You can sort by `id`, `name` and bank fields. Sorting by `requisiteId` is not available. For the accounts of one specific requisite, use [`bank_list`](typed-bank-requisites.md).

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::banks::BankRequisite;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};

async fn accounts(client: &Client) -> Result<(Vec<BankRequisite>, Vec<BankRequisite>)> {
    let api = client.crm().requisite_directory();
    let params = ListParams {
        select: Some(vec!["id".into(), "requisiteId".into(), "bankName".into()]),
        order: Order(vec![Sort::asc("bankName"), Sort::asc("id")]),
        pagination: Some(Pagination { limit: Some(25), ..Default::default() }),
        ..Default::default()
    };
    let company = api.company_banks(Id(12), &params).await?;
    let contact = api.contact_banks(Id(27), &params).await?;
    Ok((company, contact))
}
```

## Page and errors

- For the next page, set `offset` according to the number of rows already read. Offsets from zero and a positive `limit` are allowed. The `page` parameter and a repeated sort key give `Error::Params` before any HTTP request.
- All three methods expect a `result` object with an `items` array of objects. An empty array gives an empty `Vec`. An invalid shape or an invalid ID gives `Error::Protocol` for the whole page.
- With an explicit `select`, you can omit the IDs. The selected `id`, `ownerId`, `presetId` and `requisiteId` must be positive.
- Without `select` or when `name` is selected, a bank record must contain a [nonempty account name](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-add-rest-v3.html). An omitted field, `null`, an empty string or only spaces cause an error for the whole page. The bank name `bankName` can be `null`.
- For the other optional fields, a missing value and `null` give `None`. The original row with all additional fields is available in `raw`. Do not log it.
- On REST v1, all three methods return `Error::V1Unsupported` before any HTTP request. Reads use the client retry policy, including on HTTP 502, and the [overall call timeout](call-timeout.md).

# CRM bank details in REST v1

Enable the Cargo feature `typed` and use `client.bank_details()` with a REST v1 endpoint and the `crm` scope. The types are available in `bitrix24::typed::bank_details`. Bitrix24 marks these methods as `DEPRECATED`. On a REST v3 client, each call returns `Error::V3Unsupported` with the exact method name before checking the parameters or sending a request.

One requisite of a company or contact can have several bank details. In the `ENTITY_ID` field, pass the ID of the parent [requisite](typed-requisites.md). To read, update or delete one bank record, use its own `ID`.

| SDK call | Method and parameters | Result |
| --- | --- | --- |
| `fields()` | [crm.requisite.bankdetail.fields](https://apidocs.bitrix24.com/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-fields.html) without parameters | `Fields` from `result`, a map of descriptions by field code |
| `get(id)` | [crm.requisite.bankdetail.get](https://apidocs.bitrix24.com/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-get.html) takes `id` | `BankDetail` object with the requested ID from `result` |
| `list(&params)` | [crm.requisite.bankdetail.list](https://apidocs.bitrix24.com/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-list.html) takes optional `select`, `filter`, `order` and `start` | `ListResult` with the `bank_details` array from `result` and the outer `next`, `total` |
| `add(&fields)` | [crm.requisite.bankdetail.add](https://apidocs.bitrix24.com/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-add.html) takes the `fields` object | Positive `Id` of the new record |
| `update(id, &fields)` | [crm.requisite.bankdetail.update](https://apidocs.bitrix24.com/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-update.html) takes `id` and the `fields` object | `bool` from `result`, including `false` |
| `delete(id)` | [crm.requisite.bankdetail.delete](https://apidocs.bitrix24.com/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-delete.html) takes `id` | `bool` from `result`, including `false` |

## Read one page

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::bank_details::{ListParams, ListResult, Order, Sort};
use serde_json::json;

async fn accounts(client: &Client, requisite: Id, start: Option<u64>) -> Result<ListResult> {
    let params = ListParams {
        select: Some(vec!["ID".into(), "NAME".into(), "RQ_BANK_NAME".into()]),
        filter: Some([("ENTITY_ID".into(), json!(requisite))].into_iter().collect()),
        order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
        start,
    };
    client.bank_details().list(&params).await
}
```

A page contains up to 50 records. For the first page pass `None`, for the next one pass the value of `page.next`. Stop when `next == None`. For `total`, the value `None` means that the server omitted the count, and `Some(0)` means zero matches.

With an empty or omitted `select`, the server selects all available fields. In this case, and when `ID` or `*` is selected, the SDK requires a positive ID in each row. In other selections, the ID may be absent. If the server returned `ENTITY_TYPE_ID`, only the value `8` (requisite) is allowed.

An omitted field and JSON `null` give `None`. IDs and `SORT` can arrive as numbers or decimal strings. Account numbers and bank codes remain strings with leading zeros. `RQ_BIK` and `RQ_BIC` are different fields. A record and a field description have `raw` with the original JSON, including unknown keys. Do not log bank data or `raw`.

```rust
use bitrix24::typed::bank_details::{BankDetail, SortIndex};

let row: BankDetail = serde_json::from_str(
    r#"{"RQ_ACC_NUM":"000123","RQ_BIK":"00123","SORT":"0","COMMENTS":null}"#,
)?;
assert_eq!(row.rq_acc_num.as_deref(), Some("000123"));
assert_eq!(row.rq_bik.as_deref(), Some("00123"));
assert_eq!(row.sort, Some(SortIndex(0)));
assert!(row.id.is_none() && row.comments.is_none());
# Ok::<(), serde_json::Error>(())
```

## Create and update a bank detail

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::bank_details::BankDetailFields;

async fn create(client: &Client, requisite: Id) -> Result<Id> {
    let mut fields = BankDetailFields::new(requisite, "Main account");
    fields.rq_bank_name = Some("Example Bank".into());
    client.bank_details().add(&fields).await
}

async fn rename(client: &Client, id: Id) -> Result<bool> {
    let fields = BankDetailFields {
        name: Some("Reserve account".into()),
        ..Default::default()
    };
    client.bank_details().update(id, &fields).await
}
```

For `add`, pass a positive `ENTITY_ID` and a nonempty `NAME`. In the example response of `fields`, `NAME` has `isRequired: false`, but in the `add` contract the name is required. If you specify `COUNTRY_ID`, choose the country of the parent requisite's preset. The SDK checks that the ID is positive. The SDK does not request the preset itself.

For `update`, specify at least one change. The field list of this method includes neither `ENTITY_ID` nor `COUNTRY_ID`, so the SDK accepts them only on creation.

In `extra` you can pass additional fields and an explicit `null`. The SDK sends this value to the server. The effect depends on the field, and clearing is not guaranteed. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. The SDK checks the case of known codes, the types and the [string length limits](https://apidocs.bitrix24.com/api-reference/crm/field-length-limits.html) in characters. `ID`, `ENTITY_TYPE_ID`, and the dates and authors of creation and modification are read-only. Parameter errors give `Error::Params` before any HTTP request. An invalid `result` shape, an ID mismatch in `get` and a conflict between `result` and `error` give `Error::Protocol`.

## Retries

Reads through `fields`, `get` and `list` use `CallOptions::idempotent()`. On a dropped connection, an attempt timeout or HTTP 502 without an API code, the client can retry a read. After such a failure, `add`, `update` and `delete` are not retried automatically. Check the result with `get` or `list` before a manual retry. On an explicit rejection, for example `QUERY_LIMIT_EXCEEDED`, the client can retry a write within the number of attempts.

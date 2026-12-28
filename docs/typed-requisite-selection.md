# Requisite selection in a deal in REST 3.0

Enable the Cargo feature `typed`. [Requisite selection](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/index.html) requires a REST v3 client and the `crm` scope. Reading requires permission to view the deal, writing requires permission to update it. In all four methods, `id` is the positive deal ID.

| Party to the deal | Read the selection | Replace the selection | Who owns the requisite |
| --- | --- | --- | --- |
| Client | [deal_client_get](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-client-requisite-get-rest-v3.html) | [deal_client_set](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-client-requisite-set-rest-v3.html) | The company or contact linked to the deal |
| My company | [deal_company_get](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-my-company-requisite-get-rest-v3.html) | [deal_company_set](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-my-company-requisite-set-rest-v3.html) | The selling company from the deal's `myCompanyId` |

## Read the selection

With `GetParams::new(Id(42))`, the SDK sends `{"id":42}` and gets both fields. In `select` you can specify only `requisiteId` and `bankRequisiteId`. If you need one ID, request only that one.

All four methods read `SelectedRequisites` from `result.item`. Positive IDs in the form of numbers and decimal strings become `Some(Id)`. The value `null` means that the selection is cleared. Both it and a field that was not requested give `None`. You can tell them apart by the original object `raw`, which also keeps additional fields. Do not log it.

```rust
use bitrix24::{Id, unwrap_key};
use bitrix24::typed::crm::selection::{SelectedRequisites, SelectionFields};
use serde_json::json;

let item: SelectedRequisites = serde_json::from_str(r#"{"bankRequisiteId":null}"#)?;
assert_eq!(item.bank_requisite_id, None);
assert_eq!(unwrap_key(&item.raw, "bankRequisiteId").unwrap().get(), "null");
assert!(unwrap_key(&item.raw, "requisiteId").is_none());

let mut fields = SelectionFields::new(Id(17));
assert_eq!(serde_json::to_value(fields)?, json!({"requisiteId":17}));
fields.bank_requisite_id = Some(Id(0));
assert_eq!(serde_json::to_value(fields)?, json!({"requisiteId":17,"bankRequisiteId":0}));
# Ok::<(), serde_json::Error>(())
```

## Replace or clear the selection

Both write methods replace **the whole pair**. In the `fields` object, `requisiteId` is required. In `bankRequisiteId`, specify an account that belongs to the selected requisite. With `None`, the SDK omits the key. With `Some(Id(0))`, it sends zero. In both cases, the server clears the account selection. To clear both selections, pass `SelectionFields::new(Id(0))`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::selection::{SelectedRequisites, SelectionFields};
use bitrix24::typed::restv3::GetParams;

async fn read(client: &Client, deal: Id) -> Result<(SelectedRequisites, SelectedRequisites)> {
    let api = client.crm().selection();
    let customer = api.deal_client_get(&GetParams::new(deal)).await?;
    let bank = GetParams { select: Some(vec!["bankRequisiteId".into()]), ..GetParams::new(deal) };
    let seller = api.deal_company_get(&bank).await?;
    Ok((customer, seller))
}

async fn select_client(client: &Client, deal: Id, requisite: Id, bank: Id) -> Result<SelectedRequisites> {
    let fields = SelectionFields { bank_requisite_id: Some(bank), ..SelectionFields::new(requisite) };
    client.crm().selection().deal_client_set(deal, &fields).await
}

async fn clear_seller(client: &Client, deal: Id) -> Result<SelectedRequisites> {
    client.crm().selection().deal_company_set(deal, &SelectionFields::new(Id(0))).await
}
```

On REST v1, the SDK returns `Error::V1Unsupported` before any HTTP request. A zero deal ID, an unknown field in `select` or an attempt to select an account with a zero `requisiteId` gives `Error::Params`. If the response lacks a requested key, an ID is zero, or the written pair differs from the sent one with clearing taken into account, the SDK returns `Error::Protocol`.

After HTTP 502 without an API code, the client retries only reads, within the configured number of attempts. If the outcome of a write is unknown, first read the current pair with the corresponding `get` method.

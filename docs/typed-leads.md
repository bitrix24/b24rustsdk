# CRM leads in REST 3.0

Enable the `typed` Cargo feature and use `client.crm()` with an endpoint of the form `/rest/api/…/` and the `crm` scope. With a REST v1 endpoint, all five methods return `Error::V1Unsupported` before any HTTP request. The methods send JSON over POST without the `.json` suffix.

| SDK method | REST method and parameters | Result in `bitrix24::Result` |
| --- | --- | --- |
| `lead_get(&params)` | [crm.lead.get](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-get-rest-v3.html) takes `id` and an optional `select` | `Lead` from `result.item` |
| `lead_list(&params)` | [crm.lead.list](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-list-rest-v3.html) takes optional `select`, `filter`, `order`, `pagination` | `Vec<Lead>` from `result.items` |
| `lead_add(&fields)` | [crm.lead.add](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-add-rest-v3.html) takes a `fields` object with a required `title` | Positive `Id` from `result.id` |
| `lead_update(id, &fields)` | [crm.lead.update](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-update-rest-v3.html) takes `id` and `fields` with the changes | `bool` from `result.result`, including `false` |
| `lead_delete(id)` | [crm.lead.delete](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) takes `id` | `bool` from `result.result`, including `false` |

## Read a lead and the first page

Without `select`, the server returns only `id`. If you set a list of fields, include `id` in it when you need it. On reads, the SDK checks that `id` is present if you selected it and, in `lead_get`, that it matches the `id` you passed. A numeric ID and its decimal form in a string are both read as `bitrix24::Id`. Pass a positive ID in the request.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::leads::Lead;
use bitrix24::typed::restv3::{GetParams, ListParams, Order, Pagination, Sort};
use serde_json::json;

async fn details(client: &Client, id: Id) -> Result<Lead> {
    client.crm().lead_get(&GetParams {
        select: Some(vec!["id".into(), "title".into(), "assignedBy.firstName".into()]),
        ..GetParams::new(id)
    }).await
}

async fn first_page(client: &Client) -> Result<Vec<Lead>> {
    client.crm().lead_list(&ListParams {
        select: Some(vec!["id".into(), "title".into(), "stageId".into()]),
        filter: Some(vec![json!(["stageId", "=", "NEW"])]),
        order: Order(vec![Sort::desc("createdTime"), Sort::asc("id")]),
        pagination: Some(Pagination { page: Some(1), limit: Some(50), ..Default::default() }),
    }).await
}
```

One call returns one page without a total count. Use `page` starting from one or `offset` starting from zero. If both are passed, the server uses `page`. The default `limit` is 50, and the maximum is 1,000. A page shorter than the effective limit ends the pagination.

In `Lead`, omitted fields and JSON `null` become `None`. The values `false`, zero and empty lists are preserved. With `select: Some(vec![])`, a row can arrive as `[]`. The full JSON of the record, including related objects and user fields, stays in `raw`. It can contain personal data. Do not log it.

## Find leads by part of an address

Mask search is available since version 0.1.0. In `filter`, pass a condition with the `like` operator and a lead address field, for example `address.city`. Letter case is ignored.

| Mask | What it finds |
| --- | --- |
| `York%` | "York" and "Yorktown", but not "New York" |
| `%york` | "York" and "New York" |
| `Test_1` | "TestA1" and "Test_1": `_` stands for exactly one character |
| `Test\_1` | Only "Test_1": `\` removes the special meaning of `%`, `_` and `\` |
| `%` | All leads, including those without an address |

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::restv3::{ListParams, Pagination};
use serde_json::json;

async fn find_by_city(client: &Client, mask: &str, ids: &[u64]) -> Result<Vec<Id>> {
    let leads = client.crm().lead_list(&ListParams {
        select: Some(vec!["id".into()]),
        filter: Some(vec![json!(["id", "in", ids]), json!(["address.city", "like", mask])]),
        pagination: Some(Pagination { limit: Some(1000), ..Default::default() }),
        ..Default::default()
    }).await?;
    Ok(leads.into_iter().filter_map(|lead| lead.id).collect())
}
```

- Without `pagination`, the portal returns at most 50 leads, even if more match. With `limit: Some(1000)`, one page is enough, because all `in` lists of one filter can hold up to 1,000 values together. Split a longer list of IDs into several requests.
- The portal determines which fields support `like`. This list can change independently of the SDK version. Check it in the [filter reference](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-list-rest-v3.html) and among the [lead fields](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/fields-lead.html).
- The SDK passes the mask unchanged. If the portal rejects the request, the SDK returns `Error::Api` with the original code and does not retry the request without the filter. In a check on December 23, 2026, the portal answered HTTP 400 to `like` on `title` with the code `BITRIX_REST_V3_EXCEPTION_UNKNOWNFILTEROPERATOREXCEPTION`, and to an empty mask with the code `BITRIX_REST_V3_EXCEPTION_INVALIDFILTEREXCEPTION`.
- If a user enters the text for the mask, put `\` before each `\`, `%` and `_`. Otherwise they act as part of the mask.
- The webhook or application needs the `crm` scope. The response includes only the leads that can be read by the user on whose behalf the request is made.
- If [leads are turned off](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/lead-mode/index.html) in CRM, any `crm.lead.*` method from this section returns HTTP 403 with the code `BITRIX_REST_V3_EXCEPTION_ACCESSDENIEDEXCEPTION`, even for an administrator.

A ready-made project with the dependency from crates.io is in [examples/lead-address-search](https://github.com/bitrix24/b24rustsdk/tree/main/examples/lead-address-search).

## Create and update a lead

The [lead field reference](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/fields-lead.html) lists the writable fields. Use `stageId` for the stage and, when reading, `stageSemanticId` for the stage group. The `closed` and `taxValue` fields are not available in `get` and `list`. The `companyTitle` field sets the text in the lead card, and `companyId` links the lead to a CRM company.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::FieldValueInput;
use bitrix24::typed::crm::leads::{LeadFields, UtmInput};

async fn create(client: &Client) -> Result<Id> {
    let fields = LeadFields {
        opened: Some(false),
        email: Some(vec![FieldValueInput {
            value_type_id: Some("WORK".into()),
            value: "example@example.invalid".into(),
        }]),
        utm: Some(UtmInput { source: Some("example".into()), ..Default::default() }),
        ..LeadFields::new("Website inquiry")
    };
    client.crm().lead_add(&fields).await
}

async fn clear_email(client: &Client, id: Id) -> Result<bool> {
    let fields = LeadFields {
        email: Some(vec![]),
        ..Default::default()
    };
    client.crm().lead_update(id, &fields).await
}
```

- On creation, the SDK requires a non-empty title of up to 255 characters. On update, an empty `title` can return `true` without changing the title. The `opportunity` amount must be finite and nonnegative. To enter the amount manually, set `is_manual_opportunity: Some(true)`.
- `None` omits the field. A supplied `contactsId`, `phone`, `email`, `web` or `im` list replaces the current values. An empty list clears them. For user fields and for an explicit JSON `null` in fields that allow it, use `LeadFields::extra`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence.
- Reads use `CallOptions::idempotent()`. A write is not retried after a dropped connection, a timeout or HTTP 5xx without a REST code. An explicit `QUERY_LIMIT_EXCEEDED` rejection can be retried within the attempt limit. If the outcome is ambiguous, check the state of the lead before you retry manually.

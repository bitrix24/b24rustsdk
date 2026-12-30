# Updating a deal and deleting CRM records in REST 3.0

Enable the `typed` Cargo feature and use `client.crm()` with a REST 3.0 endpoint of the form `/rest/api/…/`. You need the `crm` scope and permission to change or delete the record in question.

| SDK call | REST 3.0 method | POST body |
| --- | --- | --- |
| `deal_update(id, &fields)` | [crm.deal.update](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-update-rest-v3.html) | `{"id":42,"fields":{"opened":false}}` |
| `deal_delete(id)` | [crm.deal.delete](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) | `{"id":42}` |
| `contact_delete(id)` | [crm.contact.delete](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) | `{"id":42}` |
| `company_delete(id)` | [crm.company.delete](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) | `{"id":42}` |

All four methods take the positive `bitrix24::Id` of the record and send it as a number. For a REST v1 endpoint, the SDK returns `Error::V1Unsupported`. For a zero ID on REST 3.0, it returns `Error::Params`. In both cases, no HTTP request is sent.

## Update a deal

```no_run
use bitrix24::typed::crm::DealFields;
use bitrix24::{Client, Id, Result};

async fn move_to_default_pipeline(client: &Client, deal_id: Id) -> Result<bool> {
    let fields = DealFields {
        category_id: Some(Id(0)),
        stage_id: Some("NEW".into()),
        opened: Some(false),
        ..Default::default()
    };
    client.crm().deal_update(deal_id, &fields).await
}
```

- `None` omits the field. The existing value is kept. Explicit `false`, zero and an empty string are passed. In the [deal fields](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/fields-deal.html), the value `categoryId: 0` stands for the general category (pipeline).
- For additional fields, use `DealFields::extra`. For example, `fields.extra.insert("companyId".into(), serde_json::Value::Null)` removes the link to the company, and `fields.extra.insert("contactsId".into(), serde_json::json!([]))` clears the list of contacts. If the same key is set both in a typed field and in `extra`, the typed value takes precedence.
- When you move a deal, pass `categoryId` and `stageId` of the new category together. A stage change can start automation. If you pass only a stage from another category, the server can return `true` and keep the deal in its previous stage. An empty `fields` object or an empty `title` can also give `true` without changes.
- To check the result, call `deal_get` with the set of fields you need. In a deal that was read, omitted fields and JSON `null` are represented as `None`. The original record is available through `Deal.raw` and can contain personal data. Do not log it.

## Delete a record

```no_run
use bitrix24::{Client, Id, Result};

async fn remove_contact(client: &Client, contact_id: Id) -> Result<bool> {
    client.crm().contact_delete(contact_id).await
}
```

According to the [deletion contract](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html), a successful response has the form `{"result":{"result":true}}`. For updates and deletions, the SDK returns `bitrix24::Result<bool>` and preserves a nested `false` as `Ok(false)`. Only `Ok(true)` confirms the deletion. A missing flag, a flat `{"result":true}`, `null`, an array and a string instead of a boolean value lead to `Error::Protocol`. If the server reported that the record was not found, the SDK keeps the REST error and its code in `Error::Api`.

## Retries

All four calls use the client's standard write policy. After a dropped connection or HTTP 502 without a REST code, the client does not retry the request automatically. On an explicit `QUERY_LIMIT_EXCEEDED` rejection, a retry is possible within the attempt budget. Before you retry manually, check the current state of the record.

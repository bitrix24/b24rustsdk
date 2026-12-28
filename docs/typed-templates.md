# CRM document templates in REST v1

Enable the `typed` Cargo feature. The methods are available through `client.templates()`, the types are in `bitrix24::typed::templates`. You need a REST v1 endpoint, the `crm` scope and permission to modify document generator templates. To work with a specific template, you need permissions for it. Computing fields also requires access to the source CRM item. On a REST v3 endpoint, the SDK returns `Error::V3Unsupported` before sending the request.

## Methods

The table lists the JSON keys and the successful result inside `bitrix24::Result`. The links lead to the official reference.

| SDK call | REST v1 method | Request | Response |
| --- | --- | --- | --- |
| `get(id)` | [crm.documentgenerator.template.get](https://apidocs.bitrix24.com/api-reference/crm/document-generator/templates/crm-document-generator-template-get.html) | `id` | `Template` from `result.template` |
| `list(&params)` | [crm.documentgenerator.template.list](https://apidocs.bitrix24.com/api-reference/crm/document-generator/templates/crm-document-generator-template-list.html) | Optional `select`, `filter`, `order`, `start` | `ListResult` from `result.templates` and the outer `next`, `total` |
| `fields(&params)` | [crm.documentgenerator.template.getfields](https://apidocs.bitrix24.com/api-reference/crm/document-generator/templates/crm-document-generator-template-get-fields.html) | `id`, numeric `entityTypeId`, optional `entityId` and `values` | `Fields` with computed values from `result.templateFields` |
| `add(&fields)` | [crm.documentgenerator.template.add](https://apidocs.bitrix24.com/api-reference/crm/document-generator/templates/crm-document-generator-template-add.html) | `fields` with the name, file, numerator, region and bindings | Created `Template` from `result.template` |
| `update(id, &fields)` | [crm.documentgenerator.template.update](https://apidocs.bitrix24.com/api-reference/crm/document-generator/templates/crm-document-generator-template-update.html) | `id`, `fields` object with the changes | Saved `Template` from `result.template` |
| `delete(id)` | [crm.documentgenerator.template.delete](https://apidocs.bitrix24.com/api-reference/crm/document-generator/templates/crm-document-generator-template-delete.html) | `id` | `()` only for an explicit `"result": null` |

## Reading

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::templates::{EntityTypeId, Fields, FieldsParams, ListParams, ListResult, Order, Sort};

async fn page(client: &Client) -> Result<ListResult> {
    client.templates().list(&ListParams {
        select: Some(vec!["name".into(), "users".into(), "entityTypeId".into()]),
        order: Order(vec![Sort::asc("sort"), Sort::desc("id")]),
        start: Some(0),
        ..Default::default()
    }).await
}

async fn for_deal(client: &Client, template: Id, deal: Id) -> Result<Fields> {
    let mut params = FieldsParams::new(template, EntityTypeId::DEAL);
    params.entity_id = Some(deal);
    client.templates().fields(&params).await
}
```

- In `result.templates`, the key is a string ID. The SDK returns `Vec<(Id, Template)>` in response order. The key is kept separately, even if `select` excluded the `id` field. A zero key, duplicate IDs and a mismatch with the ID in the record lead to `Error::Protocol`. An empty page may be `[]` or `{}`. A non-empty array is rejected.
- A page holds up to 50 records. Pass the `next` offset in `start` if it is present. A zero counter is preserved as `Some(0)`. The sequence of fields in `Order` sets the sort priority. To filter by bindings, use the `entityTypeId` or `=entityTypeId` key.
- Template binding codes are stored as strings. They include `"2"`, `"2_category_0"`, `"177_1"` and provider names. In a list, `users` arrives as an array of codes (`Users::Codes`), in a single record as an object (`Users::ByCode`). You can request both fields explicitly in `select`.
- `fields` computes values for the selected CRM type. The `values` object passes substitutions without changing the item. In `Fields.fields`, the key is the field code. `TemplateField.value` can contain a string or an array of options with a boolean `selected`.
- A missing value and JSON `null` in optional fields give `None`. The original JSON is available in `Template.raw` and `TemplateField.raw`. The `get`, `add` and `update` responses require a positive ID. When you access a template by ID, the response must match it.
- Do not log `raw`, the file content, computed fields or the `download` and `downloadMachine` links. The links may contain authorization parameters. The SDK does not download the file automatically.

## Create through JSON and update partially

The following example creates an inactive template for one user. `TemplateFile::from_bytes` takes the name and bytes of a DOCX and encodes them as standard padded base64. The SDK sends them as `fields.file = [name, base64]`. This format is confirmed on a portal. Like `Upload::base64_file`, the method returns `Error::Params` without a request if the bytes are empty, if the name is empty or contains control characters, or if the name and encoded content exceed 16 MiB, the default `Upload` limit. `TemplateFile::new` still accepts a ready base64 string without a data URL prefix.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::templates::{Template, TemplateFields, TemplateFile, YesNo};

async fn add(client: &Client, numerator: Id, user: Id, docx: &[u8]) -> Result<Template> {
    let file = TemplateFile::from_bytes("example.docx", docx)?;
    let mut fields = TemplateFields::new("Trial contract", file, numerator, "ru", vec!["2".into()]);
    fields.users = Some(vec![format!("U{user}")]);
    fields.active = Some(YesNo::No);
    client.templates().add(&fields).await
}

async fn replace_file(client: &Client, id: Id, docx: &[u8]) -> Result<Template> {
    let patch = TemplateFields {
        file: Some(TemplateFile::from_bytes("example.docx", docx)?),
        ..Default::default()
    };
    client.templates().update(id, &patch).await
}

async fn rename(client: &Client, id: Id) -> Result<Template> {
    let patch = TemplateFields {
        name: Some("Delivery contract".into()),
        timezone: Some(None),
        ..Default::default()
    };
    client.templates().update(id, &patch).await
}
```

On update, `None` omits the field, so you do not need to send the file again to rename a template. For `timezone` and `title_pattern`, the value `Some(None)` sends JSON `null` and resets the setting. `Some(Some(value))` sends a string. The `users` and `entityTypeId` lists replace the bindings if valid values remain after server processing. An empty list does not clear the bindings.

## Upload through multipart

With the additional `multipart` Cargo feature, the `add_multipart` and `update_multipart` methods accept a regular `bitrix24::Upload`. Pass only `fields[...]` fields in the form. The `update_multipart(id, form)` method adds the top-level `id` itself. Both methods reject extraneous top-level keys and binary `Upload::file` parts before any HTTP request. The server reads `fields[file]` only as a name and base64 pair and responds with HTTP 400 to a binary part, so the general `call_multipart` also rejects `Upload::file` for `crm.documentgenerator.template.add` and `crm.documentgenerator.template.update`. For other methods, such as `disk.*`, binary parts are sent as before. To send a DOCX, use `base64_file`, which creates two text fields, `fields[file][0]` and `fields[file][1]`. `Upload` does the encoding. See the [upload format check](acceptance.md) and the [example with both formats](../examples/acceptance/files.rs).

```no_run
# #[cfg(feature = "multipart")]
async fn upload(client: &bitrix24::Client, bytes: Vec<u8>, numerator: bitrix24::Id, user: bitrix24::Id)
    -> bitrix24::Result<bitrix24::typed::templates::Template>
{
    let form = bitrix24::Upload::new()
        .field("fields[name]", "Trial contract")
        .field("fields[active]", "N")
        .field("fields[region]", "ru")
        .field("fields[numeratorId]", numerator.to_string())
        .field("fields[users][0]", format!("U{user}"))
        .field("fields[entityTypeId][0]", "2")
        .base64_file("fields[file]", "example.docx", bytes);
    client.templates().add_multipart(form).await
}
```

## Deletion and retries

If the template has documents, the server keeps the record with `isDeleted = "Y"` and deletes the file. `get` may return such a template. By default, `list` excludes deleted records. If there are no related documents, the server deletes the template physically. A missing `result` key and the values `false`, `true`, `[]` and `{}` do not confirm deletion in this interface.

The `get`, `list` and `fields` reads use `CallOptions::idempotent()`. After a dropped connection or HTTP 502 without a REST code, writes are not retried. The SDK does not change the upload format on an error. Within the attempt budget, a retry is possible after an explicit `QUERY_LIMIT_EXCEEDED` or an OAuth refresh on `401 expired_token`. If the outcome of a creation is uncertain, check the list by a unique name before a manual retry.

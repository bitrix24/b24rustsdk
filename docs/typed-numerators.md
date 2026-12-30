# CRM document numerators in REST v1

Enable the `typed` Cargo feature and use `client.numerators()` with a REST v1 endpoint. The types are available in `bitrix24::typed::numerators`. The [CRM numerator methods](https://apidocs.bitrix24.com/api-reference/crm/document-generator/numerator/index.html) require the `crm` scope and permission to change document generator templates. With a REST v3 endpoint, all five methods return `Error::V3Unsupported` before sending a request.

| SDK call | Method and JSON parameters | Successful result |
| --- | --- | --- |
| `get(id)` | [crm.documentgenerator.numerator.get](https://apidocs.bitrix24.com/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-get.html) takes `id` | `Numerator` from `result.numerator` |
| `list(&params)` | [crm.documentgenerator.numerator.list](https://apidocs.bitrix24.com/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-list.html) takes an optional `start` | `ListResult` with records from `result.numerators` |
| `add(&fields)` | [crm.documentgenerator.numerator.add](https://apidocs.bitrix24.com/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-add.html) requires `fields.name` and `fields.template`, allows `fields.settings` | `Numerator` from `result.numerator` |
| `update(id, &fields)` | [crm.documentgenerator.numerator.update](https://apidocs.bitrix24.com/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-update.html) takes `id` and a `fields` object with the changes | `Numerator` directly from `result` |
| `delete(id)` | [crm.documentgenerator.numerator.delete](https://apidocs.bitrix24.com/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-delete.html) takes `id` | `()` only for an explicit `"result": null` |

## Read all pages

The server returns up to 50 records per request. The top-level `total` field covers only the current page and can be absent. The method does not return a `next` cursor. When the array has exactly 50 records, the SDK computes `next_start` as the current offset plus 50. A short or empty page ends the pagination. If the number of records is a multiple of 50, one more request is needed.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::numerators::{ListParams, Numerator};

async fn all(client: &Client) -> Result<Vec<Numerator>> {
    let api = client.numerators();
    let mut rows = Vec::new();
    let mut params = ListParams::default();
    loop {
        let page = api.list(&params).await?;
        rows.extend(page.numerators);
        let Some(start) = page.next_start else { break };
        params.start = Some(start);
    }
    Ok(rows)
}
```

The SDK reads `id` as a number or a decimal string and sends it as a number. For `get`, `update` and `delete`, specify a positive `bitrix24::Id`. In the `get` and `update` response, the identifier must match the requested one, and `add` must return a positive identifier.

Omitted record fields and JSON `null` become `None`. For example, `code` can be absent in a list, and `length` and `padString` can be absent in the counter settings. The values `0`, `false` and empty strings are preserved. The original JSON of each record and of the nested settings is available in `raw`. Do not log it.

If PHP returned empty settings as `"settings": []`, the SDK reads them in the same way as `"settings": {}`. In both cases, `settings` contains a `Settings` object with `sequence: None`, and `settings.raw` keeps the original JSON. A non-empty array, for example `"settings": [1]`, causes `Error::Protocol`.

## Create a numerator

`NumeratorFields::new` sets the name and the number template. On creation, the SDK rejects empty and whitespace-only values of these fields. The `{NUMBER}` placeholder stands for the counter value. In the example, numbering starts at 100, the number is padded with zeros to six digits, and the counter resets every month.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::numerators::{
    Numerator, NumeratorFields, ResetPeriod, SequenceInput, SettingsInput,
};

async fn create(client: &Client) -> Result<Numerator> {
    let sequence = SequenceInput {
        start: Some(100),
        step: Some(1),
        length: Some(6),
        pad_string: Some("0".into()),
        periodic_by: Some(ResetPeriod::Month),
        timezone: Some("Europe/Moscow".into()),
        is_direct_numeration: Some(false),
    };
    let fields = NumeratorFields {
        settings: Some(SettingsInput { sequence }),
        ..NumeratorFields::new("Invoices", "INV-{NUMBER}")
    };
    client.numerators().add(&fields).await
}
```

`SettingsInput::sequence` is passed under the key `fields.settings.Bitrix_Main_Numerator_Generator_SequentNumberGenerator`. In the response, the settings are available through `Numerator::settings` and `Settings::sequence`. The periods `Day`, `Month`, `Year` correspond to the strings `day`, `month`, `year`. To turn off the reset, pass `ResetPeriod::Disabled` (empty string). When read, a disabled reset can arrive as `null`. An unfamiliar period is read as `ResetPeriod::Unknown`, and the original string stays in `raw`. `Unknown` cannot be written: the SDK returns an error before sending the request.

## Change the number template

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::numerators::{Numerator, NumeratorFields};

async fn change_template(client: &Client, id: Id) -> Result<Numerator> {
    let fields = NumeratorFields {
        template: Some("BILL-{NUMBER}".into()),
        ..Default::default()
    };
    client.numerators().update(id, &fields).await
}
```

The value `None` omits the field when sending. For additional fields, use `NumeratorFields::extra`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence.

Before deletion, check the linked document templates. Several templates can use a shared counter. After deletion, the templates keep the previous `numeratorId`, and for new documents the system uses the default numerator if it is available. The numbers of documents already created are kept.

## Errors and retries

The reads `get` and `list` use `CallOptions::idempotent()`. After a dropped connection or HTTP 5xx without a REST code, the client does not retry `add`, `update` and `delete`. An explicit `QUERY_LIMIT_EXCEEDED` rejection can be retried within the attempt limit. If the REST code is empty, the details are available in `err.api()` through the `description` field. If the outcome of a write is ambiguous, check the state of the numerator before you retry manually.

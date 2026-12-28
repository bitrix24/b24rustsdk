# Requisite presets in REST 3.0

Enable the Cargo feature `typed`. [Reading presets](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/index.html) requires a REST v3 client, the `crm` scope and permission to view companies or contacts. Select `Owner::Company` or `Owner::Contact`. Only the `is_default` flag depends on the owner type. One preset can be the default for companies and a regular one for contacts.

## Get a preset or a list

[preset_get](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-preset-get-rest-v3.html) takes only a positive preset ID. The SDK sends `{"id":7}` and reads `Preset` from `result.item`. An inactive preset is not available. When creating a requisite, use `preset.id` as `presetId`.

[preset_list](https://apidocs.bitrix24.com/api-reference/crm/rest-v3/requisites/crm-entity-requisite-preset-list-rest-v3.html) returns all active presets from `result.items` in one call. With `ListParams::default()`, the client sends `{}`. The server sorts by ascending `sort`, then `id`. You can set `order` by one or both keys without repeats. The SDK preserves the key priority and sends the directions `asc` and `desc` in lowercase. Leave `filter`, `select` and `pagination` equal to `None`, even if you want to pass empty values.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, presets::Preset};
use bitrix24::typed::restv3::{ListParams, Order, Sort};

async fn company_preset(client: &Client, id: Id) -> Result<Preset> {
    client.crm().requisites(Owner::Company).preset_get(id).await
}

async fn contact_presets(client: &Client) -> Result<Vec<Preset>> {
    let params = ListParams {
        order: Order(vec![Sort::asc("sort"), Sort::desc("id")]),
        ..Default::default()
    };
    client.crm().requisites(Owner::Contact).preset_list(&params).await
}
```

## Parse the set of fields

In a list, each preset has `countryId`. In a `preset_get` response it may be absent, and then `country_id` is `None`. The SDK reads IDs from numbers and decimal strings. The `fields` vector preserves the display order in the requisite form.

- `FieldKind::RequisiteField` gives in `name` the field name for creating and updating a requisite.
- `FieldKind::Address` denotes addresses. The `name` of this entry is empty.
- `FieldKind::UserField` denotes a user field.
- `FieldKind::Unknown` denotes a kind that does not exist in this SDK version. See its name in `raw`.

An empty `title` means the standard label. The `in_short_list` flag controls whether the field is shown in the short form. In both `Preset` and `PresetField`, the `extra` property contains additional fields, and `raw` keeps the original JSON of the object. Do not log them.

```rust
use bitrix24::Id;
use bitrix24::typed::crm::requisites::presets::{FieldKind, Preset};

let preset: Preset = serde_json::from_str(r#"{
    "id":"7", "name":"Example", "isDefault":true, "sort":510,
    "fields":[
        {"name":"inn","kind":"requisiteField","title":"","inShortList":true,"sort":10},
        {"name":"","kind":"address","title":"","inShortList":false,"sort":20,"custom":true}
    ],
    "revision":2
}"#)?;
assert_eq!(preset.id, Id(7));
assert_eq!(preset.fields[0].name, "inn");
assert_eq!(preset.fields[1].kind, FieldKind::Address);
assert_eq!(preset.fields[1].extra["custom"], true);
assert_eq!(preset.extra["revision"], 2);
# Ok::<(), serde_json::Error>(())
```

On REST v1, both methods return `Error::V1Unsupported` before sending a request. Invalid parameters give `Error::Params`. If the response shape is invalid, a required field is omitted or the preset ID does not match the request, the SDK returns `Error::Protocol`. After HTTP 502 without an API code, the client can retry a read within the configured number of attempts.

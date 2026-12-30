# Requisite preset fields in REST v1

Enable the `typed` feature and call `client.preset_fields()` on a REST v1 client with the `crm` scope. A field has its own ID only within a preset. In `PresetFieldKey::new(Id(27), Id(3))`, the first number identifies the preset, and the second one identifies the field. The server receives `{"preset":{"ID":27},"ID":3}`.

The methods [get](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-get.html) and [list](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-list.html) are deprecated. If you need only the set of fields in a preset, use [reading a preset in REST 3.0](typed-requisite-presets.md). Getting field IDs still requires REST v1.

## Read the set of fields in a preset

| Operation | REST parameters | What the SDK returns |
| --- | --- | --- |
| [fields](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-fields.html) | `{}` | `Fields` with attribute descriptions from the `result` object |
| [available_to_add](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-available-to-add.html) | `preset.ID` | `AvailableFields.codes` from the `result` array of strings. An empty array means that there is nothing to add |
| [list](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-list.html) | `preset.ID` | `Vec<PresetField>` in response order |
| [get](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-get.html) | `preset.ID`, `ID` | One `PresetField` record from the `result` object. The SDK compares the ID with the request |

Both lists arrive in full. After individual fields are deleted, `list` can return an object with numeric keys instead of an array. These keys denote positions. To change a field, use its `ID`. Empty `[]` and `{}` in `list` give an empty vector.

In the example, a local server simulates a preset with one field at position 5. For this field, `list` returned an empty `FIELD_TITLE`, and `get` substituted the standard label.

```rust
use bitrix24::{Client, Id};
use bitrix24::typed::preset_fields::{PresetFieldKey, SortIndex};
# use serde_json::json;
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# let server = MockServer::start().await;
# for (action, result) in [
#     ("fields", json!({"FIELD_NAME":{"type":"string","isRequired":true}})),
#     ("availabletoadd", json!(["RQ_EMAIL"])),
#     ("list", json!({"5":{"ID":"3","FIELD_NAME":"RQ_INN","FIELD_TITLE":"","SORT":"0"}})),
#     ("get", json!({"ID":3,"FIELD_NAME":"RQ_INN","FIELD_TITLE":"INN"})),
# ] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.preset.field.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
# let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
#     .allow_http_loopback().no_proxy().build()?;
let api = client.preset_fields();
let preset = Id(27);
let descriptions = api.fields().await?;
assert_eq!(descriptions["FIELD_NAME"].is_required, Some(true));
let available = api.available_to_add(preset).await?;
assert_eq!(available.codes, ["RQ_EMAIL"]);
let rows = api.list(preset).await?;
assert_eq!(rows[0].id, Some(Id(3)));
assert_eq!(rows[0].sort, Some(SortIndex(0)));
assert_eq!(rows[0].field_title.as_deref(), Some(""));
let key = PresetFieldKey::new(preset, rows[0].id.unwrap());
let field = api.get(key).await?;
assert_eq!(field.field_title.as_deref(), Some("INN"));
# Ok(())
# }
```

In responses, `ID` and `SORT` can be numbers or decimal strings. A configured field requires a positive `ID` and the code `FIELD_NAME`. A missing value and `null` in optional attributes give `None`. See the original JSON in `raw` of a record, an attribute description or the list of available codes. Do not log it.

## Configure a field

| Operation | REST parameters | Result |
| --- | --- | --- |
| [add](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-add.html) | `preset.ID`, `fields` | Positive `Id` of the added field |
| [update](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-update.html) | `preset.ID`, `ID`, `fields` | `bool`, the value `false` means that the change was not performed |
| [delete](https://apidocs.bitrix24.com/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-delete.html) | `preset.ID`, `ID` | `bool`, the value `false` means that the field remained in the preset |

To add a field, choose an `RQ_…` or `UF_…` code from `available_to_add`. A user field must already exist. When updating, pass `FIELD_NAME`, even if you change only the label. Only the properties that are set go into `fields`. An empty `FIELD_TITLE` restores the standard label. When a field is added, the server assigns `SORT` the value 500 by default. The deprecated flag `IN_SHORT_LIST` accepts `Y` and `N`.

The example adds a field on a local simulator, changes its label and deletes only the added field from the preset.

```rust
use bitrix24::{Client, Id};
use bitrix24::typed::preset_fields::{FieldValues, PresetFieldKey, YesNo};
# use serde_json::json;
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# let server = MockServer::start().await;
# for (action, result) in [("add", json!(9)), ("update", json!(true)), ("delete", json!(true))] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.preset.field.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
# let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
#     .allow_http_loopback().no_proxy().build()?;
let api = client.preset_fields();
let preset = Id(27);
let mut fields = FieldValues::new("RQ_EMAIL");
fields.field_title = Some("For invoices".into());
fields.sort = Some(0);
fields.in_short_list = Some(YesNo::No);
let id = api.add(preset, &fields).await?;
let key = PresetFieldKey::new(preset, id);
let mut patch = FieldValues::new("RQ_EMAIL");
patch.field_title = Some(String::new());
assert!(api.update(key, &patch).await?);
assert!(api.delete(key).await?);
# Ok(())
# }
```

## Errors and retries

Before sending `add` and `update`, the SDK checks the [length limit of a user field code](https://apidocs.bitrix24.com/api-reference/crm/requisites/user-fields/crm-requisite-userfield-add.html). The 50 characters include the prefix `UF_CRM_`. If the limit is exceeded, the SDK returns `Error::Params`. For compatibility with old installations, this limit applies only when writing codes with this prefix. Reading keeps long codes whole.

The SDK rejects REST v3, zero IDs and invalid field codes before any HTTP request. An unexpected result shape, a repeated ID in the list or contradictory IDs give `Error::Protocol`. For an empty REST code, details are available in `ApiError.description`.

After a dropped connection or HTTP 5xx without a REST code, the client can retry only reads. An explicit `QUERY_LIMIT_EXCEEDED` rejection allows a write to be retried within the attempt budget. If the result of a write is unknown, check the set of fields in the preset with `list` before a manual retry.

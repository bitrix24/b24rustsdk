# CRM requisite user fields in REST v1

Enable the Cargo feature `typed`. The `client.requisite_userfields()` service manages field definitions. Access requires the `crm` scope. A user with permission to read requisites can read the fields. An administrator or a user with permission to change CRM settings can change the set of fields.

| Call | REST method and parameters | Result |
| --- | --- | --- |
| `add(&fields)` | [crm.requisite.userfield.add](https://apidocs.bitrix24.com/api-reference/crm/requisites/user-fields/crm-requisite-userfield-add.html) takes `fields` | Positive `Id` of the field |
| `update(id, &fields)` | [crm.requisite.userfield.update](https://apidocs.bitrix24.com/api-reference/crm/requisites/user-fields/crm-requisite-userfield-update.html) takes `id` and `fields` | `bool`, including `false` |
| `get(id)` | [crm.requisite.userfield.get](https://apidocs.bitrix24.com/api-reference/crm/requisites/user-fields/crm-requisite-userfield-get.html) takes `id` | `UserField` with the requested ID |
| `list(&params)` | [crm.requisite.userfield.list](https://apidocs.bitrix24.com/api-reference/crm/requisites/user-fields/crm-requisite-userfield-list.html) takes `order` and `filter` | `ListResult` with the fields `fields` and `total` |
| `delete(id)` | [crm.requisite.userfield.delete](https://apidocs.bitrix24.com/api-reference/crm/requisites/user-fields/crm-requisite-userfield-delete.html) takes `id` | `bool`, including `false` |

## Find a field and read its labels

The `list` method returns the whole result set in one request. There are no `start` and `select` parameters. `Filter` conditions check exact equality and are combined with AND. Operation prefixes and masks are not supported. Specify the full `FIELD_NAME` with its prefix. You can sort by `ID`, `ENTITY_ID`, `FIELD_NAME`, `USER_TYPE_ID`, `XML_ID` and `SORT`. The order of the keys sets their priority.

In `list`, labels arrive as strings only when `filter.lang` is set. In `get`, translations arrive by language. The examples run on synthetic responses from a local HTTP server.

```rust
use bitrix24::Client;
use bitrix24::typed::requisite_userfields::{Filter, Label, ListParams, Order, Sort};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
# use serde_json::json;
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback().no_proxy().build()?;
# for (action, body) in [
#     ("list", json!({"result":[{"ID":"17","FIELD_NAME":"UF_CRM_GRADE","EDIT_FORM_LABEL":"Вид"}],"total":1})),
#     ("get", json!({"result":{"ID":17,"EDIT_FORM_LABEL":{"ru":"Вид","en":"Grade"}}})),
# ] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.userfield.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(body)).expect(1).mount(&server).await;
# }
let api = client.requisite_userfields();
let params = ListParams {
    filter: Some(Filter {
        field_name: Some("UF_CRM_GRADE".into()),
        lang: Some("ru".into()),
        ..Default::default()
    }),
    order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
};
let result = api.list(&params).await?;
if let Some(id) = result.fields.first().and_then(|field| field.id) {
    let field = api.get(id).await?;
    if let Some(Label::Localized(labels)) = field.edit_form_label {
        let russian = labels.get("ru");
#       assert_eq!(russian.map(String::as_str), Some("Вид"));
    }
}
# assert_eq!(result.total, Some(1));
# Ok(())
# }
```

`result: []` means that there are no matches. A missing `total` gives `None`, a zero one gives `Some(0)`. If `next` is present or the count differs from the array length, the SDK returns `Error::Protocol`. An invalid response shape, repeated IDs and mismatches with the ID from `get` or from an exact filter are handled the same way.

An exact filter by code allows at most one row, even in a response without the code. If a row contains `FIELD_NAME`, the SDK compares it with the exact filter by code. A mismatch, or the same code repeated under different IDs, causes `Error::Protocol`. In a partial response without the code, `field_name` stays `None` even when the filter is set.

Numbers and decimal strings in `ID` and `SORT` are read as `Id` and `SortIndex`. An omitted optional property or `null` gives `None`. For `LIST: []`, `Some` with an empty vector is preserved. The original JSON of each field and option, including additional properties, is available in `raw`. Do not log it.

## Create a field and change its options

When creating a field, specify `FIELD_NAME` and `USER_TYPE_ID`. The code consists of Latin letters, digits and underscores. The SDK checks the length after conversion and sends the code in its original form. The server converts it to uppercase. All three spellings `grade`, `UF_GRADE` and `UF_CRM_GRADE` give `UF_CRM_GRADE`. The limit of 50 characters includes the prefix, which leaves 43 characters for the code itself. The server checks uniqueness.

The [preset settings](https://apidocs.bitrix24.com/api-reference/crm/requisites/user-fields/index.html#types) offer the types `string`, `boolean`, `double` and `datetime`. REST also accepts `enumeration`, `integer` and other types. To show the field in the form, add it to a [preset](typed-preset-fields.md) by its full code. Pass values under the same code in [requisites](typed-requisites.md).

On write, flags take `YesNo`. In particular, `SHOW_FILTER = Y` is stored as mode `E`. To search by the stored mode, use `FilterMode` with the variants `Hidden` (N), `Exact` (I), `Mask` (E) and `Substring` (S). For `boolean`, the server always stores `MULTIPLE = N`, so the SDK rejects the contradictory value `Y`.

Pass only the changes to `update`. The fields `ENTITY_ID`, `FIELD_NAME`, `USER_TYPE_ID` and `MULTIPLE` are immutable. The server sets `ENTITY_ID = CRM_REQUISITE`. On creation, `LABEL` fills in the missing labels. On update, pass each label you change in full, with all its languages. If you omit a language from its map, the server clears the translation in that language.

For an [enumeration option](https://apidocs.bitrix24.com/api-reference/crm/universal/user-defined-fields/crm-userfield-enumeration-fields.html) without an ID, a nonempty `VALUE` is required. To change or delete an option, specify its ID. Omitted options are kept. When changing an option, also pass its original `XML_ID`, otherwise the server generates a new `XML_ID`. Get it with `list`, because `get` usually returns options without the external code.

**Deleting a field erases its values in all requisites.** The example deletes only the test field it has just created.

```rust
use bitrix24::Client;
use bitrix24::typed::requisite_userfields::{EnumValue, FieldValues, YesNo};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
# use serde_json::json;
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback().no_proxy().build()?;
# for (action, value) in [("add", json!(17)), ("update", json!(true)), ("delete", json!(true))] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.userfield.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":value}))).expect(1).mount(&server).await;
# }
let api = client.requisite_userfields();
let mut fields = FieldValues::new("grade", "enumeration");
fields.label = Some("Grade".into());
fields.show_filter = Some(YesNo::Yes);
fields.list = Some(vec![EnumValue::new("Main")]);
let id = api.add(&fields).await?;

let patch = FieldValues {
    list: Some(vec![EnumValue::new("Additional")]),
    sort: Some(0),
    ..Default::default()
};
let changed = api.update(id, &patch).await?;
let deleted = api.delete(id).await?;
# assert!(changed && deleted);
# Ok(())
# }
```

Pass type settings in `settings`, and additional field and option properties in `extra`. If the same key is set both in a typed field and in `extra`, the typed value takes precedence. The SDK preserves zeros and `false`. The server checks whether a specific type and its additional settings are supported.

A REST v3 client returns `Error::V3Unsupported` before it checks the parameters. Parameter errors, including a zero ID and an empty change, give `Error::Params` before any HTTP request. A `false` response to an update or deletion is preserved. When the outcome of a request is ambiguous, the client can retry only `get` and `list`. On an explicit rejection before execution, the general SDK retry policy applies. Before manually retrying a write, check the state of the field. If the server did not save the enumeration options, the field itself may already have been created.

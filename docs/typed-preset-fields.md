# Поля шаблона реквизитов в REST v1

Включите возможность `typed` и вызовите `client.preset_fields()` на клиенте REST v1 со скоупом `crm`. Поле имеет собственный ID только внутри шаблона. В `PresetFieldKey::new(Id(27), Id(3))` первое число задаёт шаблон, второе — поле. На сервер уходит `{"preset":{"ID":27},"ID":3}`.

Методы [get](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-get.html) и [list](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-list.html) устарели. Если нужен только состав шаблона, используйте [чтение шаблона в REST 3.0](typed-requisite-presets.md). Для получения ID полей по-прежнему нужен REST v1.

## Прочитать состав шаблона

| Операция | Параметры REST | Что вернёт SDK |
| --- | --- | --- |
| [fields](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-fields.html) | `{}` | `Fields` с описаниями атрибутов из объекта `result` |
| [available_to_add](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-available-to-add.html) | `preset.ID` | `AvailableFields.codes` из массива строк `result`. Пустой массив означает, что добавлять нечего |
| [list](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-list.html) | `preset.ID` | `Vec<PresetField>` в порядке ответа |
| [get](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-get.html) | `preset.ID`, `ID` | Одна запись `PresetField` из объекта `result`. SDK сверяет ID с запросом |

Оба списка приходят целиком. После удаления отдельных полей `list` может вернуть объект с числовыми ключами вместо массива. Эти ключи обозначают позиции. Для изменения поля используйте его `ID`. Пустые `[]` и `{}` в `list` дают пустой вектор.

В примере локальный сервер имитирует шаблон с одним полем на позиции 5. Для этого поля `list` вернул пустой `FIELD_TITLE`, а `get` подставил стандартное название.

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
#     ("get", json!({"ID":3,"FIELD_NAME":"RQ_INN","FIELD_TITLE":"ИНН"})),
# ] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.preset.field.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
# let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
#     .allow_http_loopback().http_builder(reqwest::Client::builder().no_proxy()).build()?;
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
assert_eq!(field.field_title.as_deref(), Some("ИНН"));
# Ok(())
# }
```

В ответах `ID` и `SORT` могут быть числами или десятичными строками. У настроенного поля обязательны положительный `ID` и код `FIELD_NAME`. Пропуск и `null` у необязательных атрибутов дают `None`. Смотрите исходный JSON в `raw` у записи, описания атрибута или списка доступных кодов. Не записывайте его в журнал.

## Настроить поле

| Операция | Параметры REST | Результат |
| --- | --- | --- |
| [add](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-add.html) | `preset.ID`, `fields` | Положительный `Id` добавленного поля |
| [update](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-update.html) | `preset.ID`, `ID`, `fields` | `bool`, значение `false` означает, что изменение не выполнено |
| [delete](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/fields/crm-requisite-preset-field-delete.html) | `preset.ID`, `ID` | `bool`, значение `false` означает, что поле осталось в шаблоне |

Для добавления выберите код `RQ_…` или `UF_…` из `available_to_add`. Пользовательское поле уже должно существовать. При обновлении передайте `FIELD_NAME`, даже если меняете только подпись. В `fields` попадут только заданные свойства. Пустой `FIELD_TITLE` возвращает стандартную подпись. При добавлении сервер по умолчанию присваивает `SORT` значение 500. Устаревший флаг `IN_SHORT_LIST` принимает `Y` и `N`.

Пример добавляет поле на локальном имитаторе, меняет подпись и удаляет из шаблона только добавленное поле.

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
#     .allow_http_loopback().http_builder(reqwest::Client::builder().no_proxy()).build()?;
let api = client.preset_fields();
let preset = Id(27);
let mut fields = FieldValues::new("RQ_EMAIL");
fields.field_title = Some("Для счетов".into());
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

## Ошибки и повторы

Перед отправкой `add` и `update` SDK проверяет [ограничение длины кода пользовательского поля](https://apidocs.bitrix24.ru/api-reference/crm/requisites/user-fields/crm-requisite-userfield-add.html). В 50 символов входит префикс `UF_CRM_`. При превышении лимита SDK возвращает `Error::Params`. Для совместимости со старыми установками это ограничение действует только при записи кодов с указанным префиксом. Чтение сохраняет длинные коды целиком.

SDK отклоняет REST v3, нулевые идентификаторы и неверные коды поля до HTTP. Неожиданная форма результата, повтор ID в списке или противоречие идентификаторов дают `Error::Protocol`. При пустом коде REST подробности доступны в `ApiError.description`.

После потери соединения или HTTP 5xx без кода REST клиент может повторить только чтение. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор записи в пределах бюджета попыток. Если результат записи неизвестен, перед ручным повтором проверьте состав шаблона через `list`.

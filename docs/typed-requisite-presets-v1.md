# Шаблоны реквизитов CRM в REST v1

Включите Cargo feature `typed`. Используйте `client.requisite_presets()` с клиентом REST v1 и скоупом `crm`. Типы находятся в `bitrix24::typed::requisite_presets`. На клиенте REST v3 все семь методов возвращают `Error::V3Unsupported` до проверки параметров и отправки запроса.

В официальной документации `fields`, `get` и `list` отмечены как устаревшие (`DEPRECATED`). Для чтения активных шаблонов компании или контакта есть [методы REST v3](typed-requisite-presets.md). Версия v1 нужна для совместимости, в том числе для фильтрации и чтения `ACTIVE` и `XML_ID`. Описание свойств самого шаблона и настройка [состава его полей](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/index.html) выполняются разными методами.

| Вызов SDK | Официальный метод и параметры | Результат SDK |
| --- | --- | --- |
| `fields()` | [crm.requisite.preset.fields](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/crm-requisite-preset-fields.html) без параметров | `Fields` с описаниями по коду поля |
| `get(id)` | [crm.requisite.preset.get](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/crm-requisite-preset-get.html) принимает `id` | `Preset` с запрошенным ID |
| `list(&params)` | [crm.requisite.preset.list](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/crm-requisite-preset-list.html) принимает `select`, `filter`, `order`, `start` | `ListResult` с `presets`, `next` и `total` |
| `countries()` | [crm.requisite.preset.countries](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/crm-requisite-preset-countries.html) без параметров | `Vec<Country>` в порядке ответа |
| `add(&fields)` | [crm.requisite.preset.add](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/crm-requisite-preset-add.html) принимает `fields` | Положительный `Id` нового шаблона |
| `update(id, &fields)` | [crm.requisite.preset.update](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/crm-requisite-preset-update.html) принимает `id` и `fields` | `bool`, включая `false` |
| `delete(id)` | [crm.requisite.preset.delete](https://apidocs.bitrix24.ru/api-reference/crm/requisites/presets/crm-requisite-preset-delete.html) принимает `id` | `bool`, включая `false` |

## Выбрать страну и прочитать страницу

Найдите страну по двухбуквенному коду `CODE`. В `COUNTRY_ID` передавайте числовой `ID` из справочника портала. `TITLE` содержит локализованное название страны. При создании [реквизита](typed-requisites.md) укажите в `PRESET_ID` идентификатор выбранного шаблона.

Примеры выполняются на локальных HTTP-ответах с синтетическими данными.

```rust
use bitrix24::{Client, Error, Id};
use bitrix24::typed::requisite_presets::{ListParams, Order, Sort};
use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback().http_builder(reqwest::Client::builder().no_proxy()).build()?;
# for (action, body) in [
#     ("countries", json!({"result":[{"ID":"1","CODE":"RU","TITLE":"Россия"}]})),
#     ("fields", json!({"result":{"COUNTRY_ID":{"type":"integer","isImmutable":true}}})),
#     ("list", json!({"result":[{"ID":"41","NAME":"Пример"}],"total":1})),
#     ("get", json!({"result":{"ID":41,"COUNTRY_ID":"1","SORT":"0"}})),
# ] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.preset.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(body)).expect(1).mount(&server).await;
# }
let api = client.requisite_presets();
let fields = api.fields().await?;
assert_eq!(fields["COUNTRY_ID"].is_immutable, Some(true));
let country = api.countries().await?.into_iter()
    .find(|row| row.code.as_deref() == Some("RU"))
    .and_then(|row| row.id)
    .ok_or(Error::Protocol("country unavailable"))?;
let query = ListParams {
    select: Some(vec!["ID".into(), "NAME".into()]),
    filter: Some([("=COUNTRY_ID".into(), json!(country))].into_iter().collect()),
    order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
    start: Some(0),
};
let page = api.list(&query).await?;
if let Some(id) = page.presets.first().and_then(|row| row.id) {
    let preset = api.get(id).await?;
    assert_eq!(preset.country_id, Some(country));
}
# assert_eq!(page.presets[0].id, Some(Id(41)));
# assert_eq!((page.next, page.total), (None, Some(1)));
# Ok(())
# }
```

На странице до 50 записей. Для следующего запроса передайте в `start` значение `page.next`. Остановитесь при `None`. Отсутствующий счётчик `total` отличается от `Some(0)`. Фильтр принимает коды полей шаблона с операторами REST v1. Для `@ID` и `!@ID` передайте массив. Приоритет сортировки задаёт порядок элементов `Order`.

Пустой или пропущенный `select` выбирает все поля. В этом случае, а также при выборе `ID` или `*`, каждая строка должна содержать положительный ID. При другой проекции ID может отсутствовать. Необязательные поля и JSON `null` дают `None`. Пустая строка в `DATE_MODIFY` сохраняется. ID и `SORT` читаются из чисел и десятичных строк. У `Preset`, `Country` и `Field` есть исходный JSON в `raw`. Не записывайте его в журнал.

При точном фильтре `ID` или `=ID` SDK сверяет каждый возвращённый ID по числовому значению. Строка `"041"` и число `41` совпадают. Если проекция допускает отсутствие ID, SDK не подставляет его из фильтра. В массивах `@ID` и `!@ID` допустимы числа и десятичные строки. Некорректный элемент или противоречие двух точных условий вызывают `Error::Params` до HTTP.

## Создать, изменить и удалить тестовый шаблон

`PresetFields::new` устанавливает тип родителя `ENTITY_TYPE_ID = 8` (реквизит). Для создания обязательны также положительный `COUNTRY_ID` и непустое `NAME`. При изменении снова передайте `NAME`. Тип родителя и страна неизменяемы. Для `XML_ID` не используйте зарезервированный префикс `#CRM_REQUISITE_PRESET_DEF_`.

```rust
use bitrix24::{Client, Id};
use bitrix24::typed::requisite_presets::{PresetFields, YesNo};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback().http_builder(reqwest::Client::builder().no_proxy()).build()?;
# for (action, value) in [("add", "41"), ("update", "false"), ("delete", "true")] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.preset.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_raw(format!(r#"{{"result":{value}}}"#), "application/json")).expect(1).mount(&server).await;
# }
let api = client.requisite_presets();
let mut fields = PresetFields::new(Id(1), "Учебный шаблон");
fields.active = Some(YesNo::No);
fields.sort = Some(0);
let id = api.add(&fields).await?;
let change = PresetFields {
    name: Some("Новое название".into()),
    ..Default::default()
};
let changed = api.update(id, &change).await?;
let deleted = api.delete(id).await?;
# assert!(!changed && deleted);
# Ok(())
# }
```

В `extra` допустимы только документированные поля записи. Типизированное значение имеет приоритет при совпадении ключей. Неверные параметры вызывают `Error::Params` до HTTP. Неверная форма результата или несовпадение ID в `get` дают `Error::Protocol`. Значение `false` в ответе на изменение или удаление означает, что действие не выполнено.

При обрыве связи, тайм-ауте попытки или HTTP 502 без кода API клиент может повторить только чтение. Перед ручным повтором записи сверьте состояние через `get` или `list`. При явном отказе до выполнения, например `QUERY_LIMIT_EXCEEDED`, действует общая политика повторов SDK.

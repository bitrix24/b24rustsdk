# Пользовательские поля реквизитов CRM в REST v1

Включите Cargo feature `typed`. Сервис `client.requisite_userfields()` управляет описаниями полей. Для доступа нужен скоуп `crm`. Читать поля может пользователь с правом чтения реквизитов, изменять их состав может администратор или пользователь с правом изменять настройки CRM.

| Вызов | Метод REST и параметры | Результат |
| --- | --- | --- |
| `add(&fields)` | [crm.requisite.userfield.add](https://apidocs.bitrix24.ru/api-reference/crm/requisites/user-fields/crm-requisite-userfield-add.html) принимает `fields` | Положительный `Id` поля |
| `update(id, &fields)` | [crm.requisite.userfield.update](https://apidocs.bitrix24.ru/api-reference/crm/requisites/user-fields/crm-requisite-userfield-update.html) принимает `id` и `fields` | `bool`, включая `false` |
| `get(id)` | [crm.requisite.userfield.get](https://apidocs.bitrix24.ru/api-reference/crm/requisites/user-fields/crm-requisite-userfield-get.html) принимает `id` | `UserField` с запрошенным ID |
| `list(&params)` | [crm.requisite.userfield.list](https://apidocs.bitrix24.ru/api-reference/crm/requisites/user-fields/crm-requisite-userfield-list.html) принимает `order` и `filter` | `ListResult` с полями `fields` и `total` |
| `delete(id)` | [crm.requisite.userfield.delete](https://apidocs.bitrix24.ru/api-reference/crm/requisites/user-fields/crm-requisite-userfield-delete.html) принимает `id` | `bool`, включая `false` |

## Найти поле и прочитать подписи

Метод `list` возвращает всю выборку одним запросом. Параметров `start` и `select` нет. Условия `Filter` проверяют точное равенство и объединяются по И. Префиксы операций и маски не поддерживаются. Указывайте полный `FIELD_NAME` с префиксом. Для сортировки доступны `ID`, `ENTITY_ID`, `FIELD_NAME`, `USER_TYPE_ID`, `XML_ID` и `SORT`. Порядок ключей задаёт их приоритет.

В `list` подписи приходят строками только при заданном `filter.lang`. В `get` приходят переводы по языкам. Примеры выполняются на синтетических ответах локального HTTP-сервера.

```rust
use bitrix24::Client;
use bitrix24::typed::requisite_userfields::{Filter, Label, ListParams, Order, Sort};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
# use serde_json::json;
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback().http_builder(reqwest::Client::builder().no_proxy()).build()?;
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

`result: []` означает, что совпадений нет. Отсутствующий `total` даёт `None`, нулевой — `Some(0)`. Если есть `next` или счётчик расходится с длиной массива, SDK возвращает `Error::Protocol`. Так же обрабатываются неверная форма ответа, повторяющиеся ID и несовпадения с ID из `get` или точного фильтра.

Точный фильтр по коду допускает не больше одной строки даже в ответе без кода. Если строка содержит `FIELD_NAME`, SDK сверяет его с точным фильтром по коду. Несовпадение или повтор одного кода у разных ID вызывает `Error::Protocol`. В частичном ответе без кода `field_name` остаётся `None` даже при заданном фильтре.

Числа и десятичные строки в `ID` и `SORT` читаются как `Id` и `SortIndex`. Пропуск необязательного свойства или `null` даёт `None`. Для `LIST: []` сохраняется `Some` с пустым вектором. Исходный JSON каждого поля и варианта, включая дополнительные свойства, доступен в `raw`. Не выводите его в журнал.

## Создать поле и изменить варианты

При создании укажите `FIELD_NAME` и `USER_TYPE_ID`. Код состоит из латинских букв, цифр и знаков подчёркивания. SDK проверяет длину после преобразования и передаёт код в исходном виде. Сервер приводит его к верхнему регистру. Все три написания `grade`, `UF_GRADE` и `UF_CRM_GRADE` дают `UF_CRM_GRADE`. Лимит в 50 символов включает префикс, на сам код остаётся 43 символа. Уникальность проверяет сервер.

В [настройках шаблона](https://apidocs.bitrix24.ru/api-reference/crm/requisites/user-fields/index.html#types) доступны типы `string`, `boolean`, `double` и `datetime`. REST принимает также `enumeration`, `integer` и другие типы. Для показа в форме добавьте поле в [шаблон](typed-preset-fields.md) по полному коду. Значения передавайте по тому же коду в [реквизитах](typed-requisites.md).

При записи флаги принимают `YesNo`. В частности, `SHOW_FILTER = Y` сохраняется как режим `E`. Для поиска по сохранённому режиму используйте `FilterMode` с вариантами `Hidden` (N), `Exact` (I), `Mask` (E) и `Substring` (S). Для `boolean` сервер всегда сохраняет `MULTIPLE = N`, поэтому SDK отклоняет противоречащее этому значение `Y`.

Передавайте в `update` только изменения. Поля `ENTITY_ID`, `FIELD_NAME`, `USER_TYPE_ID` и `MULTIPLE` неизменяемы. Сервер устанавливает `ENTITY_ID = CRM_REQUISITE`. При создании `LABEL` заполняет недостающие подписи. При обновлении передайте конкретную подпись целиком. Если в её словаре пропустить язык, сервер очистит перевод на этом языке.

Для [варианта списка](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-fields/crm-userfield-enumeration-fields.html) без ID требуется непустой `VALUE`. Для изменения или удаления укажите ID варианта. Пропущенные варианты сохраняются. При изменении передайте также исходный `XML_ID`, иначе сервер создаст новый. Получите его через `list`, поскольку `get` обычно возвращает варианты без внешнего кода.

**Удаление поля стирает его значения во всех реквизитах.** Пример удаляет только что созданное тестовое поле.

```rust
use bitrix24::Client;
use bitrix24::typed::requisite_userfields::{EnumValue, FieldValues, YesNo};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# use wiremock::{matchers::path, Mock, MockServer, ResponseTemplate};
# use serde_json::json;
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback().http_builder(reqwest::Client::builder().no_proxy()).build()?;
# for (action, value) in [("add", json!(17)), ("update", json!(true)), ("delete", json!(true))] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.userfield.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":value}))).expect(1).mount(&server).await;
# }
let api = client.requisite_userfields();
let mut fields = FieldValues::new("grade", "enumeration");
fields.label = Some("Вид".into());
fields.show_filter = Some(YesNo::Yes);
fields.list = Some(vec![EnumValue::new("Основной")]);
let id = api.add(&fields).await?;

let patch = FieldValues {
    list: Some(vec![EnumValue::new("Дополнительный")]),
    sort: Some(0),
    ..Default::default()
};
let changed = api.update(id, &patch).await?;
let deleted = api.delete(id).await?;
# assert!(changed && deleted);
# Ok(())
# }
```

Настройки типа передавайте в `settings`, дополнительные свойства поля и варианта — в `extra`. При совпадении ключей приоритет у типизированного значения. SDK сохраняет нули и `false`, а проверку поддержки конкретного типа и его дополнительных настроек выполняет сервер.

Клиент REST v3 возвращает `Error::V3Unsupported` до проверки параметров. Ошибки параметров, включая нулевой ID и пустое изменение, дают `Error::Params` до HTTP. Ответ `false` на изменение или удаление сохраняется. При неоднозначном исходе запроса клиент может повторить только `get` и `list`. При явном отказе до выполнения применяется общая политика повторов SDK. Перед ручным повтором записи проверьте состояние поля. Если сервер не сохранил варианты списка, само поле уже могло быть создано.

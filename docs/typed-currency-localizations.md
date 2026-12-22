# Локализации валют CRM в REST v1

Включите `typed` и вызовите `client.currency_localizations()` на клиенте REST v1 со скоупом `crm`. Для записи нужны права на изменение настроек CRM. Локализация задаёт вид суммы на одном языке. Изменение формата не меняет курс валюты.

| Метод | Параметры REST | Что вернёт SDK из `result` |
| --- | --- | --- |
| [crm.currency.localizations.fields](https://apidocs.bitrix24.ru/api-reference/crm/currency/localizations/crm-currency-localizations-fields.html) | `{}` | `Fields` с описаниями по коду поля, например `DECIMALS` |
| [crm.currency.localizations.get](https://apidocs.bitrix24.ru/api-reference/crm/currency/localizations/crm-currency-localizations-get.html) | `{"id":"CLF"}` | `Localizations` с настройками `Localization` по коду языка |
| [crm.currency.localizations.set](https://apidocs.bitrix24.ru/api-reference/crm/currency/localizations/crm-currency-localizations-set.html) | `{"id":"CLF","localizations":{"ru":{"FORMAT_STRING":"# CLF","DECIMALS":4}}}` | `bool` для всего запроса |
| [crm.currency.localizations.delete](https://apidocs.bitrix24.ru/api-reference/crm/currency/localizations/crm-currency-localizations-delete.html) | `{"id":"CLF","lids":["ru"]}` | `bool` для всего запроса |

Код валюты `id` можно получить через [crm.currency.list](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-list.html). Для [идентификаторов языков](https://apidocs.bitrix24.ru/api-reference/crm/data-types.html#lang-ids) используйте коды своего Битрикс24. Например, бразильскому португальскому соответствует `br`.

## Добавить язык и проверить формат

В примере локальный сервер имитирует добавление русской локализации, чтение результата и удаление только этой локализации.

```rust
use std::collections::BTreeMap;
use bitrix24::Client;
use bitrix24::typed::currency_localizations::{
    DecimalPlaces, LocalizationFields, ThousandsVariant, YesNo,
};
# use serde_json::json;
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> bitrix24::Result<()> {
# let server = MockServer::start().await;
# for (action, result) in [
#     ("fields", json!({"DECIMALS":{"type":"int"}})),
#     ("set", json!(true)),
#     ("get", json!({"ru":{"DECIMALS":"4","FORMAT_STRING":"# CLF","HIDE_ZERO":"N"}})),
#     ("delete", json!(true)),
# ] {
#     Mock::given(path(format!("/rest/1/test/crm.currency.localizations.{action}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
# let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
#     .allow_http_loopback().http_builder(reqwest::Client::builder().no_proxy()).build()?;
let api = client.currency_localizations();
let fields = api.fields().await?;
assert_eq!(fields["DECIMALS"].field_type.as_deref(), Some("int"));

let ru = LocalizationFields {
    format_string: Some("# CLF".into()),
    dec_point: Some(",".into()),
    decimals: Some(4),
    thousands_variant: Some(ThousandsVariant::NonBreakingSpace),
    hide_zero: Some(YesNo::No),
    ..Default::default()
};
let changes = BTreeMap::from([("ru".into(), ru)]);
assert!(api.set("CLF", &changes).await?);

let rows = api.get("CLF").await?;
assert_eq!(rows["ru"].decimals, Some(DecimalPlaces(4)));
assert_eq!(rows["ru"].hide_zero, Some(YesNo::No));
assert!(api.delete("CLF", &["ru"]).await?);
# Ok(())
# }
```

## Что уходит на сервер

`set` добавляет локализацию или обновляет существующую. В запрос попадают только заданные поля. Языки, которых нет в карте, остаются без изменений. Для нового языка передайте `FORMAT_STRING` с символом `#` на месте суммы. При обновлении можно изменить только число знаков. SDK не делает предварительного чтения, поэтому наличие локализации проверяет сервер.

В [описании полей локализации](https://apidocs.bitrix24.ru/api-reference/crm/data-types.html#crm_currency_localization) перечислены правила группировки цифр. Непустой `THOUSANDS_VARIANT` имеет приоритет над `THOUSANDS_SEP`. Чтобы отключить группировку, укажите `Some(ThousandsVariant::None)`. Для своего разделителя передайте его HTML-код, например `&#8239;`, в `thousands_sep`. При добавлении укажите `Some(ThousandsVariant::Custom)`, чтобы отправить пустой код варианта. При обновлении оставьте `thousands_variant` равным `None`.

`DECIMALS` задаёт число знаков после разделителя. SDK отправляет целое число, включая ноль, и читает целое число или строку из цифр в `DecimalPlaces(u64)`. При чтении пропуск поля и `null` дают `None`. Исходный JSON каждой локализации и каждого описания поля доступен в `raw`, включая неизвестные поля. Не выводите его в журнал. Для записи дополнительных полей используйте `extra` со значениями `Box<serde_json::value::RawValue>`. Так даже длинная десятичная дробь передаётся без округления.

## Ошибки и повторы

До HTTP клиент отклоняет REST v3 с `Error::V3Unsupported`. Для валюты нужны три латинские буквы, для языка — две. SDK не сверяет коды с фиксированным списком. Повтор языка при записи без учёта регистра, шаблон без `#`, пустая строка разделителя тысяч и попытка подменить известное поле через `extra` дают `Error::Params` до отправки всего запроса.

`set` и `delete` возвращают `Ok(false)`, если сервер прислал `false`. Так бывает, когда ничего не изменилось, в том числе при пустых `localizations` или `lids`. SDK передаёт эти коллекции как `{}` и `[]`. Неверный тип результата, повтор ключа карты или одновременные `result` и `error` дают `Error::Protocol`. При ошибке REST с пустым кодом подробности доступны в `ApiError.description`.

После HTTP 502 без кода REST клиент может повторить `fields` и `get`. Он не повторяет `set` и `delete` при неизвестном исходе. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах настроенного числа попыток. Если исход записи неизвестен, проверьте языки через `get` перед ручным повтором.

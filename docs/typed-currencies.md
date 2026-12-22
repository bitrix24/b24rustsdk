# Валюты CRM в REST v1

Включите Cargo feature `typed` и вызовите `client.currencies()` на клиенте REST v1. Типы доступны в `bitrix24::typed::currencies`. Нужен скоуп `crm`. Для чтения нужен доступ хотя бы к одному объекту CRM, для записи — право менять настройки CRM. На REST v3 все восемь методов возвращают `Error::V3Unsupported` с именем метода до проверки параметров и отправки HTTP-запроса.

| Метод SDK | Метод REST и параметры | Результат внутри `bitrix24::Result` |
| --- | --- | --- |
| `fields()` | [crm.currency.fields](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-fields.html) без параметров | `Fields` из `result`, описания по именам полей |
| `get(id)` | [crm.currency.get](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-get.html) принимает `id` | `Currency` с запрошенным кодом |
| `list(&params)` | [crm.currency.list](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-list.html) принимает необязательный `order` | `ListResult` с массивом `currencies` из `result` и внешним `total` |
| `add(&fields)` | [crm.currency.add](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-add.html) принимает `fields` | `String` с кодом созданной валюты |
| `update(id, &fields)` | [crm.currency.update](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-update.html) принимает **`ID`** и `fields` | `bool` |
| `delete(id)` | [crm.currency.delete](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-delete.html) принимает `id` | `bool` |
| `base_get()` | [crm.currency.base.get](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-base-get.html) без параметров | `String` с кодом базовой валюты |
| `base_set(id)` | [crm.currency.base.set](https://apidocs.bitrix24.ru/api-reference/crm/currency/crm-currency-base-set.html) принимает `id` | `bool` |

## Прочитать курс

Код валюты состоит из трёх латинских букв. SDK передаёт регистр как есть, сравнивает коды в ответах `get` и `add` без учёта регистра и возвращает написание из ответа. Список допустимых валют определяет Битрикс24.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::currencies::{Currency, ListParams, ListResult, Order, Sort};

async fn base(client: &Client) -> Result<Currency> {
    let api = client.currencies();
    let code = api.base_get().await?;
    api.get(&code).await
}

async fn by_name(client: &Client) -> Result<ListResult> {
    let params = ListParams {
        order: Order(vec![Sort::asc("name")]),
    };
    client.currencies().list(&params).await
}
```

Метод `list` возвращает все валюты за один запрос. Укажите `sort`, `currency` или `name` для сортировки. Порядок ключей сохраняется, Битрикс24 учитывает первый. `ListParams::default()` опускает `order`. Счётчик `total` берётся из ответа без пересчёта. При отсутствии счётчика возвращается `None`, при нуле — `Some(0)`.

Каждая строка должна содержать код `CURRENCY`. Повтор кода, две базовые валюты и нулевой номинал дают `Error::Protocol`. Для остальных полей отсутствие значения и `null` дают `None`. Номинал представлен типом `Count`, число десятичных знаков — `DecimalPlaces`, индекс сортировки — `SortIndex`. Типы читают целые числа и их строковую запись. Вложенные настройки используют те же типы, что и [отдельный сервис локализаций](typed-currency-localizations.md). Поля верхнего уровня описывают текущий язык. В ответе `get` все языки доступны в `lang`. Объект `{}` и пустой массив `[]` означают пустую карту локализаций. У валюты, локализации и описания поля есть `raw` с исходным JSON, включая неизвестные поля. Не записывайте его в журнал.

## Создать валюту и изменить курс

В `AMOUNT_CNT` укажите номинал, а в `AMOUNT` — его стоимость в базовой валюте. Оба значения должны быть больше нуля. `Rate` читает JSON-число или строку с записью числа. SDK передаёт курс JSON-числом без преобразования в `f64` и сохраняет конечные нули. Для [курса в Битрикс24](https://apidocs.bitrix24.ru/api-reference/crm/data-types.html#crm_currency) указана точность четыре знака после запятой. Для малых значений можно увеличить номинал.

```rust
use bitrix24::typed::currencies::Rate;

let rate = "12.3400".parse::<Rate>()?;
assert_eq!(rate.as_str(), "12.3400");
assert_eq!(serde_json::to_string(&rate)?, "12.3400");
# Ok::<(), Box<dyn std::error::Error>>(())
```

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::currencies::{AddFields, LocalizationFields, UpdateFields};

async fn create(client: &Client) -> Result<String> {
    let mut fields = AddFields::new("CNY", 1, "12.2251".parse()?);
    fields.lang.insert("ru".into(), LocalizationFields {
        full_name: Some("Юань".into()),
        decimals: Some(2),
        ..LocalizationFields::new("# CNY")
    });
    client.currencies().add(&fields).await
}

async fn change_rate(client: &Client) -> Result<bool> {
    let fields = UpdateFields {
        amount: Some("15.3400".parse()?),
        ..Default::default()
    };
    client.currencies().update("CNY", &fields).await
}
```

Для [новой локализации](https://apidocs.bitrix24.ru/api-reference/crm/data-types.html#crm_currency_localization) нужен `FORMAT_STRING` с символом `#` на месте суммы. При создании валюты SDK проверяет шаблон каждого переданного языка. При обновлении существующей локализации можно передать только изменённые настройки. Если язык новый, добавьте шаблон и при обновлении. Наличие языка проверяет Битрикс24. Чтобы убрать разделитель разрядов, используйте `ThousandsVariant::None`. Для своего разделителя при добавлении передайте `ThousandsVariant::Custom` и HTML-код символа в `thousands_sep`.

Битрикс24 игнорирует `BASE` при создании и обновлении. SDK отклоняет пустое изменение и изменение только `BASE`. Для смены базовой валюты используйте `base_set`. **После смены базовой валюты нужно обновить курсы остальных валют.** Автоматического пересчёта нет. Базовую валюту и валюту отчётов удалить нельзя.

## Ошибки и повторы

- `update`, `delete` и `base_set` возвращают логическое значение из ответа. `Ok(false)` не подтверждает выполнение операции. Число и строка вместо логического значения вызывают ошибку протокола.
- Пропущенный или равный `null` результат, конфликт результата с ошибкой и несовпадение кода валюты в `add` или `get` приводят к `Error::Protocol`.
- `fields`, `get`, `list` и `base_get` используют `CallOptions::idempotent()`. После HTTP 502 без кода API клиент повторяет только чтения в пределах бюджета попыток. Для записей действует стандартная политика SDK. При явном отказе `QUERY_LIMIT_EXCEEDED` возможен повтор. При неоднозначном исходе записи проверьте состояние валюты перед ручным повтором.

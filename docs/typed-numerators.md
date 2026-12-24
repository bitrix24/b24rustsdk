# Нумераторы документов CRM в REST v1

Включите Cargo feature `typed` и используйте `client.numerators()` с адресом REST v1. Типы доступны в `bitrix24::typed::numerators`. Для [методов нумераторов CRM](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/numerator/index.html) нужны скоуп `crm` и право изменять шаблоны генератора документов. На адресе REST v3 все пять методов возвращают `Error::V3Unsupported` до отправки запроса.

| Вызов SDK | Метод и параметры JSON | Успешный результат |
| --- | --- | --- |
| `get(id)` | [crm.documentgenerator.numerator.get](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-get.html) принимает `id` | `Numerator` из `result.numerator` |
| `list(&params)` | [crm.documentgenerator.numerator.list](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-list.html) принимает необязательный `start` | `ListResult` с записями из `result.numerators` |
| `add(&fields)` | [crm.documentgenerator.numerator.add](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-add.html) требует `fields.name` и `fields.template`, допускает `fields.settings` | `Numerator` из `result.numerator` |
| `update(id, &fields)` | [crm.documentgenerator.numerator.update](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-update.html) принимает `id` и объект `fields` с изменениями | `Numerator` непосредственно из `result` |
| `delete(id)` | [crm.documentgenerator.numerator.delete](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/numerator/crm-document-generator-numerator-delete.html) принимает `id` | `()` только при явном `"result": null` |

## Прочитать все страницы

Сервер выдаёт до 50 записей за запрос. Верхнеуровневое поле `total` относится только к текущей странице и может отсутствовать. Метод не возвращает курсор `next`. Когда в массиве ровно 50 записей, SDK вычисляет `next_start` как текущее смещение плюс 50. Короткая или пустая страница завершает обход. Если число записей кратно 50, потребуется ещё один запрос.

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

SDK читает `id` как число или десятичную строку и отправляет его числом. Для `get`, `update` и `delete` укажите положительный `bitrix24::Id`. В ответе `get` и `update` идентификатор должен совпасть с запрошенным, а `add` должен вернуть положительный идентификатор.

Пропущенные поля записи и JSON `null` дают `None`. Например, в списке может отсутствовать `code`, а в настройках счётчика — `length` и `padString`. Значения `0`, `false` и пустые строки сохраняются. Исходный JSON каждой записи и вложенных настроек доступен в `raw`. Не выводите его в журнал.

Если PHP вернул пустые настройки в виде `"settings": []`, SDK читает их так же, как `"settings": {}`. В обоих случаях `settings` содержит объект `Settings` с `sequence: None`, а `settings.raw` сохраняет исходный JSON. Непустой массив, например `"settings": [1]`, вызывает `Error::Protocol`.

## Создать нумератор

`NumeratorFields::new` задаёт имя и шаблон номера. SDK отклоняет пустые и состоящие из пробелов значения этих полей при создании. Плейсхолдер `{NUMBER}` обозначает значение счётчика. В примере нумерация начинается со 100, номер дополняется нулями до шести цифр, а счётчик сбрасывается каждый месяц.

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
        ..NumeratorFields::new("Счета", "INV-{NUMBER}")
    };
    client.numerators().add(&fields).await
}
```

`SettingsInput::sequence` передаётся под ключом `fields.settings.Bitrix_Main_Numerator_Generator_SequentNumberGenerator`. В ответе настройки доступны через `Numerator::settings` и `Settings::sequence`. Периодам `Day`, `Month`, `Year` соответствуют строки `day`, `month`, `year`. Чтобы отключить сброс, передайте `ResetPeriod::Disabled` (пустая строка). При чтении отключённый сброс может прийти как `null`. Незнакомый период читается как `ResetPeriod::Unknown`, исходная строка остается в `raw`. Записать `Unknown` нельзя: SDK вернет ошибку до отправки запроса.

## Изменить шаблон номера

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

Значение `None` пропускает поле при отправке. Для дополнительных полей используйте `NumeratorFields::extra`. При совпадении ключа приоритет у типизированного значения.

Перед удалением проверьте связанные шаблоны документов. Несколько шаблонов могут использовать общий счётчик. После удаления шаблоны сохраняют прежний `numeratorId`, и для новых документов система использует нумератор по умолчанию, если он доступен. Номера созданных документов сохраняются.

## Ошибки и повторы

Чтения `get` и `list` используют `CallOptions::idempotent()`. После обрыва соединения или HTTP 5xx без кода REST клиент не повторяет `add`, `update` и `delete`. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах лимита попыток. При пустом коде REST подробности доступны в `err.api()` через поле `description`. При неоднозначном результате записи проверьте состояние нумератора перед ручным повтором.

# Справочники и стадии CRM в REST v1

Включите Cargo feature `typed` и используйте `client.statuses()` с клиентом REST v1 и скоупом `crm`. Типы доступны в `bitrix24::typed::statuses`. На адресе REST v3 все восемь вызовов возвращают `Error::V3Unsupported` с именем метода до HTTP.

## Совместимость

В справочнике Битрикс24 семь методов ниже помечены `DEPRECATED`. На странице [crm.status.entity.types](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-entity-types.html) такой пометки нет. Для новых интеграций [документация crm.status.list](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-list.html) рекомендует REST 3.0 для справочников и стадий сделок и смарт-процессов. Для стадий лидов, предложений и счетов, а также статусов списков обзвона справочник указывает REST v1. SDK использует версию из адреса клиента.

| Метод SDK | Вызов REST и тело запроса | Результат внутри `bitrix24::Result` |
| --- | --- | --- |
| `get(id)` | [crm.status.get](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-get.html) принимает числовой `id` | `Status` непосредственно из `result`, с проверкой запрошенного ID |
| `list(&params)` | [crm.status.list](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-list.html) принимает необязательные `filter` и `order` | `ListResult` с массивом `statuses` из `result` и внешним `total` |
| `fields()` | [crm.status.fields](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-fields.html) без параметров | `Fields` из `result`, словарь по имени поля |
| `entity_types()` | [crm.status.entity.types](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-entity-types.html) без параметров | `Vec<EntityType>` из `result`, типы справочников и сведения о воронках |
| `entity_items(code)` | [crm.status.entity.items](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-entity-items.html) принимает строку `entityId` | `Vec<EntityItem>` из `result` с кодами, названиями и сортировкой |
| `add(&fields)` | [crm.status.add](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-add.html) принимает объект `fields` | Положительный `Id` созданной записи |
| `update(id, &fields)` | [crm.status.update](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-update.html) принимает `id` и `fields` | `bool` из `result`, включая `false` |
| `delete(id)` | [crm.status.delete](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-delete.html) принимает `id` и необязательный объект `params` | `bool` из `result`, включая `false` |

## Найти стадию

`EntityType.id` содержит код справочника, например `DEAL_STAGE`. В записи `Status` ему соответствует `entity_id`. Поле `status_id` хранит символьный код значения, например `NEW`. Для чтения или изменения самой записи передавайте её числовой `id`. В сокращённом результате `entity_items` такого ID нет.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::statuses::{ListParams, ListResult, Order, Sort};

async fn stages(client: &Client) -> Result<ListResult> {
    let params = ListParams {
        order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
        ..ListParams::for_entity("DEAL_STAGE")
    };
    client.statuses().list(&params).await
}
```

В фильтре значения `ENTITY_ID`, `STATUS_ID`, `SORT` и `SEMANTICS` передаются строками. Например, `Filter.sort` принимает `Some("0".into())`. В запросе на запись `SORT` передаётся числом. В ответах `SortIndex` читает целое число и его десятичную запись в строке. Приоритет сортировки соответствует порядку ключей в `Order`.

## Создать или изменить значение

Для записи нужны права администратора CRM. При создании передайте непустые `ENTITY_ID`, `STATUS_ID` и `NAME`. Для стадии можно указать `Semantics::InProgress` (пустая строка), `Success` (`S`) или `Failure` (`F`). Правила длины кода и положения стадий зависят от справочника. Для пользовательской воронки портал может добавить префикс к коду. Итоговый код можно прочитать через `get`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::statuses::{AddFields, UpdateFields};

async fn create_source(client: &Client) -> Result<Id> {
    let fields = AddFields::new("SOURCE", "EXAMPLE_FAIR", "Выставка");
    client.statuses().add(&fields).await
}

async fn rename_source(client: &Client, id: Id) -> Result<bool> {
    let fields = UpdateFields {
        name: Some("Отраслевая выставка".into()),
        ..Default::default()
    };
    client.statuses().update(id, &fields).await
}
```

Для изменения доступны `NAME`, `COLOR` и `SORT`. Отсутствующие поля пропускаются. Обычный `delete(id)` опускает `params`. Только явный вызов `delete(DeleteParams::forced(id))` передаёт `params.FORCED` со значением `"Y"` для удаления системного элемента. [Удаление стадии](https://apidocs.bitrix24.ru/api-reference/crm/status/crm-status-delete.html) может удалить и её роботов.

## Чтение ответов и повторы

- Пропущенные и равные `null` поля записи дают `None`. Исходный JSON с дополнительными полями доступен в `raw`. Не выводите его в журнал. `get` требует положительный совпадающий ID. Нулевой ID записи в списке отклоняется. У воронки допустим `CATEGORY_ID = 0`.
- Пустой массив в списках и пустой объект описаний полей допустимы. Пропущенный `total` даёт `None`, ноль даёт `Some(0)`. Отсутствующий или равный `null` результат метода вызывает ошибку.
- У типа справочника `SEMANTIC_INFO` может быть объектом или пустым массивом. В последнем случае поля `SemanticInfo` отсутствуют, а `raw` сохраняет `[]`. В записи стадии `EXTRA.SEMANTICS` содержит подсказку для интерфейса, например `process`. Поле `SEMANTICS` самой стадии хранится отдельно.
- Пять чтений используют `CallOptions::idempotent()`. После обрыва связи или HTTP 502 без кода API автоматически повторяются только чтения. Для трёх записей действует стандартная политика SDK. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах бюджета попыток. При конфликте `result` и `error` клиент возвращает ошибку протокола. Перед ручным повтором записи проверьте состояние справочника.

# Настройки смарт-процессов в REST v1

При включённой Cargo feature `typed` методы доступны через `client.crm_types()`, типы — в `bitrix24::typed::crm::types`. Нужен клиент REST v1 с адресом `/rest/…/`, скоупом `crm` и правами на соответствующую операцию. Для адреса REST v3 все семь методов возвращают `Error::V3Unsupported` до HTTP.

У смарт-процесса два идентификатора. Поле `id` типа `bitrix24::Id` указывает на запись настроек. По нему смарт-процесс изменяют и удаляют. Поле `entityTypeId` задаёт тип объектов CRM. Его значение имеет тот же тип `EntityTypeId`, который принимает [client.items()](typed-items.md). Оба идентификатора при чтении могут быть числами или десятичными строками. SDK отправляет их числами.

## Вызовы и ответы

В таблице указаны поля запроса и успешное значение внутри `bitrix24::Result`. Ссылки ведут в официальный справочник Битрикс24.

| Вызов SDK | Метод REST | Поля запроса | Результат |
| --- | --- | --- | --- |
| `list(&ListParams)` | [crm.type.list](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-list.html) | Необязательные `filter`, `order`, `start` | `ListResult` с `result.types` и внешними `next`, `total` |
| `get(id)` | [crm.type.get](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-get.html) | `id` | `CrmType` из `result.type` |
| `get_by_entity_type_id(kind)` | [crm.type.getByEntityTypeId](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-get-by-entity-type-id.html) | `entityTypeId` | `CrmType` из `result.type` |
| `fields()` | [crm.type.fields](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-fields.html) | Без параметров | `Fields` из `result.fields`, описания настроек по имени |
| `add(&TypeFields)` | [crm.type.add](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-add.html) | `fields` с обязательным `title` | Созданный `CrmType` из `result.type` |
| `update(id, &TypeFields)` | [crm.type.update](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-update.html) | `id` и `fields` с изменениями | Сохранённый `CrmType` из `result.type` |
| `delete(id)` | [crm.type.delete](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-delete.html) | `id` | `()` только при `"result": []` |

Удалить можно только смарт-процесс без элементов. При HTTP 200 с `result: null` удаление не подтверждено, SDK вернёт `Error::Protocol`. Для ответа с одной записью SDK проверяет положительный `id` и совпадение идентификатора с переданным в запросе.

## Поиск и чтение

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::crm::types::{CrmType, EntityTypeId, ListParams, ListResult, Order, Sort};

async fn first_page(client: &Client) -> Result<ListResult> {
    client.crm_types().list(&ListParams {
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        start: Some(0),
        ..Default::default()
    }).await
}

async fn settings(client: &Client, kind: EntityTypeId) -> Result<CrmType> {
    client.crm_types().get_by_entity_type_id(kind).await
}
```

- `list` читает одну страницу до 50 записей. Пустой массив `result.types` даёт пустой вектор. При наличии `next` преобразуйте смещение в `i64` через `i64::try_from` и передайте в `start`. Значение `start: Some(-1)` отключает `next` и `total`. Нулевой счётчик сохраняется как `Some(0)`.
- `filter` принимает объект REST v1, например `{"%title":"Поставка"}`. Для цифрового рабочего места укажите положительный `customSectionId` без префикса и без `logic` в корне фильтра. `Order` сохраняет приоритет ключей. Дубликат ключа вызывает `Error::Params` до отправки.
- В списке нет `relations` и `linkedUserFields`. Для чтения связей используйте один из двух методов получения настроек по идентификатору. Описания полей самих элементов доступны через `client.items().fields(kind)`.
- Пропущенные и равные `null` поля записей дают `None`. Исходный JSON с неизвестными полями остаётся в `raw`. Он может содержать персональные данные. У [настроек смарт-процесса](https://apidocs.bitrix24.ru/api-reference/crm/data-types.html) признаки `is*` приходят строками `"Y"` и `"N"`, а в описаниях полей `fields()` используются логические значения, включая `false`.

## Запись и повторы

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::types::{CrmType, TypeFields, YesNo};

async fn create(client: &Client) -> Result<CrmType> {
    client.crm_types().add(&TypeFields::new("Поставки")).await
}

async fn change(client: &Client, id: Id) -> Result<CrmType> {
    let mut fields = TypeFields {
        is_documents_enabled: Some(YesNo::No),
        ..Default::default()
    };
    fields.extra.insert("daysBeforeClose".into(), serde_json::Value::Null);
    client.crm_types().update(id, &fields).await
}
```

- При создании портал может назначить `entityTypeId` сам. Допустимы и явные значения от 128 до 191 включительно либо чётные числа от 1030. При обновлении этот идентификатор менять нельзя.
- `None` пропускает поле. Типизированное значение имеет приоритет над одноимённым ключом `extra`. В `days_before_close` можно передать от 0 до 365 дней. Явный JSON `null` снимает срок.
- Для обычных флагов используйте `YesNo`. Внутри `RelationInput` и `linked_user_fields` используйте `LinkFlag(true)` или `LinkFlag(false)`. Они передают строки `"true"` и `"false"`. При чтении значениями этих флагов будут `YesNo`.
- Переданная группа `parent` или `child` заменяет список связей этой группы. Пропущенная группа сохраняется. Предустановленные связи изменять нельзя. При ошибке сохранения связей остальные настройки уже могут быть записаны.
- Чтения используют `CallOptions::idempotent()`. Записи используют стандартную политику клиента. При `QUERY_LIMIT_EXCEEDED` допустим повтор в пределах лимита попыток. После обрыва соединения или HTTP 502 без кода REST клиент не повторяет запись. Перед ручным повтором проверьте состояние смарт-процесса.

# Воронки CRM в REST v1

Включите Cargo feature `typed` и используйте `client.categories()` с клиентом REST v1 и скоупом `crm`. На адресе REST v3 все шесть методов возвращают `Error::V3Unsupported` до отправки HTTP-запроса. Битрикс24 [остановил развитие методов воронок v1](https://apidocs.bitrix24.ru/api-reference/crm/universal/category/index.html). Для новых интеграций проверьте доступность нужного типа объекта в REST 3.0. Группа `categories()` предназначена для совместимости с v1.

Типы доступны в `bitrix24::typed::categories`. Используйте тот же `EntityTypeId`, что и в `client.items()`. Он определяет тип объекта CRM. Отдельный `bitrix24::Id` определяет воронку внутри этого типа.

| Вызов | Метод и параметры JSON | Значение в `bitrix24::Result` |
| --- | --- | --- |
| `list(&ListParams)` | [crm.category.list](https://apidocs.bitrix24.ru/api-reference/crm/universal/category/crm-category-list.html) принимает `entityTypeId`, необязательные `filter.code` и `isCategoryMenu` | `ListResult` с `categories: Vec<Category>` из `result.categories` и верхнеуровневым `total` |
| `get(&GetParams)` | [crm.category.get](https://apidocs.bitrix24.ru/api-reference/crm/universal/category/crm-category-get.html) принимает `entityTypeId` и `id` | `Category` из `result.category` |
| `fields(kind)` | [crm.category.fields](https://apidocs.bitrix24.ru/api-reference/crm/universal/category/crm-category-fields.html) принимает `entityTypeId` | `Fields` из `result.fields`, словарь описаний `Field` по имени |
| `add(kind, &fields)` | [crm.category.add](https://apidocs.bitrix24.ru/api-reference/crm/universal/category/crm-category-add.html) требует `entityTypeId` и `fields` с названием `name` | Созданная `Category` из `result.category` |
| `update(kind, id, &fields)` | [crm.category.update](https://apidocs.bitrix24.ru/api-reference/crm/universal/category/crm-category-update.html) принимает `entityTypeId`, `id` и `fields` | Обновлённая `Category` из `result.category` |
| `delete(kind, id)` | [crm.category.delete](https://apidocs.bitrix24.ru/api-reference/crm/universal/category/crm-category-delete.html) принимает `entityTypeId` и `id` | `()` только при явном `"result": null` |

## Получить воронки

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::categories::{Category, EntityTypeId, GetParams, ListParams, ListResult};

async fn general(client: &Client) -> Result<Category> {
    client.categories().get(&GetParams::new(EntityTypeId::DEAL, Id(0))).await
}

async fn menu(client: &Client, kind: EntityTypeId) -> Result<ListResult> {
    client.categories().list(&ListParams {
        is_category_menu: Some(true),
        ..ListParams::new(kind)
    }).await
}
```

- Список содержит все доступные пользователю воронки без постраничной навигации. Для точного поиска по коду задайте `filter: Some(Filter { code: "CATALOG_CONTRACTOR_CONTACT".into() })` у `ListParams` для `EntityTypeId::CONTACT`. В режиме меню доступен счётчик `counter`.
- Пустой массив `categories` даёт пустой вектор. Отсутствующий `total` даёт `None`, ноль даёт `Some(0)`. SDK принимает идентификаторы и `total` как числа и десятичные строки.
- В `Category` и `Field` отсутствующие поля и JSON `null` дают `None`. В ответе `isDefault` и `isSystem` используют строки `Y` и `N`, в SDK это `YesNo`. Описания полей содержат логические признаки, например `is_read_only: Some(false)`. Исходный JSON записи с дополнительными полями остаётся в `raw`. Не выводите его в журнал.
- Общая воронка сделок, контактов и компаний имеет ID `0`. Для `get` и `update` ID в ответе должен совпасть с запрошенным. Для `add` SDK требует положительный ID. Если ответ содержит `entityTypeId`, SDK проверяет его совпадение с запросом.

## Создать или изменить воронку

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::categories::{Category, CategoryFields, EntityTypeId};

async fn create(client: &Client, kind: EntityTypeId) -> Result<Category> {
    client.categories().add(kind, &CategoryFields {
        sort: Some(100),
        is_default: Some(false),
        ..CategoryFields::new("Поставка")
    }).await
}

async fn move_to_top(client: &Client, kind: EntityTypeId, id: Id) -> Result<Category> {
    client.categories().update(kind, id, &CategoryFields {
        sort: Some(0),
        ..Default::default()
    }).await
}
```

При создании SDK проверяет, что название содержит непробельный символ и не превышает 255 символов. Параметры `None` пропускаются, явные `false`, ноль и пустые строки передаются. Для дополнительных значений и явного JSON `null` используйте `extra`. При совпадении ключа приоритет у типизированного значения.

Для записи нужны права на управление воронками. Проверьте доступность полей через `fields(kind)`. В сделках менять `isDefault` нельзя. У дополнительных воронок сделок доступны `originId` и `originatorId`. В смарт-процессе назначение новой воронки по умолчанию снимает этот признак с прежней.

## Ограничения удаления

Метод [crm.category.delete](https://apidocs.bitrix24.ru/api-reference/crm/universal/category/crm-category-delete.html) запрещает удалять системные воронки и воронки, в которых есть элементы.

- В сделках общую воронку по умолчанию (`Id(0)`) нельзя удалить, даже если она пуста.
- В смарт-процессе нельзя удалить воронку по умолчанию, пока в этом смарт-процессе есть хотя бы один элемент. Это ограничение действует, даже если все элементы находятся в других воронках.

## Повторы

Чтения `list`, `get`, `fields` используют `CallOptions::idempotent()`. Записи используют стандартную политику клиента. После обрыва связи или HTTP 5xx без кода ошибки клиент повторяет только чтения. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах лимита попыток. Перед ручным повтором записи проверьте состояние воронки.

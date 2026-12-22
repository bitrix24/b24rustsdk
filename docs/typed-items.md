# Универсальные методы CRM в REST v1

Включите Cargo feature `typed` и вызовите `client.items()` у клиента REST v1 с адресом `/rest/…/` и правами на `crm`. Все типы ниже доступны в `bitrix24::typed::crm::items`. На адресе REST v3 `/rest/api/…/` каждый из шести методов вернёт `Error::V3Unsupported` до отправки HTTP-запроса.

Битрикс24 помечает `crm.item.*` как устаревшие методы. В REST 3.0 тип объекта входит в имя метода. Например, для сделки вместо `crm.item.list` с `entityTypeId = 2` используется `crm.deal.list`. Для документов CRM и КЭДО в [руководстве по переходу на REST 3.0](https://apidocs.bitrix24.ru/api-reference/crm/migration.html) пока рекомендованы универсальные методы предыдущей версии.

## Параметры и ответы

`EntityTypeId` задаёт тип объекта, а `bitrix24::Id` идентифицирует запись внутри этого типа. Для сделки используйте `EntityTypeId::DEAL`. Для смарт-процесса передайте в `EntityTypeId::new` значение поля `entityTypeId` из [crm.type.list](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-list.html). Оба идентификатора отправляются числами. SDK читает их и из чисел, и из десятичных строк.

В таблице приведены имена полей JSON и успешные значения внутри `bitrix24::Result`. Ссылки ведут на официальные описания методов.

| Вызов | REST | Параметры запроса | Успешный результат |
| --- | --- | --- | --- |
| `get(&GetParams)` | [crm.item.get](https://apidocs.bitrix24.ru/api-reference/crm/universal/crm-item-get.html) | `entityTypeId`, `id` | `Item` из `result.item` |
| `list(&ListParams)` | [crm.item.list](https://apidocs.bitrix24.ru/api-reference/crm/universal/crm-item-list.html) | `entityTypeId`, при необходимости `select`, `filter`, `order`, `start` | `ListResult` с записями из `result.items` и верхнеуровневыми `next` и `total` |
| `add(kind, &fields)` | [crm.item.add](https://apidocs.bitrix24.ru/api-reference/crm/universal/crm-item-add.html) | `entityTypeId`, `fields` | Созданный `Item` из `result.item` |
| `update(kind, id, &fields)` | [crm.item.update](https://apidocs.bitrix24.ru/api-reference/crm/universal/crm-item-update.html) | `entityTypeId`, `id`, `fields` | Обновлённый `Item` из `result.item` |
| `delete(kind, id)` | [crm.item.delete](https://apidocs.bitrix24.ru/api-reference/crm/universal/crm-item-delete.html) | `entityTypeId`, `id` | `()` только при `"result": []` |
| `fields(kind)` | [crm.item.fields](https://apidocs.bitrix24.ru/api-reference/crm/universal/crm-item-fields.html) | `entityTypeId` | `Fields` из `result.fields`, словарь описаний `Field` по имени поля |

По умолчанию клиент пропускает `useOriginalUfNames`, и портал использует camelCase. Вызов `client.items().use_original_uf_names(YesNo::Yes)` передаёт `"useOriginalUfNames":"Y"` для исходных имён вида `UF_CRM_…`. Режим `YesNo::No` явно передаёт `"N"`. Настройка действует на выбранную группу вызовов. Метод `delete` принимает только два идентификатора. SDK сохраняет написание ключей в `select`, `filter`, `order` и `extra`.

## Чтение и сортировка

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::items::{EntityTypeId, GetParams, Item, ListParams, ListResult, Order, Sort};
use serde_json::json;

async fn deals(client: &Client, owner: Id) -> Result<ListResult> {
    let query = ListParams {
        select: Some(vec!["id".into(), "title".into()]),
        filter: Some([("assignedById".into(), json!(owner))].into_iter().collect()),
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        start: Some(0),
        ..ListParams::new(EntityTypeId::DEAL)
    };
    client.items().list(&query).await
}

async fn smart_item(client: &Client, id: Id) -> Result<Item> {
    let kind = EntityTypeId::new(1268);
    client.items().get(&GetParams::new(kind, id)).await
}
```

- `filter` — JSON-объект с условиями вида `{">id": 10, "@stageId": ["NEW", "WON"]}`. Для пользовательских полей типа `boolean` в фильтре используйте `1` и `0`. По полю `fm` нельзя фильтровать и сортировать. Для чтения используйте `select: ["*"]` или пропустите `select`. В описании `crm.item.list` допускается явный выбор `fm`, а [справочник полей](https://apidocs.bitrix24.ru/api-reference/crm/universal/object-fields.html) ограничивает его. Проверяйте результат на своём портале.
- `Order` сохраняет приоритет ключей. В примере сервер сначала сортирует по названию, а при совпадении — по убыванию ID. Повтор ключа даёт `Error::Params` до отправки запроса.
- `list` возвращает одну страницу до 50 записей. Для продолжения преобразуйте смещение из `next` с помощью `i64::try_from` и передайте в `start`. Если `next` отсутствует, следующей страницы нет. SDK различает отсутствующий `total` и `Some(0)`. Значение `start: Some(-1)` передаётся как есть. Ограничения режима без подсчёта описаны в [рекомендациях для больших выборок](https://apidocs.bitrix24.ru/settings/performance/huge-data.html).
- Пустая страница имеет форму `{"result":{"items":[]}}`. Если `items` отсутствует, имеет другой тип или содержит элементы, которые не являются объектами, SDK вернёт `Error::Protocol`.
- В `Item` и `Field` пропущенное поле и JSON `null` дают `None`. В списке может отсутствовать даже `id`. Если в записи есть `entityTypeId`, он должен совпадать с типом из запроса. Для `get`, `add` и `update` SDK требует положительный `result.item.id`. Для `get` и `update` он должен совпадать с запрошенным ID.
- `raw` хранит исходный JSON записи или описания поля в `Box<RawValue>`. Например, `bitrix24::unwrap_key(&item.raw, "fm")` извлекает мультиполя. В `raw` могут быть персональные данные. Не выводите их в журнал.

## Изменение полей и повторы

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::items::{EntityTypeId, Item, ItemFields, YesNo};

async fn update_deal(client: &Client, id: Id) -> Result<Item> {
    let fields = ItemFields {
        title: Some("Поставка оборудования".into()),
        opened: Some(YesNo::No),
        ..Default::default()
    };
    client.items().update(EntityTypeId::DEAL, id, &fields).await
}
```

При создании и изменении `ItemFields` пропускает поля со значением `None`. Ноль, пустая строка и пустой список отправляются. Для `opened` используйте `YesNo`. В `extra` можно указать дополнительные поля и явный JSON `null`. При совпадении ключа заданное типизированное значение имеет приоритет. Портал может проигнорировать неизвестное поле, поэтому проверяйте имена и доступность через `fields(kind)`.

Чтения `get`, `list` и `fields` используют `CallOptions::idempotent()` и лимит попыток клиента. Записи `add`, `update` и `delete` используют стандартную политику клиента. При обрыве соединения или HTTP 502 без кода REST клиент не повторяет запись. Перед ручным повтором проверьте состояние элемента. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах лимита клиента.

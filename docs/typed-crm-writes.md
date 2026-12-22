# Изменение сделки и удаление записей CRM в REST 3.0

Включите Cargo feature `typed` и используйте `client.crm()` с адресом REST 3.0 вида `/rest/api/…/`. Нужны скоуп `crm` и права на изменение или удаление соответствующей записи.

| Вызов SDK | Метод REST 3.0 | Тело POST |
| --- | --- | --- |
| `deal_update(id, &fields)` | [crm.deal.update](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-update-rest-v3.html) | `{"id":42,"fields":{"opened":false}}` |
| `deal_delete(id)` | [crm.deal.delete](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) | `{"id":42}` |
| `contact_delete(id)` | [crm.contact.delete](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) | `{"id":42}` |
| `company_delete(id)` | [crm.company.delete](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) | `{"id":42}` |

Все четыре метода принимают положительный `bitrix24::Id` записи и отправляют его числом. Для адреса REST v1 SDK возвращает `Error::V1Unsupported`, для нулевого ID на REST 3.0 — `Error::Params`. В обоих случаях HTTP-запрос не отправляется.

## Изменить сделку

```no_run
use bitrix24::typed::crm::DealFields;
use bitrix24::{Client, Id, Result};

async fn move_to_default_pipeline(client: &Client, deal_id: Id) -> Result<bool> {
    let fields = DealFields {
        category_id: Some(Id(0)),
        stage_id: Some("NEW".into()),
        opened: Some(false),
        ..Default::default()
    };
    client.crm().deal_update(deal_id, &fields).await
}
```

- `None` пропускает поле. Существующее значение сохраняется. Явные `false`, ноль и пустая строка передаются. У [полей сделки](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/fields-deal.html) значение `categoryId: 0` обозначает общую воронку.
- Для дополнительных полей используйте `DealFields::extra`. Например, `fields.extra.insert("companyId".into(), serde_json::Value::Null)` снимает привязку к компании, а `fields.extra.insert("contactsId".into(), serde_json::json!([]))` очищает список контактов. При совпадении имён типизированное значение имеет приоритет.
- При переносе сделки передавайте `categoryId` и `stageId` новой воронки вместе. Смена стадии может запустить автоматизацию. Если передать только стадию из другой воронки, сервер может вернуть `true` и оставить прежнюю стадию. Пустой объект `fields` или пустой `title` также могут дать `true` без изменений.
- Для проверки результата вызовите `deal_get` с нужным набором полей. У прочитанной сделки пропуски и JSON `null` представлены как `None`. Исходная запись доступна через `Deal.raw` и может содержать персональные данные. Не выводите её в журнал.

## Удалить запись

```no_run
use bitrix24::{Client, Id, Result};

async fn remove_contact(client: &Client, contact_id: Id) -> Result<bool> {
    client.crm().contact_delete(contact_id).await
}
```

По [контракту удаления](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) успешный ответ имеет вид `{"result":{"result":true}}`. Для обновления и удаления SDK возвращает `bitrix24::Result<bool>` и сохраняет вложенное `false` как `Ok(false)`. Удаление подтверждает только `Ok(true)`. Пропуск флага, плоский `{"result":true}`, `null`, массив и строка вместо логического значения приводят к `Error::Protocol`. Если сервер сообщил, что запись не найдена, SDK сохраняет ошибку REST и её код в `Error::Api`.

## Повторы

Все четыре вызова используют стандартную политику записи клиента. После обрыва соединения или HTTP 502 без кода REST клиент не повторяет запрос автоматически. При явном отказе `QUERY_LIMIT_EXCEEDED` возможен повтор в пределах бюджета попыток. Перед ручным повтором проверьте текущее состояние записи.

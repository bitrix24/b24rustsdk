# Реквизиты компании и контакта в REST 3.0

Включите feature `typed` и используйте клиент с адресом `/rest/api/…/` и доступом к `crm`. Выберите `Owner::Company` для компании или `Owner::Contact` для контакта. От выбора зависят сегмент пути и имя поля владельца. Все запросы отправляются как JSON через POST. На REST v1 SDK возвращает `Error::V1Unsupported` до отправки.

| Метод | Параметры REST | Результат в `bitrix24::Result` |
| --- | --- | --- |
| [`get(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-get-rest-v3.html) | ID реквизита в `id`, необязательный `select` | `Requisite` из `result.item` |
| [`list(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-list-rest-v3.html) | Фильтр по владельцу, необязательные `select`, `order`, `pagination` | Одна страница `Vec<Requisite>` из `result.items` |
| [`add(owner_id, &fields)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-add-rest-v3.html) | В `fields` обязательны владелец, `presetId` и `name` | Положительный `Id` из `result.id` |
| [`update(id, &fields)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-update-rest-v3.html) | ID реквизита и объект `fields` с изменениями | `bool` из `result.result`, включая `false` |
| [`delete(id)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-delete-rest-v3.html) | ID реквизита | `bool` из `result.result`, включая `false` |

## Прочитать реквизит и страницу

`ListParams::new` принимает ID владельца. SDK формирует единственное условие фильтра, например `[["companyId","=",17]]` для компании. Для контакта ключ меняется на `contactId`. Сортировка доступна только по `id`. Для следующей страницы увеличивайте `offset`. Значение `limit` должно быть положительным, по умолчанию сервер возвращает до 50 записей. Поле `page` оставьте пустым.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, records::{ListParams, Requisite}};
use bitrix24::typed::restv3::{Direction, GetParams, Pagination};

async fn company_page(client: &Client, company_id: Id) -> Result<Vec<Requisite>> {
    let params = ListParams {
        select: Some(vec!["id".into(), "name".into(), "companyId".into(), "presetId".into()]),
        order: Some(Direction::Desc),
        pagination: Some(Pagination { limit: Some(20), offset: Some(0), page: None }),
        ..ListParams::new(company_id)
    };
    client.crm().requisites(Owner::Company).list(&params).await
}

async fn contact_record(client: &Client, requisite_id: Id) -> Result<Requisite> {
    client.crm().requisites(Owner::Contact).get(&GetParams {
        select: Some(vec!["id".into(), "contactId".into(), "addresses.city".into(),
                          "bankRequisites.name".into()]),
        ..GetParams::new(requisite_id)
    }).await
}
```

Без `select` ожидается `id`. Явная выборка может его исключить. Отсутствующие поля и `null` дают `None`. SDK проверяет положительные ID реквизита, владельца и шаблона, а также соответствие полученных ID запросу. Исходный объект со всеми неизвестными полями доступен в `raw`. Он может содержать персональные данные. Не записывайте его в журнал.

## Создать и изменить реквизит

Выберите шаблон, подходящий владельцу. Сверьте его состав со [справочником полей](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/index.html). Дополнительные поля шаблона передавайте через `extra` в camelCase. При совпадении ключа приоритет у типизированного значения. Состав шаблона проверяет сервер.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, records::RequisiteFields};
use serde_json::json;

async fn create(client: &Client, company_id: Id, preset_id: Id) -> Result<Id> {
    let mut fields = RequisiteFields::new(preset_id, "Основной");
    fields.extra.insert("vatNumber".into(), json!("EXAMPLE"));
    client.crm().requisites(Owner::Company).add(company_id, &fields).await
}

async fn rename(client: &Client, requisite_id: Id) -> Result<bool> {
    let fields = RequisiteFields {
        name: Some("Для договоров".into()),
        ..Default::default()
    };
    client.crm().requisites(Owner::Company).update(requisite_id, &fields).await
}
```

Для создания передайте ID владельца отдельно. При обновлении владелец сохраняется, шаблон можно сменить. Пустое имя недопустимо. Поля со значением `None` пропускаются, а для явного `null` у допускающего его поля используйте `extra`. Адреса и банковские реквизиты записываются отдельными методами. Удаление реквизита удаляет и связанные с ним адреса и банковские реквизиты.

Чтения используют `CallOptions::idempotent()`. При потере ответа или HTTP 5xx без кода REST запись автоматически не повторяется. Сверьте состояние перед ручным повтором. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах бюджета попыток.

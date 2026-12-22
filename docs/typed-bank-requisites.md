# Банковские реквизиты компании или контакта в REST 3.0

Включите Cargo feature `typed`. Нужны скоуп `crm` и права на просмотр или изменение владельца. Выберите `Owner::Company` для компании или `Owner::Contact` для контакта. На адресе v1 все пять методов вернут `Error::V1Unsupported` до HTTP.

**У банковской записи и её родительского реквизита разные ID.** В примерах банковская запись `9` относится к реквизиту `37`. Вызовы идут через `client.crm().requisites(owner)` по пути `/rest/api/…/crm.<тип>.requisite.bankrequisite.*`.

| Метод SDK | Параметры JSON | Результат |
| --- | --- | --- |
| [`bank_get(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-get-rest-v3.html) | `{"id":9,"select":["name","bik"]}` | `BankRequisite` из `result.item` |
| [`bank_list(requisite_id, &params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-list-rest-v3.html) | `{"filter":["requisiteId","=",37]}`, необязательно `select`, `order`, `pagination` | Одна страница `Vec<BankRequisite>` из `result.items` |
| [`bank_add(requisite_id, &fields)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-add-rest-v3.html) | `{"fields":{"requisiteId":37,"name":"Основной счёт"}}` | Созданная запись из `result.item` |
| [`bank_update(id, &fields)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-update-rest-v3.html) | `{"id":9,"fields":{"comments":"Для оплаты"}}` | Изменённая запись из `result.item` |
| [`bank_delete(id)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-delete-rest-v3.html) | `{"id":9}` | `bool` из `result.result`, включая `false`. Родительский реквизит сохраняется |

## Получить счета одного реквизита

`bank_list` сам формирует единственное условие фильтра без внешнего массива. Оставьте `ListParams.filter` пустым (`None`). Для страницы укажите положительный `limit` и при необходимости `offset`. Параметр `page`, сортировка по `requisiteId` и выбор `companyId` или `contactId` недоступны.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, banks::BankRequisite};
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};

async fn accounts(client: &Client, requisite_id: Id) -> Result<Vec<BankRequisite>> {
    let api = client.crm().requisites(Owner::Company);
    api.bank_list(requisite_id, &ListParams {
        select: Some(vec!["id".into(), "requisiteId".into(), "name".into()]),
        order: Order(vec![Sort::asc("name"), Sort::asc("id")]),
        pagination: Some(Pagination { limit: Some(10), ..Default::default() }),
        ..Default::default()
    }).await
}
```

## Добавить банковскую запись

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, banks::{BankFields, BankRequisite}};

async fn add_account(client: &Client, requisite_id: Id) -> Result<BankRequisite> {
    let api = client.crm().requisites(Owner::Contact);
    let mut fields = BankFields::new("Основной счёт");
    fields.bank_account_currency = Some("RUB".into());
    api.bank_add(requisite_id, &fields).await
}
```

При добавлении обязательно непустое название до 255 символов. Для изменения передайте хотя бы одно поле. В `BankFields.extra` можно задать дополнительные поля и явный `null`. Значения типизированных полей имеют приоритет. Передавать `id` и `requisiteId` в `extra` нельзя. Перенос записи к другому реквизиту недоступен.

[Набор банковских полей](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/index.html) зависит от страны шаблона. Пропущенные значения и `null` дают `None`. Если все выбранные поля недоступны, `bank_get` принимает пустую проекцию `item: []`. Если выбран `name`, пустой ответ приведёт к `Error::Protocol`. Исходная запись остаётся в `raw`. Не выводите её в журнал.

В полной записи обязательны положительные `id` и `requisiteId`. При явном `select` можно опустить любой из них. SDK сверяет полученные идентификаторы с параметрами запроса. Неверная форма или несовпадение дают `Error::Protocol` для всего ответа.

Чтение допускает повторы по политике клиента. После HTTP 502 без кода REST SDK не повторяет запись. Перед ручным повтором добавления проверьте список счетов.

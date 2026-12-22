# Адреса реквизита в REST 3.0

Включите Cargo feature `typed` и используйте клиент REST v3 со скоупом `crm`. В `client.crm().requisites(owner)` выберите `Owner::Company` для компании или `Owner::Contact` для контакта. Владелец должен соответствовать реквизиту. Для чтения нужны права просмотра владельца, для записи — права изменения. На адресе REST v1 все пять вызовов возвращают `Error::V1Unsupported` до HTTP.

[Ключ адреса](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/index.html#address-fields) состоит из двух положительных ID. `requisiteId` указывает на реквизит, `typeId` задаёт тип адреса. Например, `1` означает фактический адрес, `6` — юридический. У реквизита может быть один адрес каждого типа.

| Метод SDK и официальный контракт | Параметры запроса | Результат |
| --- | --- | --- |
| [address_get](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-get-rest-v3.html) | `requisiteId`, `typeId` и необязательный `select` | `Address` из `result.item` |
| [address_list](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-list-rest-v3.html) | Обязательный `filter`, необязательные `select`, `order`, `pagination` | `Vec<Address>` из `result.items`, включая пустой массив |
| [address_add](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-add-rest-v3.html) | Оба ID и данные адреса внутри `fields` | `AddressId` из `result.id`, обе части должны совпасть с запросом |
| [address_update](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-update-rest-v3.html) | Оба ID на верхнем уровне, изменения внутри `fields` | `bool` из `result.result` |
| [address_delete](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-address-delete-rest-v3.html) | `requisiteId` и `typeId` на верхнем уровне | `bool` из `result.result` |

## Прочитать адрес

По умолчанию `address_get` и `address_list` запрашивают все поля. При явном выборе полей можно опустить часть ключа или весь ключ. SDK проверяет выбранные ID и сверяет все полученные ID с запросом. Число и десятичная строка читаются как `Id`. Отсутствующее поле и `null` дают `None`, пустая строка сохраняется. Исходный JSON в `raw` включает дополнительные поля. Не выводите его в журнал.

```rust
use bitrix24::Id;
use bitrix24::typed::crm::requisites::addresses::{Address, AddressGetParams, AddressId};
use serde_json::json;

let id = AddressId::new(Id(42), Id(6));
assert_eq!(serde_json::to_value(AddressGetParams::new(id))?,
           json!({"requisiteId":42,"typeId":6}));
let row: Address = serde_json::from_str(
    r#"{"requisiteId":"42","typeId":6,"postalCode":"00123","address2":""}"#,
)?;
assert_eq!(row.requisite_id, Some(id.requisite_id));
assert_eq!(row.postal_code.as_deref(), Some("00123"));
assert_eq!(row.address2.as_deref(), Some(""));
# Ok::<(), serde_json::Error>(())
```

## Получить страницу адресов контакта

`address_list` добавляет условие `["requisiteId","=",42]` для реквизита 42. Укажите в `ListParams.filter` только дополнительные условия. Повторный фильтр по `requisiteId` запрещён и внутри групп. Сервис передаёт направления `asc` и `desc` в порядке приоритета. Размер страницы по умолчанию равен 50, допустимый `limit` — от 1 до 1000. Используйте смещение `offset`. Параметр `page` для адресов не поддерживается.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, addresses::Address};
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};

async fn addresses(client: &Client, requisite: Id) -> Result<Vec<Address>> {
    let params = ListParams {
        select: Some(vec!["typeId".into(), "city".into(), "postalCode".into()]),
        order: Order(vec![Sort::asc("typeId")]),
        pagination: Some(Pagination { limit: Some(50), offset: Some(0), page: None }),
        ..Default::default()
    };
    client.crm().requisites(Owner::Contact).address_list(requisite, &params).await
}
```

## Создать и изменить адрес компании

При создании заполните хотя бы одно поле адреса. При обновлении передайте хотя бы одно изменение. `extra` позволяет передавать дополнительные поля и явный `null`. При совпадении ключей типизированное значение имеет приоритет. Идентификаторы передавайте только через `AddressId`. Портал сверяет `countryCode` с названием страны в `country`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, addresses::{AddressFields, AddressGetParams, AddressId}};

async fn create(client: &Client, requisite: Id) -> Result<bool> {
    let api = client.crm().requisites(Owner::Company);
    let key = AddressId::new(requisite, Id(6));
    let fields = AddressFields { city: Some("Пример".into()), ..Default::default() };
    let id = api.address_add(key, &fields).await?;
    let _address = api.address_get(&AddressGetParams::new(id)).await?;
    let changes = AddressFields { address2: Some("Офис 5".into()), ..Default::default() };
    api.address_update(id, &changes).await
}
```

Вызов `api.address_delete(id)` удаляет только адрес указанного типа. Реквизит и остальные адреса сохраняются. `address_update` и `address_delete` возвращают флаг сервера, включая `false`. Неверная форма результата или несовпадение ключей вызывает `Error::Protocol`.

После HTTP 502 без кода API клиент повторяет только чтения в пределах бюджета попыток. Перед ручным повтором записи с неизвестным исходом проверьте адрес через `address_get` или `address_list`.

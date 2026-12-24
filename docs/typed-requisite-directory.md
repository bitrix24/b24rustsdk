# Списки реквизитов и банковских счетов в REST 3.0

Включите Cargo feature `typed` и используйте клиент REST v3 со скоупом `crm`. Сервис `client.crm().requisite_directory()` возвращает одну страницу за вызов.

| Метод SDK | Когда использовать | Тип строки |
| --- | --- | --- |
| [`list(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-requisite-list-rest-v3.html) | Поиск по реквизитам всех компаний и контактов, включая свои компании. Нужны права администратора | `DirectoryRequisite` |
| [`company_banks(company_id, &params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-bank-requisite-list-rest-v3.html) | Счета по всем реквизитам одной компании. Нужен доступ на просмотр компании | `BankRequisite` |
| [`contact_banks(contact_id, &params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-bank-requisite-list-rest-v3.html) | Счета по всем реквизитам одного контакта. Нужен доступ на просмотр контакта | `BankRequisite` |

## Найти реквизиты компаний

В общем списке владельца задаёт пара `ownerTypeId` и `ownerId`. Для контакта тип равен `3`, для компании — `4`. Без `select` сервер возвращает только `id`. Вложенные `addresses` и `bankRequisites` доступны [при запросе реквизитов конкретного владельца](typed-owner-requisites.md).

`filter` содержит массив [условий и групп REST 3.0](https://apidocs.bitrix24.ru/api-reference/rest-v3.html). SDK передаёт группы с массивом `conditions` без изменений. На любом уровне вложенности ключ `type` можно пропустить. Если ключ указан, допустима только строка `"filter"`. При другом значении, включая `null`, SDK возвращает `Error::Params` до отправки запроса.

Доступные поля зависят от метода. Например, фильтр по `inn` поддерживается, а по `name` отклоняется. Сортировка доступна по `ownerId` и `id` в порядке приоритета, указанном в `Order`.

Для `ownerTypeId` сравнение принимает одно число, `in` — непустой массив, а `between` — две границы в массиве. Допустимы только числа `3` и `4`. Сокращённая запись `["ownerTypeId", [3, 4]]` равнозначна `["ownerTypeId", "in", [3, 4]]`. Неверная форма операнда даёт `Error::Params` до HTTP, в том числе внутри группы.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::crm::requisite_directory::DirectoryRequisite;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use serde_json::json;

async fn companies(client: &Client, offset: u64) -> Result<Vec<DirectoryRequisite>> {
    let params = ListParams {
        filter: Some(vec![json!(["ownerTypeId", "=", 4]), json!(["active", "=", true])]),
        select: Some(vec!["id".into(), "ownerTypeId".into(), "ownerId".into(), "name".into()]),
        order: Order(vec![Sort::asc("ownerId"), Sort::asc("id")]),
        pagination: Some(Pagination { limit: Some(25), offset: Some(offset), ..Default::default() }),
    };
    client.crm().requisite_directory().list(&params).await
}
```

## Получить счета владельца

Передайте положительный ID компании или контакта и оставьте `ListParams.filter` равным `None`. SDK сформирует единственное плоское условие `["companyId","=",12]` либо `["contactId","=",27]`. Внешний массив и дополнительные условия для этих методов недопустимы.

В `select` можно включать `requisiteId`, чтобы сгруппировать счета по реквизиту. Поля `companyId` и `contactId` для выбора недоступны. Без `select` состав банковских полей зависит от [страны шаблона](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/index.html). Сортировать можно по `id`, `name` и банковским полям. Сортировка по `requisiteId` недоступна. Для счетов одного конкретного реквизита используйте [`bank_list`](typed-bank-requisites.md).

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::banks::BankRequisite;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};

async fn accounts(client: &Client) -> Result<(Vec<BankRequisite>, Vec<BankRequisite>)> {
    let api = client.crm().requisite_directory();
    let params = ListParams {
        select: Some(vec!["id".into(), "requisiteId".into(), "bankName".into()]),
        order: Order(vec![Sort::asc("bankName"), Sort::asc("id")]),
        pagination: Some(Pagination { limit: Some(25), ..Default::default() }),
        ..Default::default()
    };
    let company = api.company_banks(Id(12), &params).await?;
    let contact = api.contact_banks(Id(27), &params).await?;
    Ok((company, contact))
}
```

## Страница и ошибки

- Для следующей страницы задайте `offset` с учётом числа уже прочитанных строк. Допустимы смещения от нуля и положительный `limit`. Параметр `page` и повтор одного ключа сортировки дают `Error::Params` до HTTP.
- Все три метода ожидают объект `result` с массивом объектов `items`. Пустой массив даёт пустой `Vec`. Неверная форма или недопустимый идентификатор дают `Error::Protocol` для всей страницы.
- При явном `select` можно опустить идентификаторы. Выбранные `id`, `ownerId`, `presetId` и `requisiteId` должны быть положительными.
- Без `select` или при выборе `name` банковская запись должна содержать [непустое название счёта](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-add-rest-v3.html). Пропуск поля, `null`, пустая строка или одни пробелы приводят к ошибке всей страницы. Название банка `bankName` может быть `null`.
- Для остальных необязательных полей пропуск и `null` дают `None`. Исходная строка со всеми дополнительными полями доступна в `raw`. Не записывайте её в журнал.
- На REST v1 все три метода возвращают `Error::V1Unsupported` до HTTP. Чтения используют политику повторов клиента, в том числе при HTTP 502, и [общий таймаут вызова](call-timeout.md).

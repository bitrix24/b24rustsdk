# Банковские реквизиты CRM в REST v1

Включите Cargo feature `typed` и используйте `client.bank_details()` с адресом REST v1 и скоупом `crm`. Типы доступны в `bitrix24::typed::bank_details`. Битрикс24 помечает эти методы как `DEPRECATED`. На клиенте REST v3 каждый вызов возвращает `Error::V3Unsupported` с точным именем метода до проверки параметров и отправки запроса.

У одного реквизита компании или контакта может быть несколько банковских реквизитов. В поле `ENTITY_ID` передавайте ID родительского [реквизита](typed-requisites.md). Для чтения, изменения и удаления одной банковской записи используйте её собственный `ID`.

| Вызов SDK | Метод и параметры | Результат |
| --- | --- | --- |
| `fields()` | [crm.requisite.bankdetail.fields](https://apidocs.bitrix24.ru/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-fields.html) без параметров | `Fields` из `result`, словарь описаний по коду поля |
| `get(id)` | [crm.requisite.bankdetail.get](https://apidocs.bitrix24.ru/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-get.html) принимает `id` | Объект `BankDetail` с запрошенным ID из `result` |
| `list(&params)` | [crm.requisite.bankdetail.list](https://apidocs.bitrix24.ru/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-list.html) принимает необязательные `select`, `filter`, `order` и `start` | `ListResult` с массивом `bank_details` из `result` и внешними `next`, `total` |
| `add(&fields)` | [crm.requisite.bankdetail.add](https://apidocs.bitrix24.ru/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-add.html) принимает объект `fields` | Положительный `Id` новой записи |
| `update(id, &fields)` | [crm.requisite.bankdetail.update](https://apidocs.bitrix24.ru/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-update.html) принимает `id` и объект `fields` | `bool` из `result`, включая `false` |
| `delete(id)` | [crm.requisite.bankdetail.delete](https://apidocs.bitrix24.ru/api-reference/crm/requisites/bank-detail/crm-requisite-bank-detail-delete.html) принимает `id` | `bool` из `result`, включая `false` |

## Прочитать одну страницу

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::bank_details::{ListParams, ListResult, Order, Sort};
use serde_json::json;

async fn accounts(client: &Client, requisite: Id, start: Option<u64>) -> Result<ListResult> {
    let params = ListParams {
        select: Some(vec!["ID".into(), "NAME".into(), "RQ_BANK_NAME".into()]),
        filter: Some([("ENTITY_ID".into(), json!(requisite))].into_iter().collect()),
        order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
        start,
    };
    client.bank_details().list(&params).await
}
```

Страница содержит до 50 записей. Для первой передайте `None`, для следующей — значение `page.next`. Завершите обход при `next == None`. У `total` значение `None` означает, что сервер пропустил счётчик, а `Some(0)` означает ноль совпадений.

При пустом или пропущенном `select` сервер выбирает все доступные поля. В этом случае и при выборе `ID` или `*` SDK требует положительный ID в каждой строке. В остальных выборках ID может отсутствовать. Если сервер вернул `ENTITY_TYPE_ID`, допустимо только значение `8` (реквизит).

Пропущенное поле и JSON `null` дают `None`. ID и `SORT` могут прийти числами или десятичными строками. Номера счетов и коды банка остаются строками с ведущими нулями. `RQ_BIK` и `RQ_BIC` — разные поля. У записи и описания поля есть `raw` с исходным JSON, включая неизвестные ключи. Не записывайте банковские данные и `raw` в журнал.

```rust
use bitrix24::typed::bank_details::{BankDetail, SortIndex};

let row: BankDetail = serde_json::from_str(
    r#"{"RQ_ACC_NUM":"000123","RQ_BIK":"00123","SORT":"0","COMMENTS":null}"#,
)?;
assert_eq!(row.rq_acc_num.as_deref(), Some("000123"));
assert_eq!(row.rq_bik.as_deref(), Some("00123"));
assert_eq!(row.sort, Some(SortIndex(0)));
assert!(row.id.is_none() && row.comments.is_none());
# Ok::<(), serde_json::Error>(())
```

## Создать и изменить банковский реквизит

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::bank_details::BankDetailFields;

async fn create(client: &Client, requisite: Id) -> Result<Id> {
    let mut fields = BankDetailFields::new(requisite, "Основной счёт");
    fields.rq_bank_name = Some("Банк Пример".into());
    client.bank_details().add(&fields).await
}

async fn rename(client: &Client, id: Id) -> Result<bool> {
    let fields = BankDetailFields {
        name: Some("Резервный счёт".into()),
        ..Default::default()
    };
    client.bank_details().update(id, &fields).await
}
```

Для `add` передайте положительный `ENTITY_ID` и непустое `NAME`. В примере ответа `fields` у `NAME` стоит `isRequired: false`, но в контракте `add` название обязательно. Если указываете `COUNTRY_ID`, выберите страну шаблона родительского реквизита. SDK проверяет, что ID положительный. Сам шаблон SDK не запрашивает.

Для `update` укажите хотя бы одно изменение. В списке полей этого метода отсутствуют `ENTITY_ID` и `COUNTRY_ID`, поэтому SDK принимает их только при создании.

В `extra` можно передать дополнительные поля и явный `null`. SDK передаёт это значение серверу. Эффект зависит от поля, очистка не гарантирована. При совпадении ключей типизированное значение имеет приоритет. SDK проверяет регистр известных кодов, типы и [ограничения длины строк](https://apidocs.bitrix24.ru/api-reference/crm/field-length-limits.html) в символах. `ID`, `ENTITY_TYPE_ID`, даты и авторы создания и изменения доступны только для чтения. Ошибки параметров дают `Error::Params` до HTTP. Неверная форма `result`, несовпадение ID в `get` и конфликт `result` с `error` дают `Error::Protocol`.

## Повторы

Чтение через `fields`, `get` и `list` использует `CallOptions::idempotent()`. При обрыве связи, тайм-ауте попытки или HTTP 502 без кода API клиент может повторить чтение. После такого сбоя `add`, `update` и `delete` автоматически не повторяются. Проверьте результат через `get` или `list` перед ручным повтором. При явном отказе, например `QUERY_LIMIT_EXCEEDED`, клиент может повторить запись в пределах числа попыток.

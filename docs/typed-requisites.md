# Реквизиты контактов и компаний в REST v1

Включите Cargo feature `typed` и используйте `client.requisites()` с адресом REST v1 и скоупом `crm`. Типы находятся в `bitrix24::typed::requisites`. Справочник Битрикс24 помечает все шесть методов как `DEPRECATED`. Для клиента REST v3 SDK возвращает `Error::V3Unsupported` с именем метода до проверки параметров и отправки запроса.

| Вызов SDK | Метод и параметры | Результат |
| --- | --- | --- |
| `fields()` | [crm.requisite.fields](https://apidocs.bitrix24.ru/api-reference/crm/requisites/universal/crm-requisite-fields.html) без параметров | `Fields` из `result`, словарь описаний по коду поля |
| `get(id)` | [crm.requisite.get](https://apidocs.bitrix24.ru/api-reference/crm/requisites/universal/crm-requisite-get.html) принимает `id` | Объект `Requisite` из `result` с запрошенным ID |
| `list(&params)` | [crm.requisite.list](https://apidocs.bitrix24.ru/api-reference/crm/requisites/universal/crm-requisite-list.html) принимает необязательные `select`, `filter`, `order` и `start` | `ListResult` с массивом `requisites` прямо из `result` и внешними `next`, `total` |
| `add(&fields)` | [crm.requisite.add](https://apidocs.bitrix24.ru/api-reference/crm/requisites/universal/crm-requisite-add.html) принимает объект `fields` | Положительный `Id` созданного реквизита |
| `update(id, &fields)` | [crm.requisite.update](https://apidocs.bitrix24.ru/api-reference/crm/requisites/universal/crm-requisite-update.html) принимает `id` и объект `fields` | `bool` из `result` |
| `delete(id)` | [crm.requisite.delete](https://apidocs.bitrix24.ru/api-reference/crm/requisites/universal/crm-requisite-delete.html) принимает `id` | `bool` из `result` |

## Прочитать реквизиты компании

Страница содержит до 50 записей. Для [перехода к следующей странице](https://apidocs.bitrix24.ru/settings/how-to-call-rest-api/list-methods-pecularities.html) передайте `next` в `start`. Отсутствие `next` завершает обход. Поле `total` показывает общее число совпадений, если сервер его вернул. Пропущенный счётчик даёт `None`, нулевой — `Some(0)`.

```no_run
use bitrix24::{Client, Error, Id, Result};
use bitrix24::typed::requisites::{EntityTypeId, ListParams, Order, Requisite, Sort};
use serde_json::json;

async fn company(client: &Client, id: Id) -> Result<Vec<Requisite>> {
    let mut params = ListParams {
        select: Some(vec!["ID".into(), "NAME".into(), "RQ_COMPANY_NAME".into()]),
        filter: Some([
            ("ENTITY_TYPE_ID".into(), json!(EntityTypeId::COMPANY)),
            ("ENTITY_ID".into(), json!(id)),
        ].into_iter().collect()),
        order: Order(vec![Sort::asc("SORT"), Sort::asc("ID")]),
        ..Default::default()
    };
    let mut rows = Vec::new();
    loop {
        let page = client.requisites().list(&params).await?;
        rows.extend(page.requisites);
        let Some(next) = page.next else { return Ok(rows) };
        if next <= params.start.unwrap_or(0) {
            return Err(Error::Protocol("non-advancing requisite offset"));
        }
        params.start = Some(next);
    }
}
```

Пустой или пропущенный `select` запрашивает все доступные поля. При таком запросе и при явном выборе `ID` SDK проверяет наличие положительного ID. Если выбрать только `UF_CRM_*`, строка может содержать одно пользовательское поле. Неизвестные поля сохраняются в `raw`. У описаний полей в `raw` доступны также `statusType` и `settings`. Не записывайте эти данные в журнал.

Числовой ID и его десятичная запись в строке дают один и тот же `Id`. Пропущенные поля и JSON `null` дают `None`. ИНН и другие строковые коды сохраняют ведущие нули.

```rust
use bitrix24::Id;
use bitrix24::typed::requisites::{Requisite, SortIndex, YesNo};

let row: Requisite = serde_json::from_str(
    r#"{"ID":"7","ENTITY_ID":21,"SORT":"0","RQ_INN":"00123","CODE":null,"ACTIVE":"Y"}"#,
)?;
assert_eq!((row.id, row.entity_id), (Some(Id(7)), Some(Id(21))));
assert_eq!(row.sort, Some(SortIndex(0)));
assert_eq!(row.rq_inn.as_deref(), Some("00123"));
assert_eq!(row.active, Some(YesNo::Yes));
assert!(row.code.is_none() && row.name.is_none());
# Ok::<(), serde_json::Error>(())
```

## Создать и изменить реквизит

Для создания обязательны тип владельца (`3` — контакт, `4` — компания), положительные `ENTITY_ID` и `PRESET_ID`, непустое `NAME`. Используйте поля `RQ_*` из выбранного шаблона, чтобы пользователь видел значения в карточке. Имена полей и их свойства можно получить через `fields()`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::requisites::{EntityTypeId, RequisiteFields};
use serde_json::json;

async fn create(client: &Client, owner: Id, preset: Id) -> Result<Id> {
    let mut fields = RequisiteFields::new(EntityTypeId::COMPANY, owner, preset, "Филиал");
    fields.rq_company_name = Some("Пример".into());
    client.requisites().add(&fields).await
}

async fn rename(client: &Client, id: Id) -> Result<bool> {
    let mut changes = RequisiteFields::default();
    changes.name = Some("Главный офис".into());
    changes.extra.insert("UF_CRM_101".into(), json!(null));
    client.requisites().update(id, &changes).await
}
```

Используйте код пользовательского поля своей установки вместо `UF_CRM_101`. В `extra` можно передать дополнительные значения и явный `null`. При совпадении ключей значение из типизированного поля имеет приоритет. Для стандартных полей в `extra` SDK проверяет регистр кода и тип значения. Для обновления укажите хотя бы одно изменение. Владелец и шаблон неизменяемы. Поля `ID`, дат и авторов создания и изменения доступны только для чтения.

Для `get`, `update` и `delete` нужен положительный ID реквизита. **Удаление затрагивает также связи, адреса и банковские реквизиты.** `update` и `delete` возвращают ответ сервера, в том числе `false`. Неверная форма `result`, пропущенный результат или конфликт `result` с `error` приводят к `Error::Protocol`.

Если `list` вернул HTTP 400 с кодом отказа в доступе `0` или `"0"`, в `ApiError.code` будет строка `"0"`, а в `description` сохранится пояснение сервера.

## Повторы

`fields`, `get` и `list` используют `CallOptions::idempotent()`. При обрыве связи или HTTP 502 без кода API клиент может повторить чтение. После такого сбоя записи проверьте состояние через `get` или `list` перед ручным повтором. Автоматически клиент повторяет запись при явном отказе вроде `QUERY_LIMIT_EXCEEDED`, если остались попытки.

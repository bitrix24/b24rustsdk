# Лиды CRM в REST 3.0

Включите Cargo feature `typed` и используйте `client.crm()` с адресом вида `/rest/api/…/` и скоупом `crm`. На адресе REST v1 все пять методов возвращают `Error::V1Unsupported` до HTTP. Методы отправляют JSON через POST без суффикса `.json`.

| Метод SDK | Метод REST и параметры | Результат в `bitrix24::Result` |
| --- | --- | --- |
| `lead_get(&params)` | [crm.lead.get](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-get-rest-v3.html) принимает `id` и необязательный `select` | `Lead` из `result.item` |
| `lead_list(&params)` | [crm.lead.list](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-list-rest-v3.html) принимает необязательные `select`, `filter`, `order`, `pagination` | `Vec<Lead>` из `result.items` |
| `lead_add(&fields)` | [crm.lead.add](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-add-rest-v3.html) принимает объект `fields` с обязательным `title` | Положительный `Id` из `result.id` |
| `lead_update(id, &fields)` | [crm.lead.update](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-update-rest-v3.html) принимает `id` и `fields` с изменениями | `bool` из `result.result`, включая `false` |
| `lead_delete(id)` | [crm.lead.delete](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-delete-rest-v3.html) принимает `id` | `bool` из `result.result`, включая `false` |

## Прочитать лид и первую страницу

Без `select` сервер возвращает только `id`. Если задаёте список полей, включите в него `id`, когда он нужен. При чтении SDK проверяет наличие запрошенного идентификатора и совпадение с `id` в `lead_get`. Числовой идентификатор и его десятичная запись в строке читаются как `bitrix24::Id`. В запросе укажите положительный ID.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::leads::Lead;
use bitrix24::typed::restv3::{GetParams, ListParams, Order, Pagination, Sort};
use serde_json::json;

async fn details(client: &Client, id: Id) -> Result<Lead> {
    client.crm().lead_get(&GetParams {
        select: Some(vec!["id".into(), "title".into(), "assignedBy.firstName".into()]),
        ..GetParams::new(id)
    }).await
}

async fn first_page(client: &Client) -> Result<Vec<Lead>> {
    client.crm().lead_list(&ListParams {
        select: Some(vec!["id".into(), "title".into(), "stageId".into()]),
        filter: Some(vec![json!(["stageId", "=", "NEW"])]),
        order: Order(vec![Sort::desc("createdTime"), Sort::asc("id")]),
        pagination: Some(Pagination { page: Some(1), limit: Some(50), ..Default::default() }),
    }).await
}
```

Один вызов возвращает одну страницу без общего счётчика. Используйте `page` с единицы или `offset` с нуля. Если переданы оба, сервер использует `page`. По умолчанию `limit` равен 50, максимум — 1000. Страница короче действующего лимита завершает обход.

У `Lead` пропущенные поля и JSON `null` дают `None`. Значения `false`, ноль и пустые списки сохраняются. При `select: Some(vec![])` строка может прийти как `[]`. Полный JSON записи, включая связанные объекты и пользовательские поля, остаётся в `raw`. Он может содержать персональные данные. Не выводите его в журнал.

## Найти лиды по части адреса

Поиск по маске доступен с версии 0.1.0. Передайте в `filter` условие с оператором `like` и полем адреса лида, например `address.city`. Регистр букв не учитывается.

| Маска | Что найдёт |
| --- | --- |
| `Бор%` | «Бор» и «Борисоглебск», но не «Сосновый Бор» |
| `%бор` | «Бор» и «Сосновый Бор» |
| `Тест_1` | «ТестА1» и «Тест_1»: `_` заменяет ровно один символ |
| `Тест\_1` | Только «Тест_1»: `\` отменяет особое значение `%`, `_` и `\` |
| `%` | Все лиды, в том числе без адреса |

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::restv3::{ListParams, Pagination};
use serde_json::json;

async fn find_by_city(client: &Client, mask: &str, ids: &[u64]) -> Result<Vec<Id>> {
    let leads = client.crm().lead_list(&ListParams {
        select: Some(vec!["id".into()]),
        filter: Some(vec![json!(["id", "in", ids]), json!(["address.city", "like", mask])]),
        pagination: Some(Pagination { limit: Some(1000), ..Default::default() }),
        ..Default::default()
    }).await?;
    Ok(leads.into_iter().filter_map(|lead| lead.id).collect())
}
```

- Без `pagination` портал вернёт не больше 50 лидов, даже если подходит больше. С `limit: Some(1000)` одной страницы хватает, потому что во всех списках `in` одного фильтра допустимо до 1000 значений. Более длинный список ID разделите на несколько запросов.
- Какие поля поддерживают `like`, определяет портал. Этот список может измениться независимо от версии SDK. Проверяйте его в [справочнике фильтра](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-list-rest-v3.html) и среди [полей лида](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/fields-lead.html).
- SDK передаёт маску без изменений. Если портал отклонил запрос, SDK возвращает `Error::Api` с исходным кодом и не повторяет запрос без фильтра. При проверке 23 декабря 2026 года портал ответил HTTP 400 на `like` по `title` с кодом `BITRIX_REST_V3_EXCEPTION_UNKNOWNFILTEROPERATOREXCEPTION`, а на пустую маску — с кодом `BITRIX_REST_V3_EXCEPTION_INVALIDFILTEREXCEPTION`.
- Если текст для маски вводит пользователь, поставьте `\` перед каждым `\`, `%` и `_`, иначе они сработают как часть маски.
- Вебхуку или приложению нужен скоуп `crm`. В ответ попадают только лиды, которые может читать пользователь, от чьего имени идёт запрос.
- Если в CRM [выключены лиды](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/lead-mode/index.html), любой метод `crm.lead.*` из этого раздела возвращает HTTP 403 с кодом `BITRIX_REST_V3_EXCEPTION_ACCESSDENIEDEXCEPTION`, даже для администратора.

Готовый проект с зависимостью из crates.io лежит в [examples/lead-address-search](https://github.com/bitrix24/b24rustsdk/tree/main/examples/lead-address-search).

## Создать и изменить лид

В [справочнике полей лида](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/fields-lead.html) перечислены доступные для записи поля. Для стадии используйте `stageId`, для группы стадии при чтении — `stageSemanticId`. Поля `closed` и `taxValue` недоступны в `get` и `list`. Поле `companyTitle` задаёт текст в карточке, а `companyId` связывает лид с компанией CRM.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::FieldValueInput;
use bitrix24::typed::crm::leads::{LeadFields, UtmInput};

async fn create(client: &Client) -> Result<Id> {
    let fields = LeadFields {
        opened: Some(false),
        email: Some(vec![FieldValueInput {
            value_type_id: Some("WORK".into()),
            value: "example@example.invalid".into(),
        }]),
        utm: Some(UtmInput { source: Some("example".into()), ..Default::default() }),
        ..LeadFields::new("Заявка с сайта")
    };
    client.crm().lead_add(&fields).await
}

async fn clear_email(client: &Client, id: Id) -> Result<bool> {
    let fields = LeadFields {
        email: Some(vec![]),
        ..Default::default()
    };
    client.crm().lead_update(id, &fields).await
}
```

- Для создания SDK требует непустое название до 255 символов. При обновлении пустой `title` может вернуть `true` без изменения названия. Сумма `opportunity` должна быть конечной и неотрицательной. Для ручного ввода суммы задайте `is_manual_opportunity: Some(true)`.
- `None` пропускает поле. Переданный список `contactsId`, `phone`, `email`, `web` или `im` заменяет текущие значения. Пустой список очищает их. Для пользовательских полей и явного JSON `null` у полей, допускающих его, используйте `LeadFields::extra`. При совпадении ключа приоритет имеет типизированное значение.
- Чтения используют `CallOptions::idempotent()`. Запись не повторяется при обрыве соединения, тайм-ауте или HTTP 5xx без кода REST. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах лимита попыток. При неоднозначном результате проверьте состояние лида перед ручным повтором.

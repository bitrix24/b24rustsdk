# Поиск и регистрация компании по ИНН в REST 3.0

Включите Cargo feature `typed` и используйте `client.crm().registration()`. Нужен скоуп `crm`. Клиент v1 вернёт `Error::V1Unsupported` до отправки запроса.

| Метод и официальный контракт | Когда вызывать | Права на компании |
| --- | --- | --- |
| [`lookup(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-requisite-lookup-rest-v3.html) | Посмотреть данные справочника и доступные совпадения без записи | Просмотр |
| [`company_add_by_inn(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-company-add-by-inn-rest-v3.html) | Найти компанию или создать её вместе с реквизитом и, если возможно, юридическим адресом | Просмотр, добавление и изменение |
| [`requisite_add_by_inn(company_id, &params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-company-requisite-add-by-inn-rest-v3.html) | Заполнить реквизит выбранной компании. Для контактов метод недоступен | Изменение этой компании |

## Проверить данные до записи

Поиск работает только для России. Передайте ИНН строкой, чтобы сохранить ведущие нули. SDK убирает внешние пробелы и проверяет формат — 10 цифр ASCII для организации или 12 для ИП. Контрольную сумму SDK не проверяет. В примере ИНН вымышлен.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::registration::{InnParams, LookupItem};

async fn preview(client: &Client, params: &InnParams) -> Result<LookupItem> {
    client.crm().registration().lookup(params).await
}

let mut params = InnParams::new("0000000001");
assert_eq!(params.preset_id, None);
params.preset_id = Some(Id(4));
assert_eq!(params.inn, "0000000001");
```

Все параметры передаются в корне JSON. Обязателен `inn`, а для добавления реквизита также нужен положительный `companyId`. Необязательный `presetId` должен быть положительным. В `extra` можно передать дополнительные параметры, включая `null`. Ключи `inn`, `presetId`, `companyId`, `fields` и `auth` зарезервированы. Нарушение этих условий даст `Error::Params` до HTTP.

Если пропустить `preset_id`, портал использует шаблон компании по умолчанию. Для обращения к справочнику шаблон должен быть включён и относиться к РФ. Страну, доступность шаблона и тариф проверяет портал. Для другой страны возможна ошибка `DIRECTORY_COUNTRY_NOT_SUPPORTED`. Справочник может подобрать другой шаблон по типу организации. Смотрите фактический `LookupItem.preset_id`.

В `result.item` обязательны название `title`, `presetId`, объект `requisite`, поле `address` и массив `existingCompaniesId`. Внутри `requisite` справочник возвращает только заполненные поля выбранного шаблона. Если ключ пропущен, соответствующее поле получает `None`. Явный `null` у известного поля, например `inn`, `presetId` или `directorName`, даёт `Error::Protocol`. Дополнительные поля сохраняются в `requisite.raw`, включая `null`.

Юридический адрес имеет `typeId = 6`, незаполненные строки приходят пустыми. При отсутствии адреса портал возвращает `address: null`. Отсутствие самого ключа даст `Error::Protocol`.

`existing_companies_id` содержит только видимые компании в порядке возрастания ID. Пустой список не исключает скрытого совпадения. В таком случае попытка создать компанию может вернуть `COMPANY_EXISTS_NOT_ACCESSIBLE`.

## Выбрать одну операцию записи

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::registration::{InnParams, RegistrationResult};

async fn register(client: &Client, params: &InnParams, company: Option<Id>)
    -> Result<RegistrationResult>
{
    let api = client.crm().registration();
    match company {
        Some(id) => api.requisite_add_by_inn(id, params).await,
        None => api.company_add_by_inn(params).await,
    }
}
```

Оба метода читают `result` напрямую. Поля `id`, `requisiteId`, `created` и `addressCreated` обязательны.

- При регистрации компании `id` относится к компании, `requisite_id` содержит ID реквизита. Если совпадений несколько, портал вернёт доступную компанию с наименьшим ID. При этом он пропустит проверку шаблона и обращение к справочнику, оба флага будут `false`.
- При добавлении реквизита `id` относится к реквизиту, а `requisiteId` всегда равен `null` (`None`). Портал проверяет совпадения только в указанной компании. Он может добавить адрес к прежнему реквизиту, тогда `created == false` и `address_created == true`.

После HTTP 502 без кода REST клиент может повторить поиск по своей политике повторов. Обе записи в этом случае требуют проверки сохранённых данных перед ручным повтором.

При `PARTIALLY_APPLIED` часть изменений уже сохранена. Функция `bitrix24::typed::crm::registration::partial_company_id(&error)` читает ID компании из `error.details.companyId`. Если ID отсутствует или некорректен, функция вернёт `None`. Проверьте компанию и реквизит. При необходимости вызовите `requisite_add_by_inn` с этим ID и прежним ИНН. SDK не выполняет автоматически команду из `completeWith`.

Исходный JSON доступен в `raw` у результата, реквизита и адреса. В ошибке портал может вернуть персональные данные. Не пишите в журнал ИНН, содержимое `raw` и `ApiError.raw_body`.

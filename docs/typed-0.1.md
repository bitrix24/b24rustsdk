# Типизированные методы Bitrix24 Rust SDK 0.1

Включите Cargo feature `typed` у зависимости `bitrix24`. В локальной рабочей копии SDK запустить проверки можно командой `cargo test --locked --features typed`.

С `typed` доступно 203 метода, из них 115 для REST v1 и 88 для REST v3. Добавьте `oauth` или `app`, чтобы открыть ещё 13 методов приложения в REST v1: подписки на события, настройки и встройки. Для проверки всех групп выполните `cargo test --locked --features typed,oauth`.

Все 216 методов REST используют существующий `bitrix24::Client`, его авторизацию, транспорт и лимит попыток. Все типы параметров и ответов находятся в `bitrix24::typed`. Версию REST определяет базовый URL. Если она не подходит, вызов завершается до HTTP с `Error::V3Unsupported` для групп v1 на v3 или `Error::V1Unsupported` для групп v3 на v1.

## Пример

Функция принимает два уже настроенных клиента. Она читает текущего пользователя через v1 и запрашивает первую страницу его сделок через v3. Оба клиента должны обращаться к одному порталу. Для приложения создайте их из [одной сессии OAuth](oauth-v3.md).

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::crm::Deal;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};

async fn my_deals(v1: &Client, v3: &Client) -> Result<Vec<Deal>> {
    let user = v1.user().current().await?;
    let id = user.id.ok_or(bitrix24::Error::Protocol("missing user ID"))?;
    v3.crm().deal_list(&ListParams {
        select: Some(vec!["id".into(), "title".into()]),
        filter: Some(vec![serde_json::json!(["assignedById", "=", id])]),
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        pagination: Some(Pagination {
            page: Some(1),
            limit: Some(20),
            ..Default::default()
        }),
    }).await
}
```

В примере для фильтра используется `serde_json`. ID типа `bitrix24::Id` принимают в ответах число и числовую строку. При отправке SDK кодирует ID числом.

## Методы и результаты

Все вызовы асинхронные. В таблицах указан тип успешного значения внутри `bitrix24::Result`.

### Пользователи, REST v1

Используйте `client.user()` и типы из `bitrix24::typed::user` с URL вида `/rest/…/`.

| Метод | REST | Результат |
| --- | --- | --- |
| `profile()` | `profile` | `Option<BasicProfile>`, пустой массив для неактивного пользователя даёт `None` |
| `current()` | `user.current` | `User` |
| `get(&GetParams)` | `user.get` | `GetResult` с `users: Vec<User>`, `next` и `total` |
| `search(&SearchParams)` | `user.search` | `GetResult` |
| `fields()` | `user.fields` | `BTreeMap<String, String>` |
| `admin()` | `user.admin` | `bool` |

В `user::GetParams` доступны `filter`, `select`, `sort`, `order`, `admin_mode`, `image_resize` и `start`. Направление задаётся через `restv3::Direction`, размер фото через `user::ImageResize`. Для следующей страницы используйте смещение из `next`. Значение `start: Some(-1)` запрашивает страницу без подсчёта общего количества.

### Подразделения, CRM и события приложения, REST v1

| Группа | REST | Примеры, типы параметров и ответов |
| --- | --- | --- |
| `client.department()` | `department.get`, `fields`, `add`, `update`, `delete` | [Подразделения и поиск пользователей](typed-directory.md) |
| `client.items()` | `crm.item.get`, `list`, `fields`, `add`, `update`, `delete` | [Элементы CRM и смарт-процессов](typed-items.md) |
| `client.currencies()` | `crm.currency.fields`, `list`, `get`, `add`, `update`, `delete`, `base.get`, `base.set` | [Валюты CRM](typed-currencies.md) |
| `client.currency_localizations()` | `crm.currency.localizations.fields`, `get`, `set`, `delete` | [Локализации валют](typed-currency-localizations.md) |
| `client.product_rows()` | `crm.item.productrow.fields`, `get`, `list`, `getAvailableForPayment`, `add`, `update`, `delete`, `set` | [Товарные позиции CRM](typed-product-rows.md) |
| `client.crm_types()` | `crm.type.list`, `get`, `getByEntityTypeId`, `fields`, `add`, `update`, `delete` | [Настройки смарт-процессов](typed-crm-types.md) |
| `client.categories()` | `crm.category.list`, `get`, `fields`, `add`, `update`, `delete` | [Воронки CRM](typed-categories.md) |
| `client.templates()` | `crm.documentgenerator.template.get`, `list`, `getfields`, `add`, `update`, `delete` | [Шаблоны документов](typed-templates.md). Вызов `fields` соответствует `getfields` |
| `client.numerators()` | `crm.documentgenerator.numerator.get`, `list`, `add`, `update`, `delete` | [Нумераторы документов](typed-numerators.md) |
| `client.statuses()` | `crm.status.get`, `list`, `fields`, `entity.types`, `entity.items`, `add`, `update`, `delete` | [Справочники и стадии](typed-statuses.md) |
| `client.bank_details()` | `crm.requisite.bankdetail.fields`, `get`, `list`, `add`, `update`, `delete` | [Банковские реквизиты](typed-bank-details.md). У счёта свой ID |
| `client.addresses()` | `crm.address.fields`, `list`, `add`, `update`, `delete`, `crm.enum.addresstype` | [Адреса](typed-addresses.md). Ключ состоит из типа адреса, типа и ID владельца |
| `client.requisites()` | `crm.requisite.fields`, `get`, `list`, `add`, `update`, `delete` | [Реквизиты CRM](typed-requisites.md) для совместимости с v1 |
| `client.requisite_links()` | `crm.requisite.link.fields`, `get`, `list`, `register`, `unregister` | [Связи с объектами CRM](typed-requisite-links.md). Ключ включает тип и ID объекта |
| `client.requisite_presets()` | `crm.requisite.preset.fields`, `get`, `list`, `countries`, `add`, `update`, `delete` | [Шаблоны реквизитов](typed-requisite-presets-v1.md) и справочник стран |
| `client.preset_fields()` | `crm.requisite.preset.field.fields`, `availabletoadd`, `get`, `list`, `add`, `update`, `delete` | [Поля шаблона](typed-preset-fields.md). В Rust список доступных кодов возвращает `available_to_add` |
| `client.requisite_userfields()` | `crm.requisite.userfield.get`, `list`, `add`, `update`, `delete` | [Пользовательские поля реквизитов](typed-requisite-userfields.md). Изменение определения поля влияет на схему CRM |
| `client.application()` | `app.info`, `scope`, `method.get`, `feature.get` | [Сведения о приложении и портале](typed-app.md), вебхук или OAuth |
| `client.events()` | `events`, `event.get`, `event.bind`, `event.unbind`, `event.test` | [Подписки приложения](typed-events.md), только OAuth |
| `client.options()` | `app.option.get`, `app.option.set`, `user.option.get`, `user.option.set` | [Настройки приложения и пользователя](typed-app.md#настройки-приложения-и-пользователя), только OAuth |
| `client.placements()` | `placement.list`, `get`, `bind`, `unbind` | [Встройки](typed-app.md#встройки), только OAuth |

Для `crm.item.*` укажите `EntityTypeId`. Методы добавления и изменения возвращают сохранённый `Item`. Для подразделений метод добавления возвращает положительный `Id`, изменение и удаление возвращают `bool`.

С дополнительной функцией `multipart` шаблоны можно добавлять и обновлять через `add_multipart` и `update_multipart`. Оба варианта вызывают те же REST-методы, что и JSON, и учитываются в каталоге один раз. При чтении нумераторов используйте `next_start` из результата `list`, поскольку сервер не выдаёт обычный курсор `next`.

### CRM и задачи, REST v3

Используйте URL вида `/rest/api/…/`. Параметры чтения общие для сделок, контактов, компаний, лидов и задач и находятся в `bitrix24::typed::restv3`. Методы CRM доступны через `client.crm()`, методы задач через `client.tasks()`. Типы лида находятся в `crm::leads`, остальных записей CRM в `crm`, задач и результатов в `tasks`. См. [операции записи CRM](typed-crm-writes.md), [лиды](typed-leads.md), [результаты задач](typed-task-actions.md) и [сравнение с Go SDK](go-parity.md).

| Метод | REST | Результат |
| --- | --- | --- |
| `deal_get(&GetParams)` | `crm.deal.get` | `Deal` |
| `deal_list(&ListParams)` | `crm.deal.list` | `Vec<Deal>` |
| `deal_add(&DealFields)` | `crm.deal.add` | `Id` |
| `deal_update(id, &DealFields)` | `crm.deal.update` | `bool` |
| `deal_delete(id)` | `crm.deal.delete` | `bool` |
| `contact_get(&GetParams)` | `crm.contact.get` | `Contact` |
| `contact_list(&ListParams)` | `crm.contact.list` | `Vec<Contact>` |
| `contact_add(&ContactFields)` | `crm.contact.add` | `Id` |
| `contact_update(id, &ContactFields)` | `crm.contact.update` | `bool` |
| `contact_delete(id)` | `crm.contact.delete` | `bool` |
| `company_get(&GetParams)` | `crm.company.get` | `Company` |
| `company_list(&ListParams)` | `crm.company.list` | `Vec<Company>` |
| `company_add(&CompanyFields)` | `crm.company.add` | `Id` |
| `company_update(id, &CompanyFields)` | `crm.company.update` | `bool` |
| `company_delete(id)` | `crm.company.delete` | `bool` |
| `lead_get(&GetParams)` | `crm.lead.get` | `Lead` |
| `lead_list(&ListParams)` | `crm.lead.list` | `Vec<Lead>` |
| `lead_add(&LeadFields)` | `crm.lead.add` | `Id` |
| `lead_update(id, &LeadFields)` | `crm.lead.update` | `bool` |
| `lead_delete(id)` | `crm.lead.delete` | `bool` |
| `get(&GetParams)` | `tasks.task.get` | `Task` |
| `list(&ListParams)` | `tasks.task.list` | `Vec<Task>` |
| `add(&tasks::AddParams)` | `tasks.task.add` | `Task` |
| `update(id, &tasks::UpdateParams)` | `tasks.task.update` | `bool` |
| `delete(id)` | `tasks.task.delete` | `bool` |
| `result_list(task_id, &ListParams)` | `tasks.task.result.list` | `Vec<TaskResult>` |
| `result_add(task_id, text)` | `tasks.task.result.add` | `TaskResult` |
| `result_add_from_chat_message(message_id)` | `tasks.task.result.addfromchatmessage` | `TaskResult` |
| `result_update(id, text)` | `tasks.task.result.update` | `TaskResult` |
| `result_delete(id)` | `tasks.task.result.delete` | `bool` |

- `GetParams::new(id)` оставляет выбор полей порталу. Для сделки, компании, контакта и задачи при таком чтении обязателен ID в ответе. Вернувшийся ID должен совпасть с запрошенным даже при узкой проекции, иначе клиент возвращает `Error::Protocol`. Для явного `select` укажите в том числе `"id"`, если он нужен. `Some(vec![])` передаёт пустой список полей. В этом случае CRM может вернуть пустой массив вместо объекта строки.
- `ListParams` задаёт `select`, массив условий `Filter`, порядок `Order` и `Pagination`. Один вызов возвращает одну страницу из `result.items`. Используйте номер `page` от 1 или смещение `offset` вместе с `limit`.
- `Order` сериализует ключи в порядке приоритета. Повтор имени поля вызывает ошибку до отправки. Типизированные списки сериализуются напрямую. В обходе страниц и batch v1 SDK сохраняет порядок ключей, переданный сериализатором.
- Поля записей имеют тип `Option<T>`. И пропущенное поле, и JSON `null` дают `None`. Полный исходный JSON доступен в `raw` типа `Box<RawValue>`, включая пользовательские поля и связанные объекты. Для чтения отдельного поля можно вызвать `bitrix24::unwrap_key(&deal.raw, "UF_CRM_123")`. Данные из `raw` могут содержать персональные сведения.

### Адреса объектов CRM, REST v3

| Сервис | Методы | Выбор записи |
| --- | --- | --- |
| [`client.crm().addresses(owner)`](typed-owner-addresses.md) | `get`, `list`, `add`, `update`, `delete` | Отдельные маршруты для компании и контакта. Для работы через ID реквизита см. [адреса реквизитов](typed-requisite-addresses.md) |
| [`client.crm().lead_addresses()`](typed-lead-addresses.md) | `get`, `set`, `delete` | У лида один адрес. Ключом служит ID лида |
| [`client.crm().address_list(…)`](typed-lead-addresses.md) | `crm.address.list` | Общий список адресов в v3. У одноимённого [метода v1](typed-addresses.md) другой контракт |

### Реквизиты компании и контакта, REST v3

Выберите `Owner::Company` или `Owner::Contact` из `bitrix24::typed::crm::requisites` и вызовите `client.crm().requisites(owner)`. Тип владельца выбирает сегмент `company` или `contact` в имени метода. Каждая из 17 функций покрывает два разных REST-метода. Для новых интеграций ориентируйтесь на [справочник REST 3.0](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/index.html).

| Данные | Функции | Какие ID использовать |
| --- | --- | --- |
| [Реквизиты](typed-owner-requisites.md) | `get`, `list`, `add`, `update`, `delete` | Для списка и создания нужен ID владельца. Остальные операции принимают ID реквизита |
| [Банковские реквизиты](typed-bank-requisites.md) | `bank_get`, `bank_list`, `bank_add`, `bank_update`, `bank_delete` | Для списка и создания нужен ID реквизита. Остальные операции принимают ID банковского реквизита |
| [Адреса](typed-requisite-addresses.md) | `address_get`, `address_list`, `address_add`, `address_update`, `address_delete` | Список запрашивается по ID реквизита. Ключ отдельного адреса состоит из `requisiteId` и `typeId` |
| [Шаблоны](typed-requisite-presets.md) | `preset_get`, `preset_list` | Получение по ID шаблона или список активных шаблонов без пагинации |

У списков первых трёх групп есть `limit` и `offset`. Оставляйте `page` пустым. Все операции проверены на локальных ответах. [Живая проверка в RU](acceptance.md#crm-ru-wave7) охватила запись реквизитов компании и контакта, сопоставление банковских данных и адресов компании между версиями REST и выбор реквизитов в сделке.

### Поиск и выбор реквизитов, REST v3

| Сервис | Функции | Назначение |
| --- | --- | --- |
| [`client.crm().registration()`](typed-registration.md) | `lookup`, `company_add_by_inn`, `requisite_add_by_inn` | Поиск по российскому ИНН, регистрация компании или добавление реквизита. При частичном создании компании проверьте `partial_company_id` |
| [`client.crm().requisite_directory()`](typed-requisite-directory.md) | `list`, `company_banks`, `contact_banks` | Общий список реквизитов и банковские счета по ID владельца. Вызов `crm.requisite.list` также доступен в REST v1 через `client.requisites()`, форматы запросов различаются |
| [`client.crm().selection()`](typed-requisite-selection.md) | `deal_client_get`, `deal_client_set`, `deal_company_get`, `deal_company_set` | Прочитать, заменить или сбросить реквизиты клиента и продавца в сделке |

## Запись и повторы

В `DealFields`, `ContactFields`, `CompanyFields`, `LeadFields` и `TaskFields` значение `None` пропускает поле. Явные `false`, ноль, пустая строка и пустой вектор передаются. У контактов и компаний заданные списки заменяют прежние значения, пустой список их очищает. Для телефонов, почты, сайтов и мессенджеров используйте `FieldValueInput` при записи и `FieldValue` при чтении. Дополнительные поля и явный JSON `null` передайте в `extra`. Типизированное значение имеет приоритет при совпадении имён.

Для создания задачи задайте `title`, `creator_id`, `responsible_id` и `fields: TaskFields`. Обновление принимает ID задачи отдельно и `UpdateParams` с необязательными `title`, `responsible_id` и набором `fields`. При создании SDK проверяет положительный ID в `result.item.id` у задачи и в `result.id` у CRM. Обновление записи CRM или самой задачи и все шесть методов удаления читают строго логический `result.result`, включая `false`. При добавлении и обновлении результата задачи возвращается `TaskResult` из `result.item`.

Чтения используют `CallOptions::idempotent()`. Записи используют `CallOptions::default()`. Клиент может повторить их при верхнеуровневом `QUERY_LIMIT_EXCEEDED`. После потери соединения или ответа 5xx без кода SDK автоматически не повторяет запись. Перед ручным повтором проверьте, успел ли портал применить изменения.

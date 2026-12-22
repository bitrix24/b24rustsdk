# Пользователи и подразделения в REST v1

Включите Cargo feature `typed` и передайте в примеры настроенный `bitrix24::Client` для REST v1. Если URL задаёт REST v3, все восемь вызовов возвращают `Error::V3Unsupported` с именем метода до отправки HTTP-запроса.

## Пользователи

Методы доступны через `client.user()`. Для поиска и чтения полей нужен один из скоупов `user`, `user_brief`, `user_basic`. От скоупа зависит, какие поля доступны. Для проверки прав администратора нужен `basic`.

| Метод SDK | Метод REST и параметры | Значение в `bitrix24::Result` |
| --- | --- | --- |
| `search(&user::SearchParams)` | [user.search](https://apidocs.bitrix24.ru/api-reference/user/user-search.html) принимает `FILTER`, `sort`, `order`, `select`, `ADMIN_MODE`, `IMAGE_RESIZE`, `start` | `user::GetResult` с `users: Vec<User>`, `next`, `total` |
| `fields()` | [user.fields](https://apidocs.bitrix24.ru/api-reference/user/user-fields.html) без параметров | `BTreeMap<String, String>` с кодами и названиями полей, включая доступные `UF_USR_*` |
| `admin()` | [user.admin](https://apidocs.bitrix24.ru/api-reference/common/users/user-admin.html) без параметров | `bool` для текущего пользователя |

Для сортировки в `user.search` и `user.get` задавайте вместе `sort` и `order`. См. [описание параметров user.get](https://apidocs.bitrix24.ru/api-reference/user/user-get.html).

`SearchParams::find` передаёт в `FILTER` только `FIND`. Поиск охватывает имя, фамилию, отчество, должность и название подразделения. Для поиска по отдельным полям используйте `SearchFilter::Fields`.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::user::{GetResult, SearchFields, SearchFilter, SearchParams, UserType};

async fn find_people(client: &Client, text: &str) -> Result<GetResult> {
    client.user().search(&SearchParams {
        select: Some(vec!["ID".into(), "NAME".into(), "UF_DEPARTMENT".into()]),
        ..SearchParams::find(text)
    }).await
}

async fn find_writers(client: &Client) -> Result<GetResult> {
    let fields = SearchFields {
        work_position: Some("Редактор".into()),
        department_name: Some("Документация".into()),
        user_type: Some(UserType::Employee),
        ..Default::default()
    };
    client.user().search(&SearchParams {
        filter: Some(SearchFilter::Fields(fields)),
        ..Default::default()
    }).await
}
```

В `SearchFields` также доступны `name`, `last_name` и `second_name`. Для `USER_TYPE` выберите `Employee`, `Extranet` или `Email`. Дополнительные условия [user.get](https://apidocs.bitrix24.ru/api-reference/user/user-get.html) передавайте через `extra`. При совпадении ключей приоритет у типизированного поля. Ключ `FIND` в `extra` вызывает `Error::Params`. Поиск наследует у `user.get` размер фотографии `image_resize` и режим `start: Some(-1)` без подсчёта общего числа записей.

## Подразделения

Методы доступны через `client.department()` со скоупом `department`. Для записи нужны права на изменение структуры компании. Параметры передаются на верхнем уровне JSON.

| Метод SDK | Метод REST и параметры | Значение в `bitrix24::Result` |
| --- | --- | --- |
| `get(&department::GetParams)` | [department.get](https://apidocs.bitrix24.ru/api-reference/departments/department-get.html) принимает `ID`, `NAME`, `PARENT`, `UF_HEAD`, `SORT`, `sort`, `order`, `start` | `department::GetResult` с `departments: Vec<Department>`, `next`, `total` |
| `fields()` | [department.fields](https://apidocs.bitrix24.ru/api-reference/departments/department-fields.html) без параметров | `BTreeMap<String, String>` с кодами и названиями полей |
| `add(&department::AddParams)` | [department.add](https://apidocs.bitrix24.ru/api-reference/departments/department-add.html) требует `NAME` и `PARENT`, дополнительно принимает `SORT` и `UF_HEAD` | Положительный `Id` созданного подразделения |
| `update(id, &department::UpdateParams)` | [department.update](https://apidocs.bitrix24.ru/api-reference/departments/department-update.html) требует `ID`, принимает изменения `NAME`, `PARENT`, `SORT`, `UF_HEAD` | `bool` |
| `delete(id)` | [department.delete](https://apidocs.bitrix24.ru/api-reference/departments/department-delete.html) требует `ID` | `bool` |

Чтобы получить корневое подразделение, передайте `parent_id: Some(Id(0))`. Для дочерних подразделений укажите ID родителя. В `GetParams` поле `sort` задаёт ключ сортировки через `SortField`. Поле `sort_filter` отправляет числовой фильтр `SORT`. По документации портал принимает этот фильтр, но не применяет его.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::department::{GetParams, GetResult, SortField};
use bitrix24::typed::restv3::Direction;

async fn children(client: &Client, parent: Id, start: Option<u64>) -> Result<GetResult> {
    client.department().get(&GetParams {
        parent_id: Some(parent),
        sort: Some(SortField::Name),
        order: Some(Direction::Asc),
        start,
        ..Default::default()
    }).await
}
```

При обновлении `None` сохраняет текущее значение. Чтобы снять руководителя, передайте `head_id: Some(Id(0))`. Примеры записи выполняют отдельные операции.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::department::{AddParams, UpdateParams};

async fn create_team(client: &Client, parent: Id, head: Id) -> Result<Id> {
    client.department().add(&AddParams {
        head_id: Some(head),
        ..AddParams::new("Документация", parent)
    }).await
}

async fn clear_head(client: &Client, team: Id) -> Result<bool> {
    client.department().update(team, &UpdateParams {
        head_id: Some(Id(0)),
        ..Default::default()
    }).await
}
```

## Страницы, поля и повторы

- `user.search` и `department.get` возвращают [одну страницу](https://apidocs.bitrix24.ru/settings/how-to-call-rest-api/list-methods-pecularities.html) до 50 записей. Пустой массив даёт пустой вектор. Для следующей страницы повторите запрос с теми же условиями и передайте `next` в `start`. У поиска пользователей смещение имеет тип `i64`, используйте `i64::try_from` для преобразования из `u64`.
- SDK читает `next` и `total` из внешнего объекта ответа. Оба поля имеют тип `Option<u64>`. Отсутствие `next` означает конец списка. Нулевое значение остаётся `Some(0)`. Для ID и метаданных допустимы числа и десятичные строки. При отправке SDK кодирует ID числом.
- В `User` и `Department` пропущенное поле или JSON `null` дают `None`. У корня обычно нет `PARENT`. При отсутствии руководителя `UF_HEAD` может отсутствовать или содержать `"0"`, тогда `head_id` равен `Some(Id(0))`. В `raw` доступен исходный JSON строки вместе с неизвестными полями. Он может содержать персональные данные.
- `user.admin`, `department.update` и `department.delete` читают логическое значение прямо из `result`, включая `false`. Строка `"true"` и числовые флаги вызывают ошибку.
- Чтения используют `CallOptions::idempotent()`. Для `add`, `update` и `delete` действует `CallOptions::default()`. Клиент может повторить запрос при верхнеуровневой ошибке `QUERY_LIMIT_EXCEEDED` в пределах лимита попыток. После обрыва соединения или HTTP 5xx без кода ошибки клиент автоматически повторяет только чтения. Перед ручным повтором записи проверьте состояние подразделения.

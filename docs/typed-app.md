# Приложение, настройки и встройки в REST v1

Серверному приложению кроме [подписок на события](typed-events.md) нужны сведения о себе и о портале, хранилище настроек и регистрация встроек. Эти методы работают только в REST v1. На клиенте REST v3 каждый вызов возвращает `Error::V3Unsupported` с именем метода до проверки параметров и до HTTP.

| Сервис | Метод SDK | Метод REST | Авторизация | Результат |
| --- | --- | --- | --- | --- |
| `client.application()` | `info()` | [app.info](https://apidocs.bitrix24.ru/api-reference/common/system/app-info.html) | вебхук или OAuth | `AppInfo` |
| | `scopes(full)` | [scope](https://apidocs.bitrix24.ru/api-reference/common/system/scope.html) | вебхук или OAuth | `Vec<String>` |
| | `method(name)` | [method.get](https://apidocs.bitrix24.ru/api-reference/common/system/method-get.html) | вебхук или OAuth | `MethodInfo` |
| | `feature(code)` | [feature.get](https://apidocs.bitrix24.ru/api-reference/common/system/feature-get.html) | вебхук или OAuth | `bool` |
| `client.options()` | `app_get(key)`, `app_set(&options)` | [app.option.get](https://apidocs.bitrix24.ru/api-reference/common/settings/app-option-get.html), [app.option.set](https://apidocs.bitrix24.ru/api-reference/common/settings/app-option-set.html) | только OAuth; запись только администратором | `Options`, `()` |
| | `user_get(key)`, `user_set(&options)` | [user.option.get](https://apidocs.bitrix24.ru/api-reference/common/settings/user-option-get.html), [user.option.set](https://apidocs.bitrix24.ru/api-reference/common/settings/user-option-set.html) | только OAuth | `Options`, `()` |
| `client.placements()` | `list(&params)`, `get()` | [placement.list](https://apidocs.bitrix24.ru/api-reference/widgets/placement-list.html), [placement.get](https://apidocs.bitrix24.ru/api-reference/widgets/placement-get.html) | только OAuth | `Vec<String>`, `Vec<Binding>` |
| | `bind(&params)`, `unbind(&params)` | [placement.bind](https://apidocs.bitrix24.ru/api-reference/widgets/placement-bind.html), [placement.unbind](https://apidocs.bitrix24.ru/api-reference/widgets/placement-unbind.html) | только OAuth | `()`, `u64` |

`client.application()` доступен с feature `typed`. Сервисы `options()` и `placements()` требуют ещё `oauth` и клиента из сессии OAuth: на вебхуке они возвращают `Error::Params` с именем метода до HTTP. Чтения повторяются после неоднозначных сбоев, как остальные чтения SDK. Записи следуют политике записей: после ответа 502 или обрыва SDK не повторяет запрос.

## Сведения о приложении и портале

```no_run
use bitrix24::{Client, Result};

async fn inspect(client: &Client) -> Result<()> {
    let app = client.application();
    let info = app.info().await?;
    println!("{:?} {:?}", info.code, info.license);
    let granted = app.scopes(false).await?;
    let crm = app.method("crm.item.list").await?;
    let connectors = app.feature("rest_auth_connector").await?;
    println!("{} {} {connectors}", granted.len(), crm.available);
    Ok(())
}
```

У приложения `AppInfo` содержит `id`, `code`, `version`, `status`, `installed`, `payment_expired`, `days`, `language_id` и поля лицензии. Вебхук получает только `scope` и `license`, остальные поля равны `None`. Флаги `installed` и `payment_expired` читаются из JSON-булева, из `"Y"`/`"N"` и из `1`/`0` числом или строкой. `days` имеет тип `Days(i64)`: после окончания подписки портал присылает отрицательное число. SDK принимает целое числом или строкой, а также дробь без дробной части вроде `12.0`. Дробное значение вроде `1.5` даёт ошибку. `id` и `version` принимают число и строку с числом. Исходный JSON хранится в `raw`.

`scopes(true)` передаёт `full: true` и возвращает все скоупы портала, `scopes(false)` — только выданные текущей авторизации. `method(name)` передаёт `name` и требует в ответе оба флага `isExisting` и `isAvailable`. Отсутствующий флаг или несуществующий метод с `isAvailable: true` дают `Error::Protocol`. `feature(code)` передаёт `CODE` и принимает только `value` со значением `Y` или `N`. Пустое имя метода или код функции дают `Error::Params` до HTTP.

## Настройки приложения и пользователя

`app.option.*` хранит значения на уровне приложения, `user.option.*` — отдельно для текущего пользователя. Тип `Options` — это `serde_json::Map<String, Value>`.

**`app.option.set` может вызвать только администратор портала.** Для остальных пользователей портал отвечает ошибкой `ACCESS_DENIED`, SDK возвращает её с кодом. Читать настройки приложения и вызывать `user.option.*` может любой пользователь приложения.

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::options::Options;
use serde_json::json;

async fn remember(client: &Client) -> Result<Options> {
    let store = client.options();
    let mut options = Options::new();
    options.insert("sync_mode".into(), json!("daily"));
    store.app_set(&options).await?;
    store.app_get(Some("sync_mode")).await
}
```

Без имени `app_get(None)` возвращает все настройки. Пустой PHP-массив `[]` означает пустую карту, другой тип ответа даёт `Error::Protocol`. С именем SDK кладёт значение в карту под этим именем, а `null` возвращает пустой картой. Значения передаются без преобразования. Запись принимает непустую карту с непустыми именами и подтверждается только результатом `true`. Любой другой результат даёт `Error::Protocol`, даже если портал мог сохранить значения.

## Встройки

```no_run
use bitrix24::{Client, Result};
use bitrix24::typed::placements::{BindParams, UnbindParams};

async fn tab(client: &Client) -> Result<u64> {
    let placements = client.placements();
    let mut params = BindParams::new("CRM_DEAL_DETAIL_TAB", "https://example.com/tab");
    params.title = Some("Расчёт".into());
    placements.bind(&params).await?;
    let bound = placements.get().await?;
    println!("{}", bound.len());
    placements
        .unbind(&UnbindParams::handler("CRM_DEAL_DETAIL_TAB", "https://example.com/tab"))
        .await
}
```

`BindParams` передаётся плоско в верхнем регистре: `PLACEMENT`, `HANDLER`, `TITLE`, `DESCRIPTION`, `GROUP_NAME`, `LANG_ALL`, `OPTIONS`, `USER_ID`. Пустые необязательные поля не отправляются. Пустой код встройки или URL дают `Error::Params` до HTTP. Повторная регистрация того же обработчика отклоняется порталом, SDK возвращает его ошибку с кодом.

**`UnbindParams` без `handler` удаляет все обработчики приложения в этой встройке.** Чтобы снять один обработчик, используйте `UnbindParams::handler`. Результат `unbind` — `result.count`, неотрицательное целое числом или строкой с числом. Массив, строка или число вместо объекта со счётчиком, а также отрицательный, дробный или нечисловой счётчик дают `Error::Protocol`.

Строка `Binding` из `placement.get` содержит `placement`, `handler`, `user_id`, `title`, `description`, `group_name`, `options` и `lang_all`. Отсутствующие поля и `null` дают `None`. `ListParams` для `placement.list` передаёт `SCOPE` и `FULL` только если они заданы.

## Что подтверждается только на портале

Контракты собраны по документации apidocs.bitrix24.ru и проверены локальными тестами на wiremock. На живом портале ещё не проверены: форма `app.info` для вебхука и приложения, ответ `app.option.get` и `user.option.get` для несуществующего имени и тип значений после записи, регистр параметров `placement.list`, состав полей `placement.get` и ответ `feature.get` на коробочной версии.

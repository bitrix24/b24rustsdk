# Подписки OAuth-приложения в REST v1

Включите возможности Cargo `typed` и `oauth` и создайте клиент через `Client::from_session` или `Client::session_builder`. Все пять методов доступны через `client.events()`. Типы находятся в `bitrix24::typed::events`.

По [правилам работы с событиями](https://apidocs.bitrix24.ru/api-reference/events/) требуется авторизация приложения. SDK до HTTP возвращает `Error::V3Unsupported` с именем метода на адресе REST v3 и `Error::Params` для вебхука v1. Если сам сервер ответил `WRONG_AUTH_TYPE` или `ACCESS_DENIED`, код остаётся в `Error::Api`.

| Метод SDK | Запрос REST v1 | Результат внутри `bitrix24::Result` |
| --- | --- | --- |
| `bind(&BindParams)` | [event.bind](https://apidocs.bitrix24.ru/api-reference/events/event-bind.html) принимает подписку и необязательный объект `options` | `bool` из `result`, включая `false` |
| `unbind(&Subscription)` | [event.unbind](https://apidocs.bitrix24.ru/api-reference/events/event-unbind.html) принимает условия удаления | `u64` из `result.count`. Ноль означает, что подходящих обработчиков нет |
| `get()` | [event.get](https://apidocs.bitrix24.ru/api-reference/events/event-get.html) без параметров | `Vec<Handler>` из `result` в порядке регистрации, без постраничного обхода |
| `available(&AvailableParams)` | [events](https://apidocs.bitrix24.ru/api-reference/events/events.html) принимает необязательные `SCOPE` и `FULL` | `Vec<String>` из `result` с кодами событий |
| `test(&TestParams)` | [event.test](https://apidocs.bitrix24.ru/api-reference/events/test-handler.html) передаёт произвольные параметры верхнего уровня в `data.QUERY` события `ONAPPTEST` | `u64`, принимается только число `1`. Оно подтверждает постановку в очередь |

## Проверить подписку

Пример только компилируется. Домен вымышленный. Для приёмки нужна завершённая установка приложения. Перед регистрацией проверьте существующие подписки через `get()`. Сохраните условия новой подписки для последующего удаления.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::events::{BindParams, Subscription, TestParams};

async fn subscribe(client: &Client, user: Id) -> Result<Option<Subscription>> {
    let events = client.events();
    let url = "https://example.invalid/notify";
    let existing = events.get().await?;
    if existing.iter().any(|row| {
        row.event.as_deref() == Some("ONAPPTEST")
            && row.handler.as_deref() == Some(url)
            && row.auth_type == Some(user)
    }) {
        return Ok(None);
    }

    let params = BindParams::new(Subscription::online_for_user("ONAPPTEST", url, user));
    let registered = events.bind(&params).await?;
    Ok(registered.then_some(params.subscription))
}

async fn enqueue(client: &Client, marker: &str) -> Result<u64> {
    client.events().test(&TestParams::marker(marker)).await
}

async fn remove(client: &Client, created: &Subscription) -> Result<u64> {
    client.events().unbind(created).await
}
```

Передайте в `subscribe` ID текущего пользователя. При `Some(created)` сохраните подписку, вызовите `enqueue` с уникальной меткой и проверьте `data.QUERY.marker` в принятом и проверенном событии. Удалите только созданную подписку через `remove`, в том числе при ошибке проверки. Сверьте результат через `get()`. Не записывайте в журнал тело события и токены. В `TestParams.data` можно добавить другие поля. Параметр `auth` устанавливает сессия.

## Типы подписки и права

- Для точного удаления используйте `Subscription::online_for_user(event, handler, user)`. Он передаёт `event_type=online`, код события, URL обработчика и числовой `auth_type`. Пользователь без прав администратора может указать собственный ID. Для администратора `Id(0)` выбирает только подписки от имени пользователя, вызвавшего событие.
- `Subscription::online(event, handler)` опускает `auth_type`. При регистрации портал сам выбирает пользователя. **При вызове [event.unbind](https://apidocs.bitrix24.ru/api-reference/events/event-unbind.html) без этого фильтра администратор удаляет онлайн-подписки приложения на это событие и URL у всех пользователей.** Обычный пользователь удаляет только свои подписки.
- `Subscription::offline(event)` передаёт `event_type=offline` и `event`, а `Subscription::offline_for_connector(event, key)` добавляет ключ источника `auth_connector`. Для удаления укажите тот же ключ источника. Офлайн-подписки требуют прав администратора. Возможность использовать ключ зависит от тарифа.
- Уведомление [ONOFFLINEEVENT](https://apidocs.bitrix24.ru/api-reference/events/on-offline-event.html) о пополнении очереди регистрируют как онлайн-подписку. Для настройки интервала задайте `BindParams.options = Some(BindOptions::new(60))`. Поле передаётся как `options.minTimeout` в секундах. Ноль сохраняется.
- Без фильтров `available` возвращает общие события и события из разрешений приложения. `full: Some(true)` расширяет список до всех событий. Переданный `scope` имеет приоритет даже при пустой строке, которая выбирает общие события. Наличие кода в расширенном списке само по себе не даёт права на подписку.

## Ответы и повторы

Оба списка принимают пустой массив. Пропуск `result`, значение `null` и неверная форма результата вызывают ошибку. В самой записи `Handler` пропущенные поля и `null` дают `None`. Код события доступен в `event`. Числовое поле `offline` читается в `event_type` как `EventType::Online` для 0 и `EventType::Offline` для 1. Другое неотрицательное целое число дает `EventType::Unknown`, само число остается в `raw`. У онлайн-записи есть `handler` и `auth_type`. Десятичная строка `"0"` сохраняется как `Some(Id(0))`. У офлайн-записи есть `connector_id`, в том числе пустая строка. В `raw` сохранён исходный JSON записи вместе с неизвестными полями.

Чтения `get` и `available` используют `CallOptions::idempotent()`. Для `bind`, `unbind` и `test` действует `CallOptions::default()`. После обрыва соединения или HTTP 502 без кода API клиент автоматически повторяет только чтения. В пределах бюджета попыток общий исполнитель может повторить вызов при верхнеуровневом `QUERY_LIMIT_EXCEEDED` или после обновления OAuth при `401 expired_token`. Перед ручным повтором записи проверьте список подписок или получение тестовой метки.

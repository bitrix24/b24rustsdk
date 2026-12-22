# OAuth для REST 3.0

Включите `oauth`. Загрузите одну `Session` на приложение, установку и пользователя. Передайте её клон второму клиенту, чтобы оба использовали одну пару токенов и вместе обновляли её.

```rust
use bitrix24::{oauth::Session, Client, Result};

fn clients(session: Session) -> Result<(Client, Client)> {
    let v1 = Client::from_session(session.clone())?;
    let v3 = Client::from_session_v3(session)?;
    Ok((v1, v3))
}
```

Для настройки транспорта и повторов используйте `Client::session_v3_builder(session)`. Он возвращает обычный `ClientBuilder`. Вызов `.build()?` проверяет адрес v1 и добавляет сегмент `api` только к пути запросов v3. Схема, хост, порт и префикс сохраняются. В `TokenStore` остаётся исходный `client_endpoint` вида `https://example.test/site/rest/`. Адрес с окончанием `/rest/api/` в ответе OAuth или хранилище отклоняется.

По [правилам REST 3.0](https://apidocs.bitrix24.ru/api-reference/rest-v3.html) клиент отправляет POST с `Content-Type: application/json` на `…/rest/api/{method}` без `.json`. Сессия сама добавляет в JSON поле `auth`. Переданный вручную `auth` вызовет `Error::Params` до отправки.

С `typed` доступны [методы CRM и задач](typed-0.1.md). [Получение сделки](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-get-rest-v3.html) читает `result.item`, [список](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/items/crm-entity-list-rest-v3.html) — одну страницу `result.items`. Задайте приоритет сортировки порядком ключей в `Order`, страницу — через `Pagination`. Клиент v3 отклоняет типизированные методы v1, `pages`, `scan`, batch v1 и multipart до HTTP. Для пакета используйте `call_batch_v3` с `BatchV3`: тело — массив команд, поэтому токен передаётся в заголовке `Authorization: Bearer`, а не в поле `auth`.

При HTTP 401 с `expired_token` и доступной попытке клиент может обновить токены один раз за вызов. Оба клиента проверяют ту же установку, пользователя и адрес v1. Если хранилище временно не смогло записать новую пару, оба клиента вернут `OAuthError::Storage`. После восстановления хранилища вызовите `session.retry_save().await?` на сохранённом клоне сессии. Он повторит запись без нового обмена токенов. Между процессами обновление координирует приложение.

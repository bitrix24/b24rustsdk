# Тестирование без доступа к Битрикс24

Добавьте `test-support` в тестовую зависимость. Для обычной сборки флаг выключен. Пример внешнего проекта находится в [CI](https://github.com/bitrix24/b24rustsdk/blob/main/.github/consumer/Cargo.toml).

```toml
[dev-dependencies]
bitrix24 = { path = "../b24rustsdk", features = ["test-support"] }
serde_json = "1"
tokio = { version = "1", features = ["macros", "rt"] }
```

```rust
use bitrix24::testing::{Portal, Reply, Version::V1};
use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<(), Box<dyn std::error::Error>> {
let portal = Portal::start().await;
portal.enqueue(V1, "user.get", Reply::json(200, json!({"result":[{"ID":"7"}],"next":50}))?)?;
portal.enqueue(V1, "user.get", Reply::ok(json!([{"ID":"9"}])))?;
let client = portal.client(V1)?;
let mut pages = client.pages("user.get", &())?;
assert_eq!(pages.take(2).await?.len(), 2);
let calls = portal.calls_to(V1, "user.get");
assert_eq!(calls.len(), 2);
assert_eq!(calls[1].params["start"], 50);
portal.verify()?;
# Ok(())
# }
```

Портал слушает только локальный интерфейс. Он принимает JSON-объекты по POST на маршрутах вебхука, а на маршруте `batch` v3 — массив команд. Используйте вымышленные данные. До `reset().await` или удаления портала память содержит параметры запросов и ответы. Снимки истории живут отдельно. Проверка OAuth, событий и файлов требует другого стенда.

- Укажите имя метода без `.json`. Для `Client::call_batch_v3` используйте маршрут `batch` версии `V3` и ответ `Reply::ok(json!([...]))` с элементом на каждую команду. В `Call::params` такого запроса лежит массив команд. Очереди для v1 и v3 раздельные. Последний ответ повторяется до добавления нового. Повторные попытки клиента также расходуют очередь.
- `calls()` возвращает историю в порядке прихода, а `calls_to()` оставляет одну пару версии и метода. Для точного числа вызовов проверяйте длину списка.
- Неожиданный запрос получает HTTP 501. После завершения запросов вызовите `verify()`, чтобы обнаружить такие обращения и неиспользованные ответы. `reset().await` очищает сценарии, историю и счётчики без остановки сервера.

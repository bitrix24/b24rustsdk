# Синхронный клиент

Feature `blocking` (по умолчанию выключена) добавляет модуль `bitrix24::blocking` для скриптов и приложений без async. Новых зависимостей она не подключает: включает в уже используемом Tokio фичи `rt`, `rt-multi-thread` и `net`. Минимальная версия Tokio в крейте — 1.39.

| Cargo feature | Доступные операции |
| --- | --- |
| `blocking` | Синхронный `bitrix24::blocking::Client`: `call`, `call_json`, `call_opts`, пакеты v1, обход страниц и `run` для любого типизированного метода. Сочетается с `typed`, `oauth`, `app` и `multipart` |

```toml
[dependencies]
bitrix24 = { version = "0.2.0", features = ["blocking", "typed"] }
serde_json = "1"
```

## Как устроен

`blocking::Client` оборачивает асинхронный `bitrix24::Client` и владеет собственным рантаймом Tokio с одним рабочим потоком. Вызов выполняется в потоке, который его сделал, а рабочий поток ведёт фоновые задачи, например обновление токена OAuth, между вызовами и после них. Клоны, в том числе от `with_call_timeout`, разделяют пул соединений, сессию OAuth и рантайм. Клиент `Send + Sync`, `Pager` — `Send`. Вызовы клонов из нескольких потоков идут одновременно.

Конструкторы повторяют асинхронный клиент: `new` и `builder` для вебхуков v1 и v3, `from_session`, `from_session_v3`, `session_builder` и `session_v3_builder` с feature `oauth`. Строитель принимает те же настройки: повторы, таймауты, прокси, корневые сертификаты и пул соединений. Уже настроенный `bitrix24::Client` оборачивает `from_async`. Ошибки, пакеты, курсоры страниц и таймауты ведут себя так же, как в асинхронном API.

```no_run
use bitrix24::blocking::Client;
use bitrix24::{Batch, Result};

fn main() -> Result<()> {
    let client = Client::new(&std::env::var("B24_TEST_WEBHOOK_URL").unwrap())?;

    let _profile = client.call("profile", &())?;

    let mut batch = Batch::new();
    let me = batch.add("user.current", &())?;
    let _result = client.call_batch(&batch)?.decode::<serde_json::Value>(&me)?;

    let mut pages = client.pages("crm.deal.list", &serde_json::json!({"select": ["ID"]}))?;
    while let Some(rows) = pages.next_page()? {
        println!("{} rows", rows.len());
    }
    Ok(())
}
```

## Типизированные методы

Отдельных синхронных обёрток у типизированных методов нет. `run` выполняет асинхронное замыкание над вложенным клиентом до конца, поэтому доступен весь [каталог](typed-0.1.md):

```no_run
# fn example(client: &bitrix24::blocking::Client) -> bitrix24::Result<()> {
let me = client.run(async |c| c.user().current().await)?;
let deals = client.run(async |c| {
    let first = c.call("crm.deal.list", &()).await?;
    let second = c.call("crm.deal.list", &serde_json::json!({"start": 50})).await?;
    Ok((first, second))
})?;
# let _ = (me, deals);
# Ok(()) }
```

Асинхронные замыкания (`async |c| ...`) стабильны с Rust 1.85. Для произвольного future есть `block_on`. Он возвращает результат future, обёрнутый в `bitrix24::Result`.

## Внутри асинхронного рантайма

Синхронный клиент не блокирует поток асинхронного рантайма. Если вызов сделан внутри Tokio, в том числе в потоке `spawn_blocking`, клиент сразу возвращает `Error::Blocking` и не отправляет запрос. В асинхронном коде используйте `bitrix24::Client`. Синхронную библиотеку из асинхронного приложения вызывайте в отдельном `std::thread`.

Последний владелец клиента может удалить его и внутри рантайма, паники не будет. Если у рантайма клиента остались фоновые задачи, удаление не ждёт их и не отменяет: рантайм завершается в отдельном потоке, когда задачи закончатся, но не позже чем через 60 секунд. Выход из процесса прерывает их, как и в асинхронном клиенте.

## OAuth

`from_session` и `from_session_v3` работают как у асинхронного клиента. Обмен refresh-токена запускается задачей на рабочем потоке рантайма клиента и не зависит от вызова, который его начал. Если вызов прерван по `with_call_timeout` или таймауту страницы, а клиент удалён, обмен всё равно завершится и новая пара будет сохранена в `TokenStore`. Другие клиенты той же `Session`, синхронные и асинхронные, получают её без ожидания следующего вызова.

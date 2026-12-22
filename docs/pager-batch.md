# Обход списков и ID команд в REST v1

## Имя параметра смещения

Обычный `client.pages(method, &params)` использует `start`. Если метод принимает смещение в другом поле, передайте его имя в `pages_with_cursor`. В обоих случаях клиент берёт следующее смещение из `next` ответа. Вычислять его по числу полученных строк нельзя. Например, [список коллег](https://apidocs.bitrix24.ru/api-reference/chats/departments/im-department-colleagues-list.html) принимает `OFFSET` и по умолчанию возвращает ID.

```no_run
use bitrix24::{Client, Pager, Result};
use serde_json::json;
use std::time::Duration;

fn colleagues(client: &Client) -> Result<Pager> {
    let params = json!({"OFFSET": 0});
    let pager = client.pages_with_cursor("im.department.colleagues.list", &params, "OFFSET")?;
    Ok(pager.with_page_timeout(Duration::from_secs(15)))
}
```

- Имя соответствует `[A-Za-z_][A-Za-z0-9_]*`. Имена `auth`, `filter`, `order`, `sort` и `select` зарезервированы в любом регистре.
- Начальное смещение задаётся в выбранном поле числом или строкой из десятичных цифр в диапазоне `u64`. По умолчанию отправляется ноль. Ключ ищется без учёта регистра, а в запросе пишется именно так, как указано в третьем аргументе.
- При выборе другого курсора уберите из верхнего уровня `start` и `auth`. Два варианта одного ключа, например `OFFSET` и `offset`, дают `Error::Params` до HTTP. Вложенные ключи остаются без изменений.
- Если `next` отсутствует, текущая страница последняя. Повтор или уменьшение смещения даёт `Error::CursorStalled`. Автоматический обход на REST v3 недоступен. Пакетные запросы REST v3 выполняет отдельный `BatchV3`, см. [проверку batch v3](batch-v3-probe.md#ru).

## Ограничить работу за один вызов

`take_with_page_limit(n, max_pages)` возвращает до `n` строк и загружает не более `max_pages` новых страниц. Следующий вызов получает собственный лимит. При нуле страниц доступны только строки из буфера, а при нуле строк буфер сохраняется. `take(n)` по-прежнему работает без ограничения по числу страниц. `next_page()` сначала отдаёт остаток буфера.

```no_run
use bitrix24::{Client, Result, ScanOptions};
use serde_json::json;

async fn count_deals(client: &Client) -> Result<usize> {
    let params = json!({"select": ["ID", "TITLE"]});
    let mut scan = client.scan("crm.deal.list", &params, ScanOptions::desc())?;
    let mut count = 0;
    while !scan.is_exhausted() {
        let rows = scan.take_with_page_limit(100, 2).await?;
        count += rows.len();
    }
    Ok(count)
}
```

Короткая порция может означать исчерпание лимита. Проверяйте `is_exhausted()` — он возвращает `true`, когда конец списка подтверждён и буфер пуст. Лимит считает логические загрузки страниц. Одна загрузка может потребовать нескольких HTTP-попыток. Повторы чтения и ожидание OAuth входят в [таймаут страницы](call-timeout.md).

Для `scan` нужен уникальный числовой ID. При явном `select` включите его в выборку. Клиент отправляет `start=-1`. При сортировке по возрастанию следующая страница запрашивается с `>ID`, при убывании с `<ID`. Границу задаёт последняя строка полностью проверенной страницы. Даже после одной строки нужен следующий запрос. Конец подтверждает пустой массив без `next`. При одновременных изменениях на сервере обход не гарантирует снимок данных на один момент.

Для обоих режимов пустая страница с `next` означает `Error::CursorStalled`. После ошибки курсор и `total` остаются на последней принятой странице. Уже загруженные строки сохраняются. Повторите вызов на том же `Pager` или заберите накопленное через `take_with_page_limit(n, 0)`.

## Сопоставить ID с командами

`BatchResult::ids_by_position()` возвращает `Vec<Option<Id>>` длиной `order().len()`, включая все команды в `Error::Chunked.partial`. Индекс совпадает с порядком добавления команд. Привычный `ids()` сохраняет ошибки декодирования и команд, пропуская `Unknown` и `NotSent`.

```no_run
use bitrix24::{Batch, BatchResult, Client, CmdId, Error, Id, Result};

async fn submit(
    client: &Client,
    batch: &Batch,
    mut save: impl FnMut(&CmdId, Option<Id>),
) -> Result<BatchResult> {
    let outcome = client.call_batch_chunked(batch).await;
    let result = match &outcome {
        Ok(result) => result,
        Err(Error::Chunked { partial, .. }) => partial.as_ref(),
        Err(_) => return outcome,
    };
    for (command, id) in result.order().iter().zip(result.ids_by_position()) {
        save(command, id);
    }
    outcome
}
```

В позиции будет `Some(Id)`, только если команда успешно вернула положительный ID отдельным числом или десятичной строкой. Ноль, `null`, `true`, объект с вложенным ID и другие ответы без такого ID дают `None`. Для разбора используйте `state()`, `get()` и `decode()`. Статусы `Failed`, `Skipped`, `Unknown` и `NotSent` тоже дают `None`.

Например, при потере ответа на вторую часть из 101 команды первые 50 позиций сохранят подтверждённые ID, позиции 51–100 получат статус `Unknown`, а 101-я — `NotSent`. Если часть ответа удалось подтвердить, её ID остаются на своих местах. Перед повтором записи с неизвестным исходом сверьте состояние на сервере.

# Удаление задач и работа с результатами в REST 3.0

Включите Cargo feature `typed` и создайте клиент REST 3.0 со скоупом `tasks`. На адресе REST v1 все шесть методов `client.tasks()` вернут `Error::V1Unsupported` до HTTP. В [обзоре методов задач](https://apidocs.bitrix24.ru/api-reference/tasks/) действия смены статуса, включая [начало работы](https://apidocs.bitrix24.ru/api-reference/tasks/status/tasks-task-start.html) и [завершение](https://apidocs.bitrix24.ru/api-reference/tasks/status/tasks-task-complete.html), описаны для прежней версии API. Эти вызовы в модуль REST 3.0 не входят.

| Метод SDK | Метод REST и тело POST | Значение внутри `bitrix24::Result` |
| --- | --- | --- |
| `delete(id)` | [tasks.task.delete](https://apidocs.bitrix24.ru/api-reference/tasks/tasks-task-delete-rest-v3.html) — `{"id":51}`, ID задачи | `bool` из `result.result` |
| `result_list(task_id, &params)` | [tasks.task.result.list](https://apidocs.bitrix24.ru/api-reference/tasks/result/tasks-task-result-list-rest-v3.html) — `{"filter":[["taskId",51]]}` и параметры страницы | `Vec<TaskResult>` из `result.items` |
| `result_add(task_id, text)` | [tasks.task.result.add](https://apidocs.bitrix24.ru/api-reference/tasks/result/tasks-task-result-add.html) — `{"fields":{"taskId":51,"text":"Готово"}}` | `TaskResult` из `result.item` |
| `result_add_from_chat_message(message_id)` | [tasks.task.result.addfromchatmessage](https://apidocs.bitrix24.ru/api-reference/tasks/result/tasks-task-result-addfromchatmessage.html) — `{"fields":{"messageId":335}}`, ID существующего сообщения в чате задачи | `TaskResult` из `result.item` |
| `result_update(id, text)` | [tasks.task.result.update](https://apidocs.bitrix24.ru/api-reference/tasks/result/tasks-task-result-update.html) — `{"id":17,"fields":{"text":"Проверено"}}`, ID результата | `TaskResult` из `result.item` |
| `result_delete(id)` | [tasks.task.result.delete](https://apidocs.bitrix24.ru/api-reference/tasks/result/tasks-task-result-delete.html) — `{"id":17}`, ID результата | `bool` из `result.result` |

## Найти результат по сообщению

Метод `result_list` сам добавляет обязательное условие равенства по `taskId`. В `ListParams.filter` передавайте условия по другим полям. Повторное условие по `taskId`, в том числе во вложенной группе, вернёт `Error::Params`. Для фильтра по `status` используйте `open` или `closed`. Другое значение портал может пропустить без ошибки.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::restv3::{ListParams, Pagination};
use bitrix24::typed::tasks::TaskResult;
use serde_json::json;

async fn by_message(client: &Client, task_id: Id, message_id: Id) -> Result<Vec<TaskResult>> {
    let params = ListParams {
        filter: Some(vec![json!(["messageId", message_id])]),
        select: Some(vec!["id".into(), "messageId".into(), "status".into()]),
        pagination: Some(Pagination { limit: Some(10), offset: Some(0), ..Default::default() }),
        ..Default::default()
    };
    client.tasks().result_list(task_id, &params).await
}
```

Один вызов возвращает одну страницу. Пустой массив `items` даёт пустой вектор. Даже при узкой выборке портал возвращает `id`. SDK проверяет положительный ID у каждой записи и совпадение `taskId`, если он указан в ответе. При ошибке в строке вся страница возвращает `Error::Protocol`.

Пропущенные поля и `null` в `TaskResult` дают `None`. Если файлов нет, `file_ids` может равняться `None` или `Some(vec![])`. Права текущего пользователя доступны в `rights.edit` и `rights.remove`. Исходный объект, в том числе выбранный через `select` объект `author`, хранится в `raw`. Не выводите текст и исходные данные в журнал.

## Создать и уточнить текст результата

```no_run
use bitrix24::{Client, Error, Id, Result};
use bitrix24::typed::tasks::TaskResult;

async fn record_work(client: &Client, task_id: Id) -> Result<TaskResult> {
    let tasks = client.tasks();
    let created = tasks.result_add(task_id, "Подготовлен отчёт").await?;
    let result_id = created.id.ok_or(Error::Protocol("missing task result ID"))?;
    tasks.result_update(result_id, "Отчёт проверен").await
}
```

При создании из сообщения SDK сверяет полученный `messageId` с запрошенным. Если поле отсутствует или не совпадает, проверьте список перед повтором.

Передавайте положительные идентификаторы и непустой текст. Добавление результата может включить автора в наблюдатели задачи. Изменять текст может автор, удалять результат — автор или администратор. Оба метода удаления сохраняют `false`. У администратора `result_delete` может вернуть `true` для отсутствующей записи. При необходимости проверьте список результатов с фильтром по `id`.

Чтение списка допускает повторы по политике клиента. Записи сохраняют стандартную политику SDK. После неоднозначного HTTP 502 клиент их не повторяет. При явном отказе `QUERY_LIMIT_EXCEEDED` возможен повтор. Повторное создание из одного `messageId` даёт дубликат, поэтому перед ручной попыткой проверьте список по задаче и сообщению.

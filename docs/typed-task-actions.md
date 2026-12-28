# Deleting tasks and working with results in REST 3.0

Enable the `typed` Cargo feature and create a REST 3.0 client with the `tasks` scope. With a REST v1 endpoint, all six methods of `client.tasks()` return `Error::V1Unsupported` before any HTTP request. In the [overview of task methods](https://apidocs.bitrix24.com/api-reference/tasks/), the actions that change the status, including [starting work](https://apidocs.bitrix24.com/api-reference/tasks/status/tasks-task-start.html) and [completing a task](https://apidocs.bitrix24.com/api-reference/tasks/status/tasks-task-complete.html), are described for the previous version of the API. These calls are not part of the REST 3.0 module.

| SDK method | REST method and POST body | Value inside `bitrix24::Result` |
| --- | --- | --- |
| `delete(id)` | [tasks.task.delete](https://apidocs.bitrix24.com/api-reference/tasks/tasks-task-delete-rest-v3.html): `{"id":51}`, the task ID | `bool` from `result.result` |
| `result_list(task_id, &params)` | [tasks.task.result.list](https://apidocs.bitrix24.com/api-reference/tasks/result/tasks-task-result-list-rest-v3.html): `{"filter":[["taskId",51]]}` and page parameters | `Vec<TaskResult>` from `result.items` |
| `result_add(task_id, text)` | [tasks.task.result.add](https://apidocs.bitrix24.com/api-reference/tasks/result/tasks-task-result-add.html): `{"fields":{"taskId":51,"text":"Done"}}` | `TaskResult` from `result.item` |
| `result_add_from_chat_message(message_id)` | [tasks.task.result.addfromchatmessage](https://apidocs.bitrix24.com/api-reference/tasks/result/tasks-task-result-addfromchatmessage.html): `{"fields":{"messageId":335}}`, the ID of an existing message in the task chat | `TaskResult` from `result.item` |
| `result_update(id, text)` | [tasks.task.result.update](https://apidocs.bitrix24.com/api-reference/tasks/result/tasks-task-result-update.html): `{"id":17,"fields":{"text":"Checked"}}`, the result ID | `TaskResult` from `result.item` |
| `result_delete(id)` | [tasks.task.result.delete](https://apidocs.bitrix24.com/api-reference/tasks/result/tasks-task-result-delete.html): `{"id":17}`, the result ID | `bool` from `result.result` |

## Find a result by message

The `result_list` method itself adds the required equality condition on `taskId`. In `ListParams.filter`, pass conditions on other fields. A repeated condition on `taskId`, including one in a nested group, returns `Error::Params`. To filter by `status`, use `open` or `closed`. With any other value, the portal may not report an error.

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

One call returns one page. An empty `items` array gives an empty vector. Even with a narrow selection, the portal returns `id`. The SDK checks that each record has a positive ID and that `taskId` matches if it is present in the response. If a row contains an error, the whole page returns `Error::Protocol`.

Omitted fields and `null` in `TaskResult` become `None`. If there are no files, `file_ids` can be `None` or `Some(vec![])`. The permissions of the current user are available in `rights.edit` and `rights.remove`. The original object, including the `author` object selected through `select`, is stored in `raw`. Do not log the text or the original data.

## Create a result and refine its text

```no_run
use bitrix24::{Client, Error, Id, Result};
use bitrix24::typed::tasks::TaskResult;

async fn record_work(client: &Client, task_id: Id) -> Result<TaskResult> {
    let tasks = client.tasks();
    let created = tasks.result_add(task_id, "Report prepared").await?;
    let result_id = created.id.ok_or(Error::Protocol("missing task result ID"))?;
    tasks.result_update(result_id, "Report checked").await
}
```

When a result is created from a message, the SDK checks the received `messageId` against the requested one. If the field is absent or does not match, check the list before you retry.

Pass positive identifiers and non-empty text. Adding a result can make its author an observer of the task. The author can change the text. The author or an administrator can delete the result. Both delete methods return `false` from the server as is. For an administrator, `result_delete` can return `true` for a record that does not exist. If needed, check the list of results with a filter by `id`.

Reading the list allows retries according to the client policy. Writes keep the SDK's standard policy. After an ambiguous HTTP 502, the client does not retry them. On an explicit `QUERY_LIMIT_EXCEEDED` rejection, a retry is possible. Creating a result again from the same `messageId` produces a duplicate, so check the list by task and message before a manual attempt.

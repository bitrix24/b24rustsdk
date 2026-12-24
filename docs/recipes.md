# Примеры интеграции

Во всех примерах асинхронный код работает в Tokio. Первые три используют базовую сборку. Следующие требуют `oauth`, `app` или `multipart`. Для типизированного чтения v1 и v3 см. [отдельный пример](typed-0.1.md).

## Прочитать профиль

```rust,no_run
use bitrix24::{Client, Id, Result};
use serde::Deserialize;

#[derive(Deserialize)]
struct User {
    #[serde(rename = "ID")]
    id: Id,
}

async fn user_id(client: &Client) -> Result<Id> {
    let user: User = client.call_json("user.current", &()).await?;
    Ok(user.id)
}
```

## Выгрузить сделки по возрастанию ID

Обрабатывайте данные по страницам. При изменении записей во время чтения выборка может измениться.

```rust,no_run
use bitrix24::{Client, Result, ScanOptions};
use serde_json::json;

async fn export(client: &Client) -> Result<usize> {
    let params = json!({"select":["ID","TITLE"]});
    let mut scan = client.scan("crm.deal.list", &params, ScanOptions::asc())?;
    let mut count = 0;
    while let Some(rows) = scan.next_page().await? {
        // Здесь можно сохранить страницу в целевой системе.
        count += rows.len();
    }
    Ok(count)
}
```

## Разобрать частичный результат batch

В этом примере каждая команда создаёт запись и возвращает положительный ID. Функция сохраняет подтверждённые ID вместе с именами команд в переданном векторе. В приложении храните этот журнал отдельно для каждого пакета. Перед повтором записи проверьте исходы `Unknown` и ответы без ожидаемого ID.

Если есть ссылки, включите `batch.halt`. Каждая ссылка должна указывать на более раннюю команду той же части. Для собственных имён команд используйте хотя бы один нецифровой символ.

```rust
use bitrix24::{Batch, BatchResult, Client, CmdId, Error, Id};

#[derive(Debug)]
enum RunError {
    Partial(BatchResult),
    Sdk(Error),
}

async fn run(
    client: &Client,
    batch: &Batch,
    saved: &mut Vec<(CmdId, Id)>,
) -> Result<BatchResult, RunError> {
    let before = saved.len();
    let mut save = |result: &BatchResult| {
        for (cmd, id) in result.order().iter().zip(result.ids_by_position()) {
            if let Some(id) = id {
                saved.push((cmd.clone(), id));
            }
        }
    };
    let result = client
        .call_batch_chunked(batch)
        .await
        .inspect_err(|error| {
            if let Error::Chunked { partial, .. } = error {
                save(partial);
            }
        })
        .map_err(RunError::Sdk)?;
    save(&result);
    if result.has_errors() || saved.len() - before != result.order().len() {
        return Err(RunError::Partial(result));
    }
    Ok(result)
}
# include!(concat!(env!("CARGO_MANIFEST_DIR"), "/examples/acceptance/recipe.rs"));
# fn main() { check_recipe(); }
```

При `RunError::Partial(result)` проверьте `result.state(id)`, `result.errors()` и `result.ids_by_position()`. При `RunError::Sdk(Error::Chunked { partial, chunk, source, .. })` те же состояния доступны в `partial`, а номер части и причина сбоя сохранены. Например, при отказе команды 52 из 120 с `halt = true` журнал содержит 51 ID, ещё 48 команд пропущены и 20 не отправлены.

## Обменять код и сохранить первую пару

Используйте одноразовый случайный `state`, связанный с попыткой входа. Извлеките ожидаемое значение из сессии пользователя и удалите его до вызова. Передайте хранилище новой выдачи с начальной версией 0. Реализация `TokenStore` атомарно сохраняет пару и увеличивает версию. Пример реализации в памяти есть в [тестах OAuth](../src/oauth/tests.rs).

```rust,no_run
use bitrix24::{Client, oauth::{self, OAuthError, Session, TokenStore}};
use std::sync::Arc;

async fn complete_login(
    oauth: oauth::Client,
    store: Arc<dyn TokenStore>,
    expected: String,
    returned: &str,
    code: &str,
) -> bitrix24::Result<Client> {
    if expected.is_empty() || expected != returned {
        return Err(OAuthError::Invalid.into());
    }
    let pair = oauth.exchange_code(code).await?;
    store.save(0, &pair).await.map_err(|_| OAuthError::Storage)?;
    let session = Session::load(oauth, store).await?;
    Client::from_session(session)
}
```

Разделяйте хранилища по приложению, установке, пользователю и выдаче. Для повторного запуска загрузите сохранённую пару через `Session::load`. Когда несколько процессов используют один грант, приложение координирует обновление между ними.

## Проверить входящее событие

Выберите активную установку по ID приложения и `member_id`. Установка может отсутствовать при первом `ONAPPINSTALL`. После проверки приложение само сохраняет замену или отключает установку при удалении. Полезную нагрузку события валидируйте отдельно.

```rust,no_run
use bitrix24::app::{AppEvent, AppError, Installation, Verified, Verifier};

async fn event(
    verifier: &Verifier, saved: Option<&Installation>, mime: &str, body: &[u8]
) -> Result<Verified<AppEvent>, AppError> {
    let event = AppEvent::parse(mime, body)?;
    verifier.verify_event(event, saved).await
}
```

## Отправить файл

Передайте имя метода, поля и файла по контракту конкретного метода v1. Убедитесь, что метод поддерживает multipart. По умолчанию SDK ограничивает размер данных значением 16 МиБ.

```rust,no_run
use bitrix24::{Client, CallResult, Result, Upload};

async fn upload(client: &Client, method: &str, field: &str, bytes: Vec<u8>) -> Result<CallResult> {
    let form = Upload::new().file(field, "sample.docx", bytes);
    client.call_multipart(method, form).await
}
```

### Загрузить DOCX в шаблон CRM

Методы `crm.documentgenerator.template.add` и `crm.documentgenerator.template.update` читают файл только как пару `[имя, base64]` в `fields.file`. Сервер отвечает HTTP 400 на отдельную двоичную часть `fields[file]`. С Cargo feature `typed` передайте байты файла в `TemplateFile::from_bytes`, и SDK закодирует их сам.

```rust,no_run
# #[cfg(feature = "typed")]
async fn add_template(client: &bitrix24::Client, numerator: bitrix24::Id, docx: &[u8])
    -> bitrix24::Result<bitrix24::typed::templates::Template>
{
    use bitrix24::typed::templates::{TemplateFields, TemplateFile, YesNo};
    // let docx = std::fs::read("contract.docx")?;
    let file = TemplateFile::from_bytes("contract.docx", docx)?;
    let mut fields = TemplateFields::new("Договор", file, numerator, "ru", vec!["2".into()]);
    fields.active = Some(YesNo::No);
    client.templates().add(&fields).await
}
```

Тот же `TemplateFile` заменяет файл через `update(id, &fields)`. `from_bytes` возвращает `Error::Params`, если имя и закодированное содержимое превышают 16 МиБ, как и лимит `Upload` по умолчанию. Для формы multipart используйте `Upload::base64_file`: он создаёт текстовые поля `fields[file][0]` и `fields[file][1]` и учитывает длину кодированного текста в лимите.

```rust,no_run
use bitrix24::{CallResult, Client, Result, Upload};

async fn add_template(client: &Client, fields: Upload, bytes: Vec<u8>) -> Result<CallResult> {
    let form = fields.base64_file("fields[file]", "sample.docx", bytes);
    client.call_multipart("crm.documentgenerator.template.add", form).await
}
```

`call_multipart` отклоняет `Upload::file` для этих двух методов до HTTP с подсказкой `Upload::base64_file`. Для других методов, например `disk.*`, двоичная часть передаётся как прежде. Клиент не меняет способ передачи после ошибки записи.

[Полная форма и проверка содержимого](../examples/acceptance/files.rs) · [Создание шаблона CRM](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/templates/crm-document-generator-template-add.html) · [Форматы загрузки](https://apidocs.bitrix24.ru/api-reference/files/how-to-upload-files.html)

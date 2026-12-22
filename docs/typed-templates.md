# Шаблоны документов CRM в REST v1

Включите Cargo feature `typed`. Методы доступны через `client.templates()`, типы находятся в `bitrix24::typed::templates`. Нужны адрес REST v1, скоуп `crm` и права на изменение шаблонов генератора документов. Для работы с конкретным шаблоном нужны права на него. Для вычисления полей также нужен доступ к исходному элементу CRM. На адресе REST v3 SDK возвращает `Error::V3Unsupported` до отправки запроса.

## Методы

В таблице приведены ключи JSON и успешный результат внутри `bitrix24::Result`. Ссылки ведут в официальный справочник.

| Вызов SDK | Метод REST v1 | Запрос | Ответ |
| --- | --- | --- | --- |
| `get(id)` | [crm.documentgenerator.template.get](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/templates/crm-document-generator-template-get.html) | `id` | `Template` из `result.template` |
| `list(&params)` | [crm.documentgenerator.template.list](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/templates/crm-document-generator-template-list.html) | Необязательные `select`, `filter`, `order`, `start` | `ListResult` из `result.templates` и внешних `next`, `total` |
| `fields(&params)` | [crm.documentgenerator.template.getfields](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/templates/crm-document-generator-template-get-fields.html) | `id`, числовой `entityTypeId`, необязательные `entityId` и `values` | `Fields` с вычисленными значениями из `result.templateFields` |
| `add(&fields)` | [crm.documentgenerator.template.add](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/templates/crm-document-generator-template-add.html) | `fields` с именем, файлом, нумератором, регионом и привязками | Созданный `Template` из `result.template` |
| `update(id, &fields)` | [crm.documentgenerator.template.update](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/templates/crm-document-generator-template-update.html) | `id`, объект `fields` с изменениями | Сохранённый `Template` из `result.template` |
| `delete(id)` | [crm.documentgenerator.template.delete](https://apidocs.bitrix24.ru/api-reference/crm/document-generator/templates/crm-document-generator-template-delete.html) | `id` | `()` только при явном `"result": null` |

## Чтение

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::templates::{EntityTypeId, Fields, FieldsParams, ListParams, ListResult, Order, Sort};

async fn page(client: &Client) -> Result<ListResult> {
    client.templates().list(&ListParams {
        select: Some(vec!["name".into(), "users".into(), "entityTypeId".into()]),
        order: Order(vec![Sort::asc("sort"), Sort::desc("id")]),
        start: Some(0),
        ..Default::default()
    }).await
}

async fn for_deal(client: &Client, template: Id, deal: Id) -> Result<Fields> {
    let mut params = FieldsParams::new(template, EntityTypeId::DEAL);
    params.entity_id = Some(deal);
    client.templates().fields(&params).await
}
```

- В `result.templates` ключом служит строковый ID. SDK возвращает `Vec<(Id, Template)>` в порядке ответа. Ключ сохраняется отдельно, даже если `select` исключил поле `id`. Нулевой ключ, повторяющиеся ID и несовпадение с указанным в записи ID приводят к `Error::Protocol`. Пустая страница допускает `[]` и `{}`. Непустой массив отклоняется.
- На странице до 50 записей. Передавайте смещение `next` в `start`, если оно есть. Нулевой счётчик сохраняется как `Some(0)`. Приоритет сортировки задаёт последовательность полей в `Order`. Для фильтра по привязкам используйте ключ `entityTypeId` или `=entityTypeId`.
- Коды привязок шаблона хранятся строками. Встречаются `"2"`, `"2_category_0"`, `"177_1"` и имена провайдеров. В списке `users` приходит массивом кодов (`Users::Codes`), в отдельной записи — объектом (`Users::ByCode`). Оба поля можно запросить явно в `select`.
- `fields` вычисляет значения для выбранного типа CRM. Объект `values` передаёт подстановки без изменения элемента. В `Fields.fields` ключом служит код поля. `TemplateField.value` может содержать строку или массив вариантов с логическим признаком `selected`.
- Пропуск и JSON `null` в необязательных полях дают `None`. Исходный JSON доступен в `Template.raw` и `TemplateField.raw`. В ответах `get`, `add` и `update` требуется положительный ID. При обращении по ID ответ должен ему соответствовать.
- Не журналируйте `raw`, содержимое файла, вычисленные поля и ссылки `download`, `downloadMachine`. Ссылки могут содержать параметры авторизации. SDK не скачивает файл автоматически.

## Создание через JSON и частичное обновление

Следующий пример создаёт неактивный шаблон для одного пользователя. `TemplateFile::from_bytes` принимает имя и байты DOCX и кодирует их в стандартный base64 с выравниванием. SDK отправит их как `fields.file = [имя, base64]` — этот формат подтверждён на портале. Как и `Upload::base64_file`, метод возвращает `Error::Params` без запроса, если байты пусты, имя пустое или содержит управляющие символы, а также если имя и закодированное содержимое превышают 16 МиБ — лимит `Upload` по умолчанию. Готовую строку base64 без префикса data URL по-прежнему принимает `TemplateFile::new`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::templates::{Template, TemplateFields, TemplateFile, YesNo};

async fn add(client: &Client, numerator: Id, user: Id, docx: &[u8]) -> Result<Template> {
    let file = TemplateFile::from_bytes("example.docx", docx)?;
    let mut fields = TemplateFields::new("Пробный договор", file, numerator, "ru", vec!["2".into()]);
    fields.users = Some(vec![format!("U{user}")]);
    fields.active = Some(YesNo::No);
    client.templates().add(&fields).await
}

async fn replace_file(client: &Client, id: Id, docx: &[u8]) -> Result<Template> {
    let patch = TemplateFields {
        file: Some(TemplateFile::from_bytes("example.docx", docx)?),
        ..Default::default()
    };
    client.templates().update(id, &patch).await
}

async fn rename(client: &Client, id: Id) -> Result<Template> {
    let patch = TemplateFields {
        name: Some("Договор поставки".into()),
        timezone: Some(None),
        ..Default::default()
    };
    client.templates().update(id, &patch).await
}
```

При обновлении `None` пропускает поле, поэтому для переименования повторно отправлять файл не нужно. Для `timezone` и `title_pattern` значение `Some(None)` отправляет JSON `null` и сбрасывает настройку. `Some(Some(value))` передаёт строку. Списки `users` и `entityTypeId` заменяют привязки, если после обработки сервером остаются допустимые значения. Пустой список привязки не очищает.

## Загрузка через multipart

С дополнительной Cargo feature `multipart` методы `add_multipart` и `update_multipart` принимают обычный `bitrix24::Upload`. В форму передавайте только поля `fields[...]`. Метод `update_multipart(id, form)` добавляет верхнеуровневый `id` сам. Оба метода отклоняют посторонние верхнеуровневые ключи и двоичные части `Upload::file` до HTTP. Сервер читает `fields[file]` только как пару имени и base64 и отвечает HTTP 400 на двоичную часть, поэтому общий `call_multipart` тоже отклоняет `Upload::file` для `crm.documentgenerator.template.add` и `crm.documentgenerator.template.update`. Для других методов, например `disk.*`, двоичные части передаются как прежде. Для передачи DOCX используйте `base64_file`, который создаёт два текстовых поля `fields[file][0]` и `fields[file][1]`. Кодирование выполняет `Upload`. См. [проверку форматов загрузки](acceptance.md) и [пример с обоими форматами](../examples/acceptance/files.rs).

```no_run
# #[cfg(feature = "multipart")]
async fn upload(client: &bitrix24::Client, bytes: Vec<u8>, numerator: bitrix24::Id, user: bitrix24::Id)
    -> bitrix24::Result<bitrix24::typed::templates::Template>
{
    let form = bitrix24::Upload::new()
        .field("fields[name]", "Пробный договор")
        .field("fields[active]", "N")
        .field("fields[region]", "ru")
        .field("fields[numeratorId]", numerator.to_string())
        .field("fields[users][0]", format!("U{user}"))
        .field("fields[entityTypeId][0]", "2")
        .base64_file("fields[file]", "example.docx", bytes);
    client.templates().add_multipart(form).await
}
```

## Удаление и повторы

Если у шаблона есть документы, сервер сохраняет запись с `isDeleted = "Y"` и удаляет файл. Такой шаблон может вернуться из `get`. По умолчанию `list` исключает удалённые записи. Если связанных документов нет, сервер удаляет шаблон физически. Отсутствие ключа `result`, значения `false`, `true`, `[]` и `{}` не подтверждают удаление в этом интерфейсе.

Чтения `get`, `list` и `fields` используют `CallOptions::idempotent()`. После обрыва соединения или HTTP 502 без кода REST записи не повторяются. SDK не меняет формат загрузки при ошибке. В пределах бюджета попыток возможен повтор после явного `QUERY_LIMIT_EXCEEDED` или обновления OAuth при `401 expired_token`. При неопределённом результате создания проверьте список по уникальному имени до ручного повтора.

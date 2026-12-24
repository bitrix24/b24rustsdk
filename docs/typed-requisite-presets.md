# Шаблоны реквизитов в REST 3.0

Включите Cargo feature `typed`. Для [чтения шаблонов](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/index.html) нужны клиент REST v3, скоуп `crm` и право просматривать компании или контакты. Выберите `Owner::Company` или `Owner::Contact`. От типа владельца зависит только признак `is_default`. Один шаблон может быть основным для компаний и обычным для контактов.

## Получить шаблон или список

[preset_get](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-preset-get-rest-v3.html) принимает только положительный ID шаблона. SDK отправляет `{"id":7}` и читает `Preset` из `result.item`. Неактивный шаблон недоступен. При создании реквизита используйте `preset.id` в качестве `presetId`.

[preset_list](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-preset-list-rest-v3.html) возвращает все активные шаблоны из `result.items` за один вызов. С `ListParams::default()` клиент отправляет `{}`. Сервер сортирует по возрастанию `sort`, затем `id`. Можно задать `order` по одному или обоим ключам без повторов. SDK сохраняет приоритет ключей и передаёт направления `asc` и `desc` в нижнем регистре. Оставьте `filter`, `select` и `pagination` равными `None`, даже если хотите передать пустые значения.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::requisites::{Owner, presets::Preset};
use bitrix24::typed::restv3::{ListParams, Order, Sort};

async fn company_preset(client: &Client, id: Id) -> Result<Preset> {
    client.crm().requisites(Owner::Company).preset_get(id).await
}

async fn contact_presets(client: &Client) -> Result<Vec<Preset>> {
    let params = ListParams {
        order: Order(vec![Sort::asc("sort"), Sort::desc("id")]),
        ..Default::default()
    };
    client.crm().requisites(Owner::Contact).preset_list(&params).await
}
```

## Разобрать состав полей

В списке у каждого шаблона есть `countryId`. В ответе на `preset_get` он может отсутствовать, тогда `country_id` равен `None`. SDK читает ID из чисел и десятичных строк. Вектор `fields` сохраняет порядок показа в карточке.

- `FieldKind::RequisiteField` даёт в `name` имя поля для создания и изменения реквизита.
- `FieldKind::Address` обозначает адреса. У этого элемента `name` пустое.
- `FieldKind::UserField` обозначает пользовательское поле.
- `FieldKind::Unknown` обозначает вид, которого нет в этой версии SDK. Его название смотрите в `raw`.

Пустой `title` означает стандартное название. Флаг `in_short_list` отвечает за показ в краткой форме. И у `Preset`, и у `PresetField` свойство `extra` содержит дополнительные поля, а `raw` сохраняет исходный JSON объекта. Не записывайте их в журнал.

```rust
use bitrix24::Id;
use bitrix24::typed::crm::requisites::presets::{FieldKind, Preset};

let preset: Preset = serde_json::from_str(r#"{
    "id":"7", "name":"Пример", "isDefault":true, "sort":510,
    "fields":[
        {"name":"inn","kind":"requisiteField","title":"","inShortList":true,"sort":10},
        {"name":"","kind":"address","title":"","inShortList":false,"sort":20,"custom":true}
    ],
    "revision":2
}"#)?;
assert_eq!(preset.id, Id(7));
assert_eq!(preset.fields[0].name, "inn");
assert_eq!(preset.fields[1].kind, FieldKind::Address);
assert_eq!(preset.fields[1].extra["custom"], true);
assert_eq!(preset.extra["revision"], 2);
# Ok::<(), serde_json::Error>(())
```

На REST v1 оба метода возвращают `Error::V1Unsupported` до отправки запроса. Недопустимые параметры дают `Error::Params`. При неверной форме ответа, пропуске обязательного поля или несовпадении ID шаблона с запросом SDK возвращает `Error::Protocol`. После HTTP 502 без кода API клиент может повторить чтение в пределах настроенного числа попыток.

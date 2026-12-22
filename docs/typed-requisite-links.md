# Связи реквизитов с объектами CRM в REST v1

Включите возможность `typed` и используйте `client.requisite_links()` с клиентом REST v1 и скоупом `crm`. Типы доступны в `bitrix24::typed::requisite_links`. Для чтения и изменения нужны соответствующие права на объект CRM.

Эта группа нужна для совместимости. В справочнике Битрикс24 пометка **DEPRECATED** есть у `fields`, `get` и `register`. Для новых интеграций со сделками используйте [выбор реквизитов в REST v3](typed-requisite-selection.md). Для предложений и смарт-процессов выбор реквизита моей компании остаётся доступен через REST v1.

| Вызов SDK | Параметры REST v1 | Результат |
| --- | --- | --- |
| [`fields()`](https://apidocs.bitrix24.ru/api-reference/crm/requisites/links/crm-requisite-link-fields.html) | Пустой объект | `Fields` по кодам полей из `result` |
| [`get(key)`](https://apidocs.bitrix24.ru/api-reference/crm/requisites/links/crm-requisite-link-get.html) | `entityTypeId`, `entityId` | `GetResult::Link` с полной строкой или `GetResult::False` |
| [`list(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/requisites/links/crm-requisite-link-list.html) | Необязательные `select`, `filter`, `order`, `start` | `ListResult` с массивом `links` и внешними `next`, `total` |
| [`register(key, &fields)`](https://apidocs.bitrix24.ru/api-reference/crm/requisites/links/crm-requisite-link-register.html) | Все шесть полей внутри `fields`, коды в верхнем регистре | `bool` |
| [`unregister(key)`](https://apidocs.bitrix24.ru/api-reference/crm/requisites/links/crm-requisite-link-unregister.html) | `entityTypeId`, `entityId` | `bool` |

## Как прочитать связь

В `LinkKey` укажите тип и положительный ID самого объекта CRM. Поддерживаются сделка (2), старый счёт (`LEGACY_INVOICE`, 5), предложение (7), новый счёт (31) и смарт-процессы. Возьмите `entityTypeId` из [crm.type.list](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-list.html). Для смарт-процесса SDK проверяет [диапазоны типов](https://apidocs.bitrix24.ru/api-reference/crm/universal/user-defined-object-types/crm-type-add.html) от 128 до 191 включительно и чётные значения от 1030.

Примеры выполняются на локальном HTTP-сервере с синтетическими ответами.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::requisite_links::{EntityTypeId, GetResult, LinkKey, ListParams};
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback()
#     .http_builder(reqwest::Client::builder().no_proxy()).build()?;
# let row = json!({"ENTITY_TYPE_ID":"2","ENTITY_ID":"42","REQUISITE_ID":"60",
#     "BANK_DETAIL_ID":"0","MC_REQUISITE_ID":"2","MC_BANK_DETAIL_ID":"0"});
# for (method, result) in [("get", row.clone()), ("list", json!([row]))] {
#     Mock::given(path(format!("/rest/1/test/crm.requisite.link.{method}.json")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
let links = client.requisite_links();
let key = LinkKey::new(EntityTypeId::DEAL, Id(42));
match links.get(key).await? {
    GetResult::Link(link) => {
        assert_eq!(link.requisite_id, Some(Id(60)));
        assert_eq!(link.bank_detail_id, Some(Id(0)));
    }
    GetResult::False => return Err(bitrix24::Error::Params("Проверьте ключ объекта".into())),
}
let page = links.list(&ListParams::for_key(key)?).await?;
assert_eq!(page.links.len(), 1);
assert!(page.links[0].key() == Some(key));
# Ok(())
# }
```

Портал может вернуть HTTP 200 и `result: false` при недопустимых параметрах. SDK сохраняет этот ответ отдельным вариантом. Ошибка HTTP 400 с пустым кодом и описанием `Not found` остаётся `Error::Api`. Строка с четырьмя нулями означает, что реквизиты не выбраны. Пустой список даёт пустой `links`.

Полная строка содержит оба компонента ключа и четыре ID выбора. SDK принимает числа и десятичные строки. Ноль сохраняется как `Some(Id(0))`. Пропущенные в проекции поля дают `None`, а `key()` доступен только при наличии обеих частей ключа. Исходный JSON записи и описания поля доступен в `raw`. Не записывайте его в журнал.

## Как отобрать связи

Для точной выборки используйте `ListParams::for_key`. Портал учитывает для проверки прав точные ключи `ENTITY_TYPE_ID` и `ENTITY_ID`, в том числе с префиксом `=`. Неизвестное условие сервер может проигнорировать. SDK проверяет имена полей, форму значений и согласованность точных условий до отправки.

Пустой или пропущенный `select` выбирает все поля. Для проекции перечислите нужные коды. В фильтре допустимы коды `ENTITY_TYPE_ID`, `ENTITY_ID`, `REQUISITE_ID`, `BANK_DETAIL_ID`, `MC_REQUISITE_ID`, `MC_BANK_DETAIL_ID`. Для `@` и `!@` передайте непустой массив, для `=`, `!=`, `!`, `>`, `>=`, `<`, `<=` или условия без префикса — одно число или десятичную строку. Сортировку задаёт `Order` в порядке приоритета.

Страница содержит до 50 строк. Если есть `next`, передайте его в `start` после проверки через `i64::try_from`. Отрицательный `start` запрашивает первую страницу без подсчёта `total`. SDK проверяет выбранные поля и сверяет с фильтром все полученные ID. Если для проверки нужны оба компонента ключа, включите их в `select`.

## Как заменить или удалить связь

**Повторный вызов `register` заменяет выбор сразу для обеих сторон.** Передавайте также значения, которые надо сохранить. Банковский реквизит допустим только при ненулевом реквизите той же стороны. Портал проверяет принадлежность реквизитов клиенту и моей компании, а также принадлежность банковских реквизитов. Чтобы снять оба выбора, передайте `LinkFields::default()`. Это отправит четыре нуля. Для удаления самой связи вызовите `unregister`.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::requisite_links::{EntityTypeId, LinkFields, LinkKey};
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::{body_json, path}};
# use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/1/test/", server.uri())).allow_http_loopback()
#     .http_builder(reqwest::Client::builder().no_proxy()).build()?;
# Mock::given(path("/rest/1/test/crm.requisite.link.register.json"))
#     .and(body_json(json!({"fields":{"ENTITY_TYPE_ID":31,"ENTITY_ID":315,
#         "REQUISITE_ID":60,"BANK_DETAIL_ID":24,"MC_REQUISITE_ID":2,"MC_BANK_DETAIL_ID":0}})))
#     .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":true})))
#     .expect(1).mount(&server).await;
let key = LinkKey::new(EntityTypeId::SMART_INVOICE, Id(315));
let fields = LinkFields {
    requisite_id: Id(60),
    bank_detail_id: Id(24),
    mc_requisite_id: Id(2),
    mc_bank_detail_id: Id(0),
};
let registered = client.requisite_links().register(key, &fields).await?;
assert!(registered);
# Ok(())
# }
```

Запись сохраняет явный `false`. Проверяйте его перед продолжением работы. При неверной версии клиента SDK возвращает `Error::V3Unsupported`, при ошибках параметров — `Error::Params` до HTTP. Противоречивые ID и неверные формы ответа приводят к `Error::Protocol`.

После неоднозначного сбоя клиент может повторить `fields`, `get` и `list`. Для `register` и `unregister` действуют обычные правила записи. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах настроенного лимита. После обрыва связи сначала сверьте результат через `get` или `list`.

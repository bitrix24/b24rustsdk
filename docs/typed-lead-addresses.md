# Адрес лида и выгрузка адресов CRM в REST 3.0

Для [работы с адресами](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/index.html) включите Cargo feature `typed` и используйте клиент REST v3 со скоупом `crm`. Примеры выполняются на локальном HTTP-сервере с синтетическими данными.

## Как изменить, проверить или удалить адрес лида

У лида один адрес. В параметре `id` всех трёх методов передавайте **ID лида**. Для чтения нужны права на просмотр лида, для записи и удаления — на изменение.

| Вызов через `client.crm().lead_addresses()` | Что передаёт SDK | Что возвращает |
| --- | --- | --- |
| [`set(lead_id, &fields)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-lead-address-set-rest-v3.html) | `id` и непустой объект `fields` | `bool` из `result.result` |
| [`get(lead_id)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-entity-address-get-rest-v3.html) | `id` | `LeadAddress` из `result.item` |
| [`delete(lead_id)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-entity-address-delete-rest-v3.html) | `id` | `bool` из `result.result` |

`set` создаёт адрес или меняет только переданные поля. Укажите хотя бы одно из восьми строковых полей. Для очистки передайте пустую строку. Например, этот вызов задаст город и индекс, очистит номер офиса и сохранит остальные данные.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::lead_addresses::LeadAddressFields;
# use serde_json::json;
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::{body_json, path}};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/api/1/test/", server.uri())).allow_http_loopback()
#     .http_builder(reqwest::Client::builder().no_proxy()).build()?;
# let item = json!({"address1":"","address2":"","city":"Примерск","postalCode":"00123",
#     "region":"","province":"","country":"","countryCode":""});
# for (method, body, result) in [
#     ("set", json!({"id":42,"fields":{"city":"Примерск","postalCode":"00123","address2":""}}), json!({"result":true})),
#     ("get", json!({"id":42}), json!({"item":item})),
#     ("delete", json!({"id":42}), json!({"result":true})),
# ] {
#     Mock::given(path(format!("/rest/api/1/test/crm.lead.address.{method}")))
#         .and(body_json(body))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
let addresses = client.crm().lead_addresses();
let lead_id = Id(42);
let fields = LeadAddressFields {
    city: Some("Примерск".into()),
    postal_code: Some("00123".into()),
    address2: Some(String::new()),
    ..Default::default()
};
let saved = addresses.set(lead_id, &fields).await?;
assert!(saved);
let address = addresses.get(lead_id).await?;
assert_eq!(address.postal_code.as_deref(), Some("00123"));
assert_eq!(address.address2.as_deref(), Some(""));
// Если нужно удалить весь адрес, сам лид останется.
let deleted = addresses.delete(lead_id).await?;
assert!(deleted);
# Ok(())
# }
```

`get` возвращает все восемь полей — `address1`, `address2`, `city`, `postalCode`, `region`, `province`, `country` и `countryCode`. Даже у незаполненного адреса каждое поле содержит строку `""`. Пропущенное поле или `null` означает ошибку протокола. Отдельных `id`, `typeId` и `requisiteId` у адреса лида в этом ответе нет.

Для совместимости с новыми полями SDK передаёт ключи из `extra` вместе с хотя бы одним известным полем адреса. При совпадении ключей приоритет у типизированного значения. Поддержку дополнительных ключей определяет портал. Если поле неизвестно `AddressDto`, [метод записи](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-lead-address-set-rest-v3.html) вернёт HTTP 400. SDK сохранит код `BITRIX_REST_V3_EXCEPTION_UNKNOWNDTOPROPERTYEXCEPTION` в `Error::Api`.

Указывайте `countryCode` вместе с соответствующим названием страны в `country` на языке портала. При несовпадении портал может сохранить адрес без кода страны.

## Как выгрузить адреса нескольких владельцев

[`crm.address.list`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-address-list-rest-v3.html) требует прав **администратора Битрикс24**. Прав администратора CRM недостаточно. Метод возвращает одну страницу из `result.items`. Без `select` сервер присылает только `id` адреса. Чтобы найти владельца, выбирайте оба поля — `ownerTypeId` и `ownerId`. У лида тип равен 1, у контакта 3, у компании 4. Номера владельцев разных типов могут совпадать.

В примере выберем адреса лидов после адреса 100. Для следующего запроса подставьте последний полученный `id` в условие `>`. При смене типа адреса его ID меняется, поэтому во время выгрузки возможны пропуски или повторы.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::lead_addresses::DirectoryAddress;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use serde_json::json;
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::{body_json, path}};
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/api/1/test/", server.uri())).allow_http_loopback()
#     .http_builder(reqwest::Client::builder().no_proxy()).build()?;
# Mock::given(path("/rest/api/1/test/crm.address.list"))
#     .and(body_json(json!({"select":["id","ownerTypeId","ownerId","requisiteId","city"],
#         "filter":[["ownerTypeId","=",1],["id",">",100]],"order":{"id":"asc"},"pagination":{"limit":50}})))
#     .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":{"items":[
#         {"id":101,"ownerTypeId":1,"ownerId":42,"requisiteId":0,"city":""}
#     ]}}))).expect(1).mount(&server).await;
let params = ListParams {
    select: Some(vec!["id".into(), "ownerTypeId".into(), "ownerId".into(),
                      "requisiteId".into(), "city".into()]),
    filter: Some(vec![json!(["ownerTypeId", "=", 1]), json!(["id", ">", 100])]),
    order: Order(vec![Sort::asc("id")]),
    pagination: Some(Pagination { limit: Some(50), ..Default::default() }),
};
let page: Vec<DirectoryAddress> = client.crm().address_list(&params).await?;
assert_eq!(page[0].id, Some(Id(101)));
assert_eq!(page[0].owner_id, Some(Id(42)));
assert_eq!(page[0].requisite_id, Some(Id(0)));
assert_eq!(page[0].city.as_deref(), Some(""));
# Ok(())
# }
```

- В `select` доступны восемь строковых полей адреса и пять идентификаторов — `id`, `typeId`, `ownerTypeId`, `ownerId`, `requisiteId`. У лида `requisiteId` равен нулю. В [примере ответа для контактов](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-address-list-rest-v3.html) он тоже равен нулю. Определяйте тип владельца по `ownerTypeId`. Поля вне выборки остаются `None`, если сервер их пропустил. SDK учитывает точные условия и списки `in` при проверке вложенных групп. Для каждого скрытого поля он проверяет допустимые значения отдельно. В результат эти значения не подставляются.
- В [фильтрах REST 3.0](https://apidocs.bitrix24.ru/api-reference/rest-v3.html) используйте `id`, `typeId`, `ownerTypeId` и `ownerId`. Сравнения принимают число, `in` — непустой массив чисел, `between` — две границы. Поддерживаются вложенные группы `conditions` с логикой `and` или `or`. Сортировка доступна только по `id` в направлении `asc` или `desc`.
- Для `pagination` укажите положительный `limit` (по умолчанию 50), номер `page` от 1 или смещение `offset` от 0. Если переданы оба, сервер использует `page`. Пустой массив `items` даёт пустой `Vec`. Ошибка доступа сохраняется как `Error::Api`.

## Как обрабатывать ошибки

Клиент REST v1 вернёт `Error::V1Unsupported`. Нулевой ID лида, неверные поля или параметры выборки дают `Error::Params` до HTTP. Неверная обёртка ответа, отсутствие выбранного поля или противоречие идентификаторов приводят к `Error::Protocol` для всего вызова. Оригинал каждой записи с дополнительными полями доступен в `raw`. Не записывайте его в журнал. Формат `Debug` скрывает значения.

Проверяйте результат записи и удаления — SDK сохраняет явный `false`. При неоднозначном сбое, например HTTP 502, автоматически повторяться могут только чтения. Для `set` и `delete` действует обычная политика записи. Прежде чем отправлять такую операцию повторно, сверьте состояние через `get`.

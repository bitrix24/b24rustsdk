# Адреса компании и контакта в REST 3.0

Включите Cargo feature `typed`, используйте клиент REST v3 с путём `/rest/api/…/` и скоупом `crm`. Для чтения нужны права просмотра компании или контакта, для записи — права изменения. `client.crm().addresses(owner)` выбирает тип владельца. Для `Owner::Company` SDK вызывает `crm.company.address.*` и использует поле `companyId`, для `Owner::Contact` — `crm.contact.address.*` и `contactId`.

[У адреса есть собственный ID](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/index.html). Например, у компании 17 адрес 42 может храниться в реквизите 83. Для изменения этого адреса передайте `Id(42)`. При добавлении CRM сама выбирает или создаёт реквизит. Если нужно указать конкретный реквизит, используйте [методы адресов реквизита](typed-requisite-addresses.md) с ключом из `requisiteId` и `typeId`.

| Вызов SDK и контракт REST | Тело POST в JSON | Результат |
| --- | --- | --- |
| [`get(id)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-entity-address-get-rest-v3.html) | `id` адреса | `Address` из `result.item` |
| [`list(&params)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-entity-address-list-rest-v3.html) | `filter` по владельцу, дополнительно по типу. Необязательные `order` и `pagination` | Одна страница `Vec<Address>` из `result.items` |
| [`add(owner_id, type_id, &fields)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-entity-address-add-rest-v3.html) | Внутри `fields` передаются ID владельца, `typeId` и данные адреса | Положительный `Id` адреса из `result.id` |
| [`update(id, &fields)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-entity-address-update-rest-v3.html) | `id` адреса и `fields` с изменениями | `bool` из `result.result`, включая `false` |
| [`delete(id)`](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/addresses/crm-entity-address-delete-rest-v3.html) | `id` адреса. Реквизит сохраняется | `bool` из `result.result`, включая `false` |

## Найти юридический адрес компании

`ListParams::new(Id(17))` задаёт фильтр `[["companyId","=",17]]` для компании. Условие по `type_id` добавляется через И. Сервис охватывает все реквизиты одного владельца. Фильтр поддерживает только равенство. Для сортировки укажите `id` и `typeId` в порядке приоритета или одно из этих полей. SDK отправляет направления `asc` и `desc`.

По умолчанию сервер возвращает до 50 адресов. Укажите положительный `limit` и выбирайте страницу через `page` от 1 или смещение `offset` от 0. По [правилам REST 3.0](https://apidocs.bitrix24.ru/api-reference/rest-v3.html) при переданном `page` сервер игнорирует `offset`. Пустой массив `items` даёт пустой вектор. Отсутствие массива или неполная строка вызывает `Error::Protocol`. Ошибка доступа или поиска владельца остаётся ошибкой API.

Оба примера выполняются на локальном HTTP-сервере с синтетическими данными.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::{owner_addresses::ListParams, requisites::Owner};
use bitrix24::typed::restv3::{Order, Pagination, Sort};
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/api/1/test/", server.uri())).allow_http_loopback()
#     .http_builder(reqwest::Client::builder().no_proxy()).build()?;
# let row = json!({"id":42,"companyId":17,"typeId":6,"requisiteId":83,"city":"Пример",
#     "address1":"","address2":"","postalCode":"00123","region":"","province":"","country":"","countryCode":""});
# for (method, result) in [("list", json!({"items":[row]})), ("get", json!({"item":row}))] {
#     Mock::given(path(format!("/rest/api/1/test/crm.company.address.{method}")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
let api = client.crm().addresses(Owner::Company);
let params = ListParams {
    type_id: Some(Id(6)),
    order: Order(vec![Sort::asc("id")]),
    pagination: Some(Pagination { limit: Some(10), offset: Some(0), page: None }),
    ..ListParams::new(Id(17))
};
let rows = api.list(&params).await?;
if let Some(first) = rows.first() {
    let address = api.get(first.id).await?;
    assert_eq!(address.owner_id, Id(17));
    assert_eq!(address.requisite_id, Id(83));
    assert_eq!(address.postal_code, "00123");
}
# Ok(())
# }
```

Оба метода всегда возвращают все поля, поэтому SDK не отправляет `select`. Пустые строки сохраняются. SDK читает числовые ID и десятичные строки, сверяет тип владельца с маршрутом, ID адреса с запросом и строки страницы с фильтром. В каждой записи должно быть ровно одно поле владельца. В `owner` доступен его тип, в `owner_id` — идентификатор. В `extra` доступны дополнительные поля, в `raw` — исходный JSON адреса. Не записывайте их в журнал.

## Добавить, изменить и удалить адрес контакта

У владельца может быть один адрес каждого типа. Для создания и фильтра SDK принимает `1` (фактический), `4` (регистрация), `6` (юридический), `9` (бенефициар) и `11` (доставка). При создании заполните хотя бы одно из полей `address1`, `address2`, `city`, `postalCode`, `region`, `province`, `country`. Если указываете `countryCode`, CRM сверяет его с названием страны на языке портала.

```rust
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::{owner_addresses::AddressFields, requisites::Owner};
# use wiremock::{Mock, MockServer, ResponseTemplate, matchers::path};
# use serde_json::json;
# #[tokio::main(flavor = "current_thread")]
# async fn main() -> Result<()> {
# let server = MockServer::start().await;
# let client = Client::builder(format!("{}/rest/api/1/test/", server.uri())).allow_http_loopback()
#     .http_builder(reqwest::Client::builder().no_proxy()).build()?;
# for (method, result) in [("add", json!({"id":42})), ("update", json!({"result":true})),
#                          ("delete", json!({"result":true}))] {
#     Mock::given(path(format!("/rest/api/1/test/crm.contact.address.{method}")))
#         .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
#         .expect(1).mount(&server).await;
# }
let api = client.crm().addresses(Owner::Contact);
let fields = AddressFields {
    city: Some("Пример".into()),
    address2: Some("Офис 5".into()),
    ..Default::default()
};
let id = api.add(Id(23), Id(11), &fields).await?;
let patch = AddressFields { address2: Some(String::new()), ..Default::default() };
let updated = api.update(id, &patch).await?;
assert!(updated);
let deleted = api.delete(id).await?;
assert!(deleted);
# Ok(())
# }
```

При обновлении `None` пропускает поле, а пустая строка очищает его. Пустой объект `fields` допустим и ничего не меняет. Владелец и тип задаются только при создании. Поля `id` и `requisiteId` доступны только для чтения. Дополнительные поля можно передать через `extra`. При совпадении ключей приоритет имеет типизированное значение.

SDK проверяет версию и параметры до HTTP. На REST v1 возвращается `Error::V1Unsupported`, при некорректном вводе — `Error::Params`. Только `get` и `list` используют `CallOptions::idempotent()`. После потери ответа или HTTP 5xx без кода API запись автоматически не повторяется. Перед ручным повтором сверьте результат через `get` или `list`.

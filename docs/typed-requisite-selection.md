# Выбор реквизитов в сделке в REST 3.0

Включите Cargo feature `typed`. Для [выбора реквизитов](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/index.html) нужны клиент REST v3 и скоуп `crm`. Для чтения нужно право просмотра сделки, для записи — право её изменения. Во всех четырёх методах `id` — положительный ID сделки.

| Сторона сделки | Прочитать выбор | Заменить выбор | Кому принадлежит реквизит |
| --- | --- | --- | --- |
| Клиент | [deal_client_get](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-client-requisite-get-rest-v3.html) | [deal_client_set](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-client-requisite-set-rest-v3.html) | Компании или контакту, связанным со сделкой |
| Моя компания | [deal_company_get](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-my-company-requisite-get-rest-v3.html) | [deal_company_set](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-my-company-requisite-set-rest-v3.html) | Компании-продавцу из `myCompanyId` сделки |

## Прочитать выбор

С `GetParams::new(Id(42))` SDK отправляет `{"id":42}` и получает оба поля. В `select` можно указать только `requisiteId` и `bankRequisiteId`. Если нужен один ID, запросите только его.

Все четыре метода читают `SelectedRequisites` из `result.item`. Положительные ID в виде чисел и десятичных строк становятся `Some(Id)`. Значение `null` означает, что выбор снят. Оно и незапрошенное поле дают `None`. Различить их можно по исходному объекту `raw`, который сохраняет и дополнительные поля. Не выводите его в журнал.

```rust
use bitrix24::{Id, unwrap_key};
use bitrix24::typed::crm::selection::{SelectedRequisites, SelectionFields};
use serde_json::json;

let item: SelectedRequisites = serde_json::from_str(r#"{"bankRequisiteId":null}"#)?;
assert_eq!(item.bank_requisite_id, None);
assert_eq!(unwrap_key(&item.raw, "bankRequisiteId").unwrap().get(), "null");
assert!(unwrap_key(&item.raw, "requisiteId").is_none());

let mut fields = SelectionFields::new(Id(17));
assert_eq!(serde_json::to_value(fields)?, json!({"requisiteId":17}));
fields.bank_requisite_id = Some(Id(0));
assert_eq!(serde_json::to_value(fields)?, json!({"requisiteId":17,"bankRequisiteId":0}));
# Ok::<(), serde_json::Error>(())
```

## Заменить или снять выбор

Оба метода записи заменяют **всю пару**. В объекте `fields` обязателен `requisiteId`. Укажите в `bankRequisiteId` счёт, который относится к выбранному реквизиту. При `None` SDK пропускает ключ, при `Some(Id(0))` отправляет ноль. В обоих случаях сервер снимает выбор счёта. Чтобы снять оба выбора, передайте `SelectionFields::new(Id(0))`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::crm::selection::{SelectedRequisites, SelectionFields};
use bitrix24::typed::restv3::GetParams;

async fn read(client: &Client, deal: Id) -> Result<(SelectedRequisites, SelectedRequisites)> {
    let api = client.crm().selection();
    let customer = api.deal_client_get(&GetParams::new(deal)).await?;
    let bank = GetParams { select: Some(vec!["bankRequisiteId".into()]), ..GetParams::new(deal) };
    let seller = api.deal_company_get(&bank).await?;
    Ok((customer, seller))
}

async fn select_client(client: &Client, deal: Id, requisite: Id, bank: Id) -> Result<SelectedRequisites> {
    let fields = SelectionFields { bank_requisite_id: Some(bank), ..SelectionFields::new(requisite) };
    client.crm().selection().deal_client_set(deal, &fields).await
}

async fn clear_seller(client: &Client, deal: Id) -> Result<SelectedRequisites> {
    client.crm().selection().deal_company_set(deal, &SelectionFields::new(Id(0))).await
}
```

На REST v1 SDK возвращает `Error::V1Unsupported` до HTTP. Нулевой ID сделки, неизвестное поле в `select` или попытка выбрать счёт при нулевом `requisiteId` дают `Error::Params`. Если в ответе нет запрошенного ключа, ID равен нулю или записанная пара отличается от отправленной с учётом сброса, SDK возвращает `Error::Protocol`.

После HTTP 502 без кода API клиент повторяет только чтения в пределах настроенного числа попыток. Если исход записи неизвестен, сначала прочитайте текущую пару соответствующим методом `get`.

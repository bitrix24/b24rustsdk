# Товарные позиции CRM в REST v1

Включите Cargo feature `typed` и используйте `client.product_rows()` с клиентом REST v1 и правами `crm`. В официальной документации эти восемь методов отмечены как устаревшие. Они доступны в SDK для совместимости. На адресе REST 3.0 SDK возвращает `Error::V3Unsupported` до проверки параметров и до HTTP.

`Owner::new("D", Id(21))` указывает на сделку 21. В `ownerType` передавайте краткий код типа, например `L`, `D`, `Q`, `SI` или `T80` для смарт-процесса с `entityTypeId` 128. У каждой товарной позиции свой `id`. Отдельное поле `productId` связывает позицию с товаром каталога.

| Вызов | Метод и параметры JSON | Успешный результат |
| --- | --- | --- |
| `fields()` | [crm.item.productrow.fields](https://apidocs.bitrix24.ru/api-reference/crm/universal/product-rows/crm-item-productrow-fields.html) без параметров | `Fields` из `result.fields`, словарь описаний `Field` по коду |
| `get(id)` | [crm.item.productrow.get](https://apidocs.bitrix24.ru/api-reference/crm/universal/product-rows/crm-item-productrow-get.html) принимает `id` позиции | `ProductRow` из `result.productRow` |
| `list(&params)` | [crm.item.productrow.list](https://apidocs.bitrix24.ru/api-reference/crm/universal/product-rows/crm-item-productrow-list.html) требует `filter` с `=ownerType` и `=ownerId`, поддерживает `order` и `start` | `ListResult` с `product_rows` из `result.productRows` и внешними `next`, `total` |
| `add(&owner, &fields)` | [crm.item.productrow.add](https://apidocs.bitrix24.ru/api-reference/crm/universal/product-rows/crm-item-productrow-add.html) принимает `ownerType`, `ownerId` и значения позиции внутри `fields` | Созданная `ProductRow` из `result.productRow` |
| `update(id, &fields)` | [crm.item.productrow.update](https://apidocs.bitrix24.ru/api-reference/crm/universal/product-rows/crm-item-productrow-update.html) принимает `id` и `fields` | `Some(ProductRow)` из `result.productRow`. Для пустого `fields` сервер возвращает `result: null`, SDK возвращает `None` |
| `delete(id)` | [crm.item.productrow.delete](https://apidocs.bitrix24.ru/api-reference/crm/universal/product-rows/crm-item-productrow-delete.html) принимает `id` позиции | `()` только при явном `"result": null` |
| `set(&owner, &rows)` | [crm.item.productrow.set](https://apidocs.bitrix24.ru/api-reference/crm/universal/product-rows/crm-item-productrow-set.html) принимает `ownerType`, `ownerId` и массив `productRows` на верхнем уровне | Весь сохранённый набор `Vec<ProductRow>` из `result.productRows` |
| `get_available_for_payment(&owner)` | [crm.item.productrow.getAvailableForPayment](https://apidocs.bitrix24.ru/api-reference/crm/universal/product-rows/crm-item-productrow-get-available-for-payment.html) принимает `ownerType` и `ownerId` на верхнем уровне | `Vec<ProductRow>` из `result.productRows` без разбивки на страницы. В `quantity` остаётся количество, которое ещё можно включить в оплату |

## Чтение

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::product_rows::{ListParams, ListResult, Order, Owner, Sort};

async fn page(client: &Client, start: Option<i64>) -> Result<ListResult> {
    let mut query = ListParams::new(Owner::new("D", Id(21)));
    query.filter.insert(">id".into(), serde_json::json!(30));
    query.order = Order(vec![Sort::asc("sort"), Sort::desc("id")]);
    query.start = start;
    client.product_rows().list(&query).await
}
```

SDK добавляет условия по владельцу. В `filter` можно задать сравнения по `id` и `productId` с префиксами `=`, `!=`, `>`, `>=`, `<`, `<=` или без префикса. Массив ID принимает только `@id`. Портал может молча пропустить неподдерживаемое условие или сортировку. SDK проверяет ключи до отправки и сверяет полученные ID с точными условиями и списком `@id`. У метода нет параметра `select`.

Размер страницы составляет 50 записей. Для следующей страницы передайте смещение из `next`. Отсутствие `next` означает конец выборки. При `start: Some(-1)` портал пропускает подсчёт `total`. Пустой массив даёт пустой вектор, пропущенный счётчик даёт `None`, нулевой даёт `Some(0)`.

В ответах ID приходят числами и десятичными строками. SDK требует положительный `id` позиции. Для `get` и непустого `update` он сверяет ID с запрошенным. Если запрос задаёт владельца, SDK сверяет с ним `ownerType` и `ownerId` как внутри позиции, так и в самом объекте `result`. При `add` и `update` SDK сравнивает `productId`, если он указан и в запросе, и в ответе. Пропуск необязательного поля и JSON `null` дают `None`. В `ProductRow.raw` и `Field.raw` остаётся исходный JSON со всеми дополнительными полями. Не записывайте его в журнал. Методам записи передавайте `ProductRowFields`, чтобы отправлять только доступные для изменения поля.

## Цена, количество и налог

`Decimal` принимает JSON-число или строку с числом в том же формате. SDK сохраняет запись числа без преобразования в `f64` и отправляет его числом. Для точных значений задавайте десятичный текст сразу. Преобразование через `serde_json::Value` может округлить дробь.

```rust
use bitrix24::typed::product_rows::Decimal;

let price: Decimal = "123456789012345.678900".parse()?;
assert_eq!(price.as_str(), "123456789012345.678900");
assert_eq!(serde_json::to_string(&price)?, price.as_str());
# Ok::<(), Box<dyn std::error::Error>>(())
```

Для `add` и каждой строки `set` укажите `product_id` или `product_name`. Если отправлено только название, SDK отклоняет ответ с ненулевым `productId`. При частичном `update` отсутствие `product_id` сохраняет текущую привязку. Произвольная позиция может иметь только название, даже если в метаданных `productId` помечен обязательным. Задайте цену явно, иначе при создании CRM поставит ноль даже для товара из каталога. Тип скидки `1` означает сумму, `2` означает процент.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::product_rows::{Owner, ProductRow, ProductRowFields, YesNo};

async fn add_service(client: &Client) -> Result<ProductRow> {
    let fields = ProductRowFields {
        product_name: Some("Consulting".into()),
        price: Some("1500.00".parse()?),
        quantity: Some("0.75".parse()?),
        tax_rate: Some(Some("0".parse()?)),
        tax_included: Some(YesNo::No),
        ..Default::default()
    };
    client.product_rows().add(&Owner::new("D", Id(21)), &fields).await
}

async fn remove_tax(client: &Client, id: Id) -> Result<Option<ProductRow>> {
    client.product_rows().update(id, &ProductRowFields {
        tax_rate: Some(None),
        ..Default::default()
    }).await
}
```

При обновлении SDK отправляет только заданные поля. Для `tax_rate` значение `None` сохраняет текущую ставку, `Some(None)` снимает налог, `Some(Some("0".parse()?))` устанавливает нулевую ставку. Название ставки `tax_name` задаётся отдельно. Флаги `YesNo` передаются как `Y` и `N`.

## Полная замена и удаление

**`set` заменяет все позиции владельца. Вызов с `&[]` очищает весь набор.** Удаление позиции через `delete` или исключение из `set` затрагивает и её строки в оплатах. Чтобы добавить один товар, используйте `add`. Для изменения одной строки используйте `update`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::product_rows::{Owner, ProductRow, ProductRowFields, SetRow};

async fn replace_all(client: &Client, owner: &Owner) -> Result<Vec<ProductRow>> {
    let rows = [SetRow {
        id: Some(Id(31)),
        ..SetRow::new(ProductRowFields {
            product_id: Some(Id(7)),
            quantity: Some("2".parse()?),
            price: Some("99.90".parse()?),
            ..Default::default()
        })
    }];
    client.product_rows().set(owner, &rows).await
}
```

В `SetRow.id` можно передать ID существующей позиции. Если он принадлежит другому объекту или устарел, портал может создать новую позицию. Используйте ID из ответа. SDK проверяет весь набор перед HTTP, допускает несколько строк с одним товаром и проверяет число сохранённых строк и уникальность их ID.

Порядок строк в ответе `set` может измениться. Для позиций с сохранившимся `id` SDK сверяет товар по этой позиции. Для остальных учитывает, сколько раз каждый товар встречается в наборе. Если в ответе у строки нет `productId`, она может соответствовать одной запрошенной позиции. SDK возвращает строки в порядке ответа и не подставляет пропущенные значения из запроса.

Методы `set` и `get_available_for_payment` возвращают весь набор сразу. Любое значение `next`, включая ноль, или расхождение `total` с числом полученных позиций приводит к `Error::Protocol`. Отсутствие `total` допустимо.

## Ошибки и повторы

`fields`, `get`, `list` и `get_available_for_payment` используют `CallOptions::idempotent()`. После обрыва соединения или HTTP 502 без кода API клиент может повторить чтение. Для `add`, `update`, `delete` и `set` действует стандартная политика записи. При таком сбое повтор не выполняется. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах лимита попыток.

Противоречивый ответ, неподходящая структура результата или `null` после непустого обновления дают `Error::Protocol`. Запись могла выполниться. Перед ручным повтором проверьте состояние через `get` или `list`.

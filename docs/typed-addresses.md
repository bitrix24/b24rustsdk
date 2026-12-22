# Адреса реквизитов и лидов в REST v1

Включите Cargo feature `typed`. Вызовы `client.addresses()` используют REST v1 и скоуп `crm`. Типы находятся в `bitrix24::typed::addresses`. Битрикс24 помечает [группу методов адресов](https://apidocs.bitrix24.ru/api-reference/crm/requisites/addresses/index.html) и справочник типов как `DEPRECATED`. Клиент REST v3 возвращает `Error::V3Unsupported` до проверки параметров и отправки запроса.

| Вызов SDK | Метод и параметры | Что возвращает SDK |
| --- | --- | --- |
| `fields()` | [crm.address.fields](https://apidocs.bitrix24.ru/api-reference/crm/requisites/addresses/crm-address-fields.html) без параметров | `Fields` из `result` с описаниями по коду поля |
| `types()` | [crm.enum.addresstype](https://apidocs.bitrix24.ru/api-reference/crm/auxiliary/enum/crm-enum-address-type.html) без параметров | `Vec<AddressType>` из `result`, поле `ID` задаёт тип адреса |
| `list(&params)` | [crm.address.list](https://apidocs.bitrix24.ru/api-reference/crm/requisites/addresses/crm-address-list.html) принимает необязательные `select`, `filter`, `order`, `start` | `ListResult` с массивом `addresses` из `result` и внешними `next`, `total` |
| `add(key, &fields)` | [crm.address.add](https://apidocs.bitrix24.ru/api-reference/crm/requisites/addresses/crm-address-add.html) принимает ключ и данные в `fields` | `bool` из `result` |
| `update(key, &fields)` | [crm.address.update](https://apidocs.bitrix24.ru/api-reference/crm/requisites/addresses/crm-address-update.html) принимает ключ и данные в `fields` | `bool` из `result` |
| `delete(key)` | [crm.address.delete](https://apidocs.bitrix24.ru/api-reference/crm/requisites/addresses/crm-address-delete.html) принимает только ключ в `fields` | `bool` из `result` |

## Как найти адрес

У одного реквизита может быть по одному адресу каждого типа. `AddressKey` объединяет тип адреса `TYPE_ID`, тип владельца `ENTITY_TYPE_ID` и идентификатор владельца `ENTITY_ID`. Для реквизита используйте `REQUISITE` (8) и ID самого реквизита, для лида — `EntityTypeId::LEAD` (1) и ID лида. Получить один адрес можно через `list` с фильтром по трём полям.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::addresses::{Address, AddressKey, ListParams, REQUISITE};

async fn legal_address(client: &Client, requisite: Id) -> Result<Option<Address>> {
    let key = AddressKey::new(Id(6), REQUISITE, requisite);
    let page = client.addresses().list(&ListParams::for_key(key)?).await?;
    Ok(page.addresses.into_iter().find(|row| row.key() == Some(key)))
}
```

Чтобы найти адреса всех реквизитов компании или контакта, фильтруйте по `ANCHOR_TYPE_ID` и `ANCHOR_ID`. Битрикс24 заполняет эти поля сам. Для совместимости в фильтре и при добавлении можно указать контакт (3) или компанию (4) в `ENTITY_TYPE_ID`. Тогда фильтр применяется к основному владельцу, а при добавлении Битрикс24 выбирает или создаёт реквизит. Для изменения и удаления возьмите ключ сохранённой записи через `row.key()`.

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::addresses::{EntityTypeId, ListParams, ListResult, Order, Sort};
use serde_json::json;

async fn company(client: &Client, id: Id) -> Result<ListResult> {
    let params = ListParams {
        filter: Some([
            ("ANCHOR_TYPE_ID".into(), json!(EntityTypeId::COMPANY)),
            ("ANCHOR_ID".into(), json!(id)),
        ].into_iter().collect()),
        order: Order(vec![Sort::asc("ENTITY_ID"), Sort::asc("TYPE_ID")]),
        ..Default::default()
    };
    client.addresses().list(&params).await
}
```

Сервер может проигнорировать неизвестное поле фильтра. SDK отклоняет такие условия до отправки, включая опечатки после операторов вроде `@TYPE_ID`. Для `@` и `!@` передавайте массив.

Страница содержит до 50 записей. Для следующей страницы передайте `next` в `start` с проверкой преобразования `i64::try_from(next)`. В обычном режиме отсутствие `next` завершает обход. При `start: Some(-1)` сервер вернёт первую страницу без `total` и `next`, даже если совпадений больше 50. Пропущенный `total` даёт `None`, нулевой — `Some(0)`.

Пустой или пропущенный `select` запрашивает все поля. Для полной строки SDK требует все три части ключа, для проекции — только выбранные. SDK проверяет все полученные части ключа. Если ключ неполный, `row.key()` возвращает `None`. Пропуск и JSON `null` в необязательных полях дают `None`, пустая строка и ведущие нули индекса сохраняются. Значения ID приходят числами или десятичными строками. У адресов, типов и описаний полей `raw` хранит исходный JSON, включая неизвестные поля. Не записывайте его в журналы.

## Как записать адрес

Все операции записи передают ключ внутри `fields`. Например, для удаления юридического адреса реквизита 42 SDK отправит следующий объект.

```json
{"fields":{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42}}
```

```no_run
use bitrix24::{Client, Id, Result};
use bitrix24::typed::addresses::{AddressFields, AddressKey, REQUISITE};

async fn create(client: &Client, requisite: Id) -> Result<bool> {
    let key = AddressKey::new(Id(6), REQUISITE, requisite);
    let fields = AddressFields {
        address1: Some("Примерная улица, 1".into()),
        city: Some("Примерск".into()),
        postal_code: Some("001234".into()),
        ..Default::default()
    };
    client.addresses().add(key, &fields).await
}
```

Для создания заполните хотя бы одно из полей `ADDRESS_1`, `ADDRESS_2`, `CITY`, `POSTAL_CODE`, `REGION`, `PROVINCE`, `COUNTRY`. Можно пропустить сразу все семь и указать положительный `LOC_ADDR_ID` существующего адреса модуля Location с заполненными данными. Одного `COUNTRY_CODE` недостаточно. Битрикс24 сохраняет код страны, когда название в `COUNTRY` соответствует коду в справочнике. **Ответ `true` подтверждает выполнение запроса. Проверьте создание через `list`.**

**При частичном обновлении Битрикс24 очищает пропущенные текстовые поля CRM.** Получите полный адрес и передайте в `update` все значения, которые нужно сохранить. Для явной очистки поля, в том числе в Location, передайте пустую строку. Если все семь полей пропустить, значения могут восстановиться из связанного адреса Location.

SDK проверяет положительные ID и допустимый тип владельца. Для `update` укажите хотя бы одно изменяемое поле. В `extra` действуют те же правила. Передавайте коды полей в верхнем регистре и строки либо положительный ID для `LOC_ADDR_ID`. Явный `null` при записи адреса SDK отклоняет. При совпадении ключей типизированное значение имеет приоритет. Составной ключ, служебные поля, неизвестные коды и неверные значения в `extra` приводят к `Error::Params` до отправки.

### Длина полей адреса

Для `add` и `update` SDK применяет [ограничения CRM](https://apidocs.bitrix24.ru/api-reference/crm/field-length-limits.html) к значениям после объединения с `extra`. При совпадении кодов проверяется только типизированное значение.

| Поля | Максимум символов |
| --- | ---: |
| `ADDRESS_1`, `ADDRESS_2` | 1024 |
| `CITY`, `REGION`, `PROVINCE`, `COUNTRY` | 128 |
| `COUNTRY_CODE` | 100 |
| `POSTAL_CODE` | 16 |

SDK считает символы Unicode через `str::chars()`, включая пробелы. Например, 127 букв кириллицы и один символ 📍 укладываются в лимит `CITY`. Ещё один пробел приведёт к `Error::Params` до отправки запроса. SDK сохраняет строки целиком.

## Ошибки и повторы

`fields`, `types` и `list` используют `CallOptions::idempotent()`. При неоднозначном сбое, например HTTP 502 без кода API, клиент может повторить чтение. Для `add`, `update` и `delete` действуют обычные правила записи. Явный отказ `QUERY_LIMIT_EXCEEDED` допускает повтор в пределах лимита попыток. После обрыва связи или неоднозначного ответа проверьте состояние через `list` перед ручным повтором.

SDK сохраняет логическое `false` в ответе на запись. Отсутствие `result`, конфликт `result` с `error` и неверная форма результата приводят к `Error::Protocol`. Если API вернул пустой код ошибки, пояснение доступно в `ApiError.description`.

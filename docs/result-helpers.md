# Как прочитать вложенное значение из ответа

Методы `CallResult` работают с полем `result`. Те же функции в `bitrix24::lookup` принимают `&RawValue` и подходят для строки типизированного ответа, результата команды batch или уже найденного фрагмента. Дополнительные возможности Cargo включать не нужно.

## Путь по объектам и массивам

`Key` задаёт буквальное имя поля, `Index` — позицию в массиве с нуля. `Key("0")` и `Index(0)` различаются. Точки и косые черты внутри имени остаются частью ключа. Пустой путь возвращает исходное значение.

```rust
use bitrix24::lookup::{self, Kind, Segment::{Index, Key}};
use serde_json::value::RawValue;

let raw: &RawValue = serde_json::from_str(
    r#"{"items":[{"id":9007199254740993,"title":null}]}"#,
)?;
assert_eq!(lookup::kind(raw), Kind::Object);
let row = lookup::path(raw, &[Key("items"), Index(0)])?.unwrap();
assert_eq!(lookup::keys(row)?.unwrap(), ["id", "title"]);

let id = lookup::path(row, &[Key("id")])?.unwrap();
assert_eq!(id.get(), "9007199254740993");
let title = lookup::path(row, &[Key("title")])?;
assert_eq!(title.map(lookup::kind), Some(Kind::Null));
assert!(lookup::path(row, &[Key("missing")])?.is_none());
# Ok::<(), Box<dyn std::error::Error>>(())
```

Путь возвращает `Result<Option<&RawValue>, LookupError>`. При отсутствии ключа, выходе за границы массива или несовпадении типа контейнера вы получите `Ok(None)`. Для явного JSON `null` вернётся `Ok(Some(...))`. Ссылка заимствует часть исходного JSON. Сохраняются все цифры, запись экспоненты и экранирование строк.

Каждый вызов с `Index(i)` читает массив заново от начала до нужного элемента. Чтобы обойти все строки большого массива, разберите его один раз: `serde_json::from_str::<Vec<&RawValue>>(raw.get())` вернёт ссылки на все элементы за один проход.

`kind` различает `Null`, `Bool`, `Number`, `String`, `Array` и `Object`. Для объекта `keys` возвращает имена в лексикографическом порядке, для пустого объекта — пустой список, для остальных типов — `None`.

## Выбор режима поиска

| Метод | Как сравнивает имена |
| --- | --- |
| `path` | Точное совпадение после декодирования JSON |
| `path_ignore_ascii_case` | Игнорирует регистр букв ASCII |
| `path_fold` | Игнорирует регистр ASCII и символы `_`, как `UnwrapFold` в Go SDK |

В каждом объекте сначала проверяется точное имя. Если его нет и подходят несколько имён, поиск возвращает `LookupError::AmbiguousKey`. Дефисы, цифры и регистр букв за пределами ASCII всегда значимы.

```rust
use bitrix24::lookup::{self, LookupError, Segment::Key};
use serde_json::value::RawValue;

let raw: &RawValue = serde_json::from_str(
    r#"{"ID":1,"id":2,"ufTaskWebdavFiles":[3]}"#,
)?;
assert_eq!(lookup::path_fold(raw, &[Key("ID")])?.unwrap().get(), "1");
assert_eq!(lookup::path_fold(raw, &[Key("Id")]).unwrap_err(), LookupError::AmbiguousKey);
let files = lookup::path_fold(raw, &[Key("UF_TASK_WEBDAV_FILES")])?.unwrap();
assert_eq!(files.get(), "[3]");
# Ok::<(), Box<dyn std::error::Error>>(())
```

Повтор одного и того же ключа после декодирования, например `"id"` и `"\u0069d"`, даёт `LookupError::DuplicateKey`. Это касается любого ключа в объекте, который просматривает `keys` или шаг `Key`, даже если искали другое поле. Внутри конечного фрагмента и соседних веток поиск ключи не проверяет. Ошибка декодирования контейнера даёт `LookupError::InvalidContainer`.

## Пример с CallResult

```rust
use bitrix24::{CallResult, Id, Result};
use bitrix24::lookup::Segment::{Index, Key};

fn first_id(reply: &CallResult) -> Result<Option<Id>> {
    let Some(raw) = reply.path(&[Key("items"), Index(0), Key("id")])? else {
        return Ok(None);
    };
    let id = serde_json::from_str(raw.get())
        .map_err(|_| bitrix24::Error::Protocol("expected an ID"))?;
    Ok(Some(id))
}
```

Оператор `?` преобразует `LookupError` в `bitrix24::Error::Protocol`. Для отдельной обработки неоднозначности перехватите ошибку до преобразования. Прежние `decode`, `unwrap_key` и `is_empty` сохраняют своё поведение. Для проверки дубликатов используйте `path`.

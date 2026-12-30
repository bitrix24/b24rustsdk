# How to read a nested value from a response

The `CallResult` methods work with the `result` field. The same functions in `bitrix24::lookup` take `&RawValue` and are suitable for a row of a typed response, the result of a batch command or a fragment you have already found. You do not need to enable additional Cargo features.

## Path through objects and arrays

`Key` sets a literal field name, `Index` sets a zero-based position in an array. `Key("0")` and `Index(0)` are different. Dots and slashes inside a name remain part of the key. An empty path returns the original value.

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

A path returns `Result<Option<&RawValue>, LookupError>`. If the key is missing, the index is out of bounds or the container type does not match, you get `Ok(None)`. An explicit JSON `null` returns `Ok(Some(...))`. The reference borrows part of the original JSON. All digits, exponent notation and string escaping are preserved.

Each call with `Index(i)` reads the array again from the start to the required element. To go through all rows of a large array, parse it once: `serde_json::from_str::<Vec<&RawValue>>(raw.get())` returns references to all elements in one pass.

`kind` distinguishes `Null`, `Bool`, `Number`, `String`, `Array` and `Object`. For an object, `keys` returns the names in lexicographic order, for an empty object an empty list, and for other types `None`.

## Choose a lookup mode

| Method | How it compares names |
| --- | --- |
| `path` | Exact match after JSON decoding |
| `path_ignore_ascii_case` | Ignores the case of ASCII letters |
| `path_fold` | Ignores ASCII case and `_` characters, like `UnwrapFold` in the Go SDK |

In each object, the exact name is checked first. If it is missing and several names match, the lookup returns `LookupError::AmbiguousKey`. Hyphens, digits and the case of non-ASCII letters are always significant.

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

Repeating the same key after decoding, for example `"id"` and `"\u0069d"`, gives `LookupError::DuplicateKey`. This applies to any key in an object examined by `keys` or a `Key` step, even if you were looking for another field. The lookup does not check keys inside the final fragment or in neighboring branches. A container decoding error gives `LookupError::InvalidContainer`.

## Example with CallResult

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

The `?` operator converts `LookupError` to `bitrix24::Error::Protocol`. To handle ambiguity separately, catch the error before the conversion. The earlier `decode`, `unwrap_key` and `is_empty` keep their behavior. To check for duplicates, use `path`.

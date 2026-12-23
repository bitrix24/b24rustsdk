use crate::{ApiError, Error, Result, ValidationError};
use serde::{de::DeserializeOwned, Deserializer};
use serde_json::{value::RawValue, Value};
use std::{borrow::Cow, collections::HashMap, fmt};

pub mod lookup;

/// The response envelope of one call.
#[derive(Clone)]
pub struct CallResult {
    /// The `result` member, undecoded.
    pub result: Box<RawValue>,
    /// Offset of the following page; `None` when the list is exhausted.
    /// `Some(0)` is never an end marker — only absence is.
    pub next: Option<u64>,
    /// Number of matching rows, or `None` if omitted or unknown (`im.recent.list`).
    pub total: Option<u64>,
    /// The `time` block (including `operating`, the resource-intensity cost).
    pub time: Option<Box<RawValue>>,
    method: String,
    // A batch can confirm individual writes even when its outer cursor is bad.
    metadata_error: Option<&'static str>,
}

impl CallResult {
    pub(crate) fn validate_metadata(self) -> Result<Self> {
        match self.metadata_error {
            Some(reason) => Err(Error::Protocol(reason)),
            None => Ok(self),
        }
    }

    /// Decode `result` into `T`.
    pub fn decode<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_str(self.result.get()).map_err(|source| Error::Decode {
            method: self.method.clone(),
            source: source.into(),
        })
    }
}

impl std::fmt::Debug for CallResult {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CallResult")
            .field("method", &self.method)
            .field("next", &self.next)
            .field("total", &self.total)
            .finish_non_exhaustive()
    }
}

pub(crate) fn decode(
    method: &str,
    status: u16,
    bytes: &[u8],
    retry_after: Option<u64>,
) -> Result<CallResult> {
    let success = (200..300).contains(&status);
    if success && bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') {
        return Err(Error::Protocol("expected a REST envelope object"));
    }
    let fields = match parse_object(bytes, &mut None) {
        Ok(fields) => fields,
        // A gateway error need not have a JSON body.
        Err(_) if !success => Section::new(),
        Err(source) => {
            return Err(Error::Decode {
                method: method.into(),
                source: source.into(),
            })
        }
    };
    let field = |key: &str| fields.get(key).copied().flatten();
    let duplicate = |key: &str| fields.get(key).is_some_and(Option::is_none);
    if ["result", "error", "error_description"]
        .into_iter()
        .any(duplicate)
    {
        return Err(Error::Protocol("duplicate REST envelope field"));
    }
    let result = field("result");
    let error = field("error");
    let description = field("error_description").filter(|raw| raw.get() != "null");
    let rejected = error.is_some() || description.is_some();
    if result.is_some() && rejected {
        // Even a limiter or expired-token code cannot prove rejection here.
        return Err(Error::Protocol("conflicting REST result and error"));
    }
    let duplicate_time = duplicate("time");
    if !success || rejected {
        // Ambiguous rejections cannot authorize a replay.
        if duplicate("next") || duplicate("total") || duplicate_time {
            return Err(Error::Protocol("duplicate REST metadata"));
        }
        // Validate the description before trusting a retryable code in either shape.
        let description = description
            .map(|raw| serde_json::from_str(raw.get()))
            .transpose()
            .map_err(|source| Error::Decode {
                method: method.into(),
                source: source.into(),
            })?;
        let mut api = ApiError {
            http_status: status,
            retry_after,
            raw_body: String::from_utf8_lossy(bytes).into_owned(),
            ..Default::default()
        };
        if let Some(raw) = error {
            fill_error(raw, description, &mut api)?;
        }
        return Err(api.into());
    }

    // A repeated key has no unambiguous value, but the batch may still
    // contain confirmed writes.
    let mut metadata_error = duplicate_time.then_some("duplicate time");
    let mut number = |key: &str, reason| {
        let value = fields.get(key)?.and_then(raw_u64);
        if value.is_none() {
            metadata_error.get_or_insert(reason);
        }
        value
    };
    let response = CallResult {
        result: result.ok_or(Error::Protocol("missing result"))?.to_owned(),
        next: number("next", "invalid next"),
        total: if field("total").is_some_and(|raw| unknown_total(method, raw)) {
            None
        } else {
            number("total", "invalid total")
        },
        time: field("time")
            .filter(|raw| raw.get() != "null")
            .map(ToOwned::to_owned),
        method: method.into(),
        metadata_error,
    };
    if method == "batch" {
        Ok(response)
    } else {
        response.validate_metadata()
    }
}

// BI Connector returns method failures as ordinary REST v1 results, even
// inside a batch. Never treat these codes as gateway rejections.
pub(crate) fn biconnector_error(method: &str, result: &RawValue) -> Option<ApiError> {
    let (module, rest) = method.split_once('.')?;
    if !module.eq_ignore_ascii_case("biconnector") {
        return None;
    }
    let (entity, action) = rest.strip_suffix(".json").unwrap_or(rest).split_once('.')?;
    let tables = entity.eq_ignore_ascii_case("dataset") || entity.eq_ignore_ascii_case("table");
    if !(tables
        || entity.eq_ignore_ascii_case("connector")
        || entity.eq_ignore_ascii_case("source"))
    {
        return None;
    }
    let standard = ["add", "get", "list", "update", "delete", "fields"]
        .iter()
        .any(|name| action.eq_ignore_ascii_case(name));
    if !(standard || tables && action.eq_ignore_ascii_case("fields.update")) {
        return None;
    }
    let error = member(result, "error")?;
    // BI may return an integer code, including zero, even on HTTP 200.
    let code = match serde_json::from_str(member(error, "error")?.get()).ok()? {
        Value::String(code) => code,
        Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
        _ => return None,
    };
    // Some BI failures supply only a description, others only a code.
    let description = member(error, "error_description")
        .and_then(|raw| serde_json::from_str::<String>(raw.get()).ok())
        .unwrap_or_default();
    if code.is_empty() && description.is_empty() {
        return None;
    }
    Some(ApiError {
        code,
        description,
        ..Default::default()
    })
}

// The chat API uses -1 when it has not counted the matching conversations.
// Only the total has this sentinel. Offsets and other methods stay unsigned.
pub(crate) fn unknown_total(method: &str, raw: &RawValue) -> bool {
    raw.get() == "-1"
        && method
            .strip_suffix(".json")
            .unwrap_or(method)
            .eq_ignore_ascii_case("im.recent.list")
}

/// Metadata numbers arrive as JSON integers or decimal strings.
pub(crate) fn raw_u64(raw: &RawValue) -> Option<u64> {
    serde_json::from_str::<crate::Id>(raw.get())
        .ok()
        .map(crate::Id::get)
}

// V1 uses flat codes. V3 may return either an object or a flat gateway error.
fn fill_error(raw: &RawValue, description: Option<Value>, e: &mut ApiError) -> Result<()> {
    let text = raw.get().trim();
    if text.starts_with('{') {
        // Reading a repeated code through Value would silently select the last
        // value and could turn a refused retry into a duplicate write.
        let mut issue = None;
        let fields = object(raw, &mut issue).ok_or(Error::Protocol("invalid error object"))?;
        if fields.get("code").is_some_and(Option::is_none) {
            return Err(Error::Protocol("duplicate REST error code"));
        }
        if let Ok(v3) = serde_json::from_str::<Value>(text) {
            // A malformed optional detail must not change the retry policy.
            let string = |v: &Value| v.as_str().unwrap_or_default().to_owned();
            e.code = string(&v3["code"]);
            e.description = string(&v3["message"]);
            if let Some(details) = v3["validation"].as_array() {
                e.validation = details
                    .iter()
                    .filter(|v| v.is_object())
                    .map(|v| ValidationError {
                        // Booking reports its numeric error identifier here.
                        field: match &v["field"] {
                            Value::Number(n) if n.is_i64() || n.is_u64() => n.to_string(),
                            field => string(field),
                        },
                        message: string(&v["message"]),
                    })
                    .collect();
            }
        }
    } else {
        e.code = if text == "0" {
            // crm.requisite.list can report access denial as a numeric zero.
            "0".into()
        } else if let Ok(code) = serde_json::from_str::<String>(text) {
            code
        } else {
            return Ok(());
        };
        e.description = match description {
            Some(Value::String(s)) => s,
            Some(v) => v.to_string(),
            None => String::new(),
        };
    }
    Ok(())
}

/// Remove a single-key wrapper: `{"task": {...}}` → `{...}`. Keys compare exactly.
pub fn unwrap_key(raw: &RawValue, key: &str) -> Option<Box<RawValue>> {
    // A repeated key keeps its last value, as a map insert would.
    let mut last = None;
    visit_fields(raw.get().as_bytes(), |name, value| {
        if name == key {
            last = Some(value);
        }
    })
    .ok()?;
    last.map(ToOwned::to_owned)
}

/// An empty field arrives as `null`, `""`, `false`, `[]` or `{}` depending on
/// the method. Numeric `0` is not empty.
pub fn is_empty(raw: &RawValue) -> bool {
    // A RawValue holds valid JSON, so the bytes decide without decoding:
    // only `""` decodes to an empty string, and a container is empty when
    // it holds nothing but whitespace.
    let text = raw.get().trim_ascii();
    match text.as_bytes() {
        [b'[' | b'{', inner @ .., _] => inner.trim_ascii().is_empty(),
        _ => matches!(text, "null" | "false" | "\"\""),
    }
}

// A present None marks a duplicate key. Taking the last value in a JSON
// object could attribute the wrong record ID to a successful write.
// Keys borrow from the input unless they contain escapes.
pub(crate) type Section<'a> = HashMap<Cow<'a, str>, Option<&'a RawValue>>;

struct Fields<F>(F);

impl<'de, F: FnMut(Cow<'de, str>, &'de RawValue)> serde::de::Visitor<'de> for Fields<F> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a response object")
    }

    fn visit_map<M: serde::de::MapAccess<'de>>(mut self, mut map: M) -> Result<(), M::Error> {
        while let Some(key) = map.next_key_seed(Key)? {
            let value = map.next_value()?;
            (self.0)(key, value);
        }
        Ok(())
    }
}

// Decodes an object key, borrowing it when it has no escapes.
pub(crate) struct Key;

impl<'de> serde::de::DeserializeSeed<'de> for Key {
    type Value = Cow<'de, str>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        deserializer.deserialize_str(self)
    }
}

impl<'de> serde::de::Visitor<'de> for Key {
    type Value = Cow<'de, str>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string key")
    }

    fn visit_borrowed_str<E>(self, key: &'de str) -> Result<Self::Value, E> {
        Ok(Cow::Borrowed(key))
    }

    fn visit_str<E>(self, key: &str) -> Result<Self::Value, E> {
        Ok(Cow::Owned(key.to_owned()))
    }

    fn visit_string<E>(self, key: String) -> Result<Self::Value, E> {
        Ok(Cow::Owned(key))
    }
}

pub(crate) fn visit_fields<'a>(
    bytes: &'a [u8],
    visit: impl FnMut(Cow<'a, str>, &'a RawValue),
) -> serde_json::Result<()> {
    let mut decoder = serde_json::Deserializer::from_slice(bytes);
    decoder.deserialize_map(Fields(visit))?;
    decoder.end()
}

fn parse_object<'a>(
    bytes: &'a [u8],
    issue: &mut Option<&'static str>,
) -> serde_json::Result<Section<'a>> {
    let mut fields = Section::new();
    visit_fields(bytes, |key, value| {
        fields
            .entry(key)
            .and_modify(|slot| {
                issue.get_or_insert("duplicate response key");
                *slot = None;
            })
            .or_insert(Some(value));
    })?;
    Ok(fields)
}

/// The value of `key` when `raw` is an object holding it exactly once.
/// Invalid JSON, other shapes, a missing key and a repeated key give `None`.
pub(crate) fn member<'a>(raw: &'a RawValue, key: &str) -> Option<&'a RawValue> {
    let mut found = None;
    let mut repeated = false;
    visit_fields(raw.get().as_bytes(), |name, value| {
        if name == key {
            repeated |= found.replace(value).is_some();
        }
    })
    .ok()?;
    found.filter(|_| !repeated)
}

pub(crate) fn object<'a>(
    raw: &'a RawValue,
    issue: &mut Option<&'static str>,
) -> Option<Section<'a>> {
    parse_object(raw.get().as_bytes(), issue).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_empty_matches_a_decoded_value() {
        let decoded = |text: &str| match serde_json::from_str::<Value>(text) {
            Ok(Value::Null) | Ok(Value::Bool(false)) => true,
            Ok(Value::String(s)) => s.is_empty(),
            Ok(Value::Array(a)) => a.is_empty(),
            Ok(Value::Object(o)) => o.is_empty(),
            _ => false,
        };
        let cases = [
            "null",
            "false",
            "true",
            "0",
            "-0",
            "0.0",
            "1e999",
            r#""""#,
            r#"" ""#,
            r#""\u0000""#,
            "[]",
            "[ ]",
            "[\n\t\r ]",
            "{}",
            "{ \n}",
            "[0]",
            "[[]]",
            "[null]",
            r#"{"a":1}"#,
            r#"{"":null}"#,
            " null ",
            " [ ] ",
            "\n{}\n",
            " \"\" ",
        ];
        for text in cases {
            let raw = RawValue::from_string(text.to_owned()).unwrap();
            assert_eq!(is_empty(&raw), decoded(raw.get()), "{text:?}");
        }
        let deep = format!("{}{}", "[".repeat(200), "]".repeat(200));
        let raw = RawValue::from_string(deep).unwrap();
        assert!(!is_empty(&raw));
    }

    #[test]
    fn unwrap_key_keeps_the_last_repeat_and_needs_an_object() {
        let raw = |text: &str| RawValue::from_string(text.to_owned()).unwrap();
        let wrapped = raw(r#"{"a":{"x":1},"b":[2],"a":[3]}"#);
        assert_eq!(unwrap_key(&wrapped, "a").unwrap().get(), "[3]");
        assert_eq!(unwrap_key(&wrapped, "b").unwrap().get(), "[2]");
        assert!(unwrap_key(&wrapped, "c").is_none());
        assert!(unwrap_key(&raw(r#"[{"a":1}]"#), "a").is_none());
        assert!(unwrap_key(&raw(r#""a""#), "a").is_none());
    }
}

//! PHP bracket notation — `fields[PHONE][0][VALUE]=112233` — for the `cmd`
//! strings of a batch, which the server runs through `parse_str()`.
//!
//! Rules carried over from the Go SDK, each learned on a live portal:
//! - bool is `1`/`0`, never `true`/`false` (PHP reads the string "false" as true);
//! - null is `k=`, not dropped (dropping turns "clear this field" into a no-op);
//! - floats are never in exponent form (`1e+06` reaches PHP as a string);
//! - a key segment with a literal `[` or `]` cannot be represented, because
//!   `parse_str` decodes the key before splitting it — refuse, don't guess;
//! - an empty object or array emits nothing: a query string cannot spell one.

use std::io::Write as _;

use serde_json::{Map, Number, Value};

use crate::error::{Error, Result};

const MAX_DEPTH: usize = 64;

/// Append the query for `m` to `out`, which may already hold other bytes.
/// Check string values before escaping so markers are inspected exactly once,
/// even in arrays and nested fields.
///
/// The output is ASCII made of form-urlencoded text, `[`, `]`, `=` and `&`,
/// so it never contains a byte that JSON string escaping would change.
pub(crate) fn encode_into(
    out: &mut Vec<u8>,
    m: &Map<String, Value>,
    check: impl Fn(&str) -> Result<()>,
) -> Result<()> {
    let start = out.len();
    // One prefix buffer for the whole walk: each level appends its segment
    // and truncates back afterwards.
    let mut prefix = Vec::new();
    for (k, v) in m {
        prefix.clear();
        segment(&mut prefix, k)?;
        value(out, start, &mut prefix, v, 1, &check)?;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) fn encode(m: &Map<String, Value>, check: impl Fn(&str) -> Result<()>) -> Result<String> {
    let mut out = Vec::new();
    encode_into(&mut out, m, check)?;
    Ok(String::from_utf8(out).expect("ASCII"))
}

fn escape(out: &mut Vec<u8>, s: &str) {
    for chunk in url::form_urlencoded::byte_serialize(s.as_bytes()) {
        out.extend_from_slice(chunk.as_bytes());
    }
}

fn segment(out: &mut Vec<u8>, k: &str) -> Result<()> {
    if k.is_empty() || k.contains(['[', ']', '\0']) {
        return Err(Error::Params("invalid PHP query key segment".into()));
    }
    escape(out, k);
    Ok(())
}

fn value(
    out: &mut Vec<u8>,
    start: usize,
    prefix: &mut Vec<u8>,
    v: &Value,
    depth: usize,
    check: &impl Fn(&str) -> Result<()>,
) -> Result<()> {
    if depth > MAX_DEPTH {
        return Err(Error::Params(format!(
            "PHP query nests over {MAX_DEPTH} levels"
        )));
    }
    match v {
        Value::Null => {
            pair(out, start, prefix);
        }
        Value::Bool(b) => pair(out, start, prefix).push(if *b { b'1' } else { b'0' }),
        Value::Number(n) => number(pair(out, start, prefix), n),
        Value::String(s) => {
            check(s)?;
            escape(pair(out, start, prefix), s);
        }
        Value::Array(a) => {
            let len = prefix.len();
            for (i, x) in a.iter().enumerate() {
                write!(prefix, "[{i}]").expect("write to Vec");
                value(out, start, prefix, x, depth + 1, check)?;
                prefix.truncate(len);
            }
        }
        Value::Object(m) => {
            let len = prefix.len();
            for (k, x) in m {
                prefix.push(b'[');
                segment(prefix, k)?;
                prefix.push(b']');
                value(out, start, prefix, x, depth + 1, check)?;
                prefix.truncate(len);
            }
        }
    }
    Ok(())
}

// Display of i64, u64 and f64 yields only digits, '.' and '-', which
// form-urlencoding leaves unchanged, so the text is written unescaped.
// Rust's Display for f64 never uses exponent notation.
fn number(out: &mut Vec<u8>, n: &Number) {
    let written = if let Some(i) = n.as_i64() {
        write!(out, "{i}")
    } else if let Some(u) = n.as_u64() {
        write!(out, "{u}")
    } else {
        write!(out, "{}", n.as_f64().unwrap_or_default())
    };
    written.expect("write to Vec");
}

/// Write `prefix=` (after a separator) and return `out` for the value.
fn pair<'a>(out: &'a mut Vec<u8>, start: usize, prefix: &[u8]) -> &'a mut Vec<u8> {
    if out.len() != start {
        out.push(b'&');
    }
    out.extend_from_slice(prefix);
    out.push(b'=');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn enc(v: Value) -> Result<String> {
        encode(v.as_object().unwrap(), |_| Ok(()))
    }

    #[test]
    fn nested_lists_and_scalars() {
        let q = enc(json!({
            "fields": {"PHONE": [{"VALUE": "+7 900", "VALUE_TYPE": "WORK"}], "OPENED": true, "X": null},
            "select": ["ID", "TITLE"],
            "price": 1000000.5,
        }))
        .unwrap();
        assert_eq!(
            q,
            "fields[PHONE][0][VALUE]=%2B7+900&fields[PHONE][0][VALUE_TYPE]=WORK&fields[OPENED]=1&fields[X]=\
             &select[0]=ID&select[1]=TITLE&price=1000000.5"
        );
    }

    #[test]
    fn large_float_has_no_exponent() {
        assert_eq!(enc(json!({"a": 1e21})).unwrap(), "a=1000000000000000000000");
    }

    #[test]
    fn filter_operator_keys_are_escaped() {
        assert_eq!(
            enc(json!({"filter": {">ID": 5}})).unwrap(),
            "filter[%3EID]=5"
        );
    }

    #[test]
    fn bracket_in_key_is_refused() {
        assert!(enc(json!({"a]b": 1})).is_err());
    }

    #[test]
    fn placeholder_in_value_survives_escaping() {
        assert_eq!(
            enc(json!({"id": "$result[c][ID]"})).unwrap(),
            "id=%24result%5Bc%5D%5BID%5D"
        );
    }

    #[test]
    fn empty_containers_emit_nothing() {
        assert_eq!(enc(json!({"a": {}, "b": [], "c": 1})).unwrap(), "c=1");
    }
}

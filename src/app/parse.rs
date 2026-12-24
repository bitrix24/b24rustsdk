use super::{verify::valid_domain, AppError, Result, MAX_BODY_BYTES};
use crate::Id;
use serde::{de::DeserializeOwned, Deserialize, Deserializer};
use serde_json::{Map, Value};
use url::form_urlencoded;

/// Unverified identity and credentials read from a callback body. Only
/// the page domain may also originate in the query string.
#[derive(Default, Deserialize)]
#[serde(default)]
#[non_exhaustive]
pub struct AppAuth {
    /// Access token (AUTH_ID on a page).
    #[serde(alias = "AUTH_ID")]
    pub access_token: String,
    /// Refresh token (REFRESH_ID on a page), when supplied.
    #[serde(alias = "REFRESH_ID")]
    pub refresh_token: String,
    /// Per-installation event token.
    #[serde(alias = "APPLICATION_TOKEN")]
    pub application_token: String,
    /// Claimed application, if included. The expected ID comes from configuration.
    #[serde(alias = "CLIENT_ID", deserialize_with = "scalar")]
    pub client_id: String,
    /// Claimed portal identifier.
    #[serde(alias = "MEMBER_ID", deserialize_with = "scalar")]
    pub member_id: String,
    /// Claimed portal host, optionally with a port.
    #[serde(alias = "DOMAIN")]
    pub domain: String,
    /// Claimed portal REST endpoint.
    #[serde(alias = "CLIENT_ENDPOINT")]
    pub client_endpoint: String,
    /// Region hint only. Never used as an HTTP destination.
    #[serde(alias = "SERVER_ENDPOINT")]
    pub server_endpoint: String,
    /// Claimed user ID, when supplied.
    #[serde(alias = "USER_ID")]
    pub user_id: Option<Id>,
    /// Claimed grant lifetime in seconds.
    #[serde(alias = "AUTH_EXPIRES", deserialize_with = "scalar")]
    pub expires_in: String,
    /// Claimed expiry timestamp.
    #[serde(deserialize_with = "scalar")]
    pub expires: String,
    /// Claimed scopes.
    #[serde(alias = "APPLICATION_SCOPE")]
    pub scope: String,
    /// Claimed installation status.
    #[serde(alias = "STATUS")]
    pub status: String,
}

/// An unverified page request. Check it with [super::Verifier::verify_page].
#[derive(Deserialize)]
#[non_exhaustive]
pub struct AppRequest {
    /// Page identity and credentials.
    #[serde(flatten)]
    pub auth: AppAuth,
    /// Protocol hint, never used to select the transport.
    #[serde(default, rename = "PROTOCOL", deserialize_with = "scalar")]
    pub protocol: String,
    /// Language requested by the page.
    #[serde(default, rename = "LANG")]
    pub lang: String,
    /// Page session identifier.
    #[serde(default, rename = "APP_SID")]
    pub app_sid: String,
    /// Page placement.
    #[serde(default, rename = "PLACEMENT")]
    pub placement: String,
    /// Placement-specific details, usually a JSON string.
    #[serde(default, rename = "PLACEMENT_OPTIONS")]
    pub placement_options: Value,
}

impl AppRequest {
    /// Parse the raw query string and POST body. Nonempty body fields have
    /// priority. Credentials are never taken from the query string.
    pub fn parse(query: &str, content_type: &str, body: &[u8]) -> Result<Self> {
        let mut page: Self = parse_body(content_type, body)?;
        for (key, value) in form_urlencoded::parse(query.trim_start_matches('?').as_bytes()) {
            let slot = match key.as_ref() {
                "DOMAIN" => &mut page.auth.domain,
                "PROTOCOL" => &mut page.protocol,
                "LANG" => &mut page.lang,
                "APP_SID" => &mut page.app_sid,
                _ => continue,
            };
            if slot.is_empty() {
                *slot = value.into_owned();
            }
        }
        if !valid_domain(&page.auth.domain) || page.auth.access_token.trim().is_empty() {
            return Err(AppError::Invalid("page domain or access token"));
        }
        Ok(page)
    }
}

/// Which checks apply to a callback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EventKind {
    /// Initial installation or reinstallation.
    Install,
    /// A new authorization context for an existing installation.
    Update,
    /// Removal authenticated with the saved event token.
    Uninstall,
    /// An ordinary event authenticated with the saved event token.
    Other,
}

/// An unverified callback. Check it with [super::Verifier::verify_event].
#[derive(Deserialize)]
#[non_exhaustive]
pub struct AppEvent {
    /// Name supplied by the sender.
    pub event: String,
    /// Claimed installation and credentials.
    #[serde(deserialize_with = "auth_object")]
    pub auth: AppAuth,
    /// Event-specific payload. Form leaves are strings, dense numeric keys
    /// become arrays and sparse keys remain object members.
    #[serde(default)]
    pub data: Value,
    /// Event timestamp.
    #[serde(default, deserialize_with = "scalar")]
    pub ts: String,
    /// Handler registration ID when present.
    #[serde(default, deserialize_with = "scalar")]
    pub event_handler_id: String,
}

impl AppEvent {
    /// Parse an event entirely from the body. Query parameters are not inputs.
    pub fn parse(content_type: &str, body: &[u8]) -> Result<Self> {
        let event: Self = parse_body(content_type, body)?;
        event.validate_name()?;
        Ok(event)
    }

    pub(super) fn validate_name(&self) -> Result<()> {
        if self.event.is_empty()
            || self.event.contains(char::is_whitespace)
            || self.event.contains(char::is_control)
        {
            return Err(AppError::Invalid("event name"));
        }
        Ok(())
    }

    /// Classify lifecycle names independently of ASCII case.
    pub fn kind(&self) -> EventKind {
        if self.event.eq_ignore_ascii_case("ONAPPINSTALL") {
            EventKind::Install
        } else if self.event.eq_ignore_ascii_case("ONAPPUPDATE") {
            EventKind::Update
        } else if self.event.eq_ignore_ascii_case("ONAPPUNINSTALL") {
            EventKind::Uninstall
        } else {
            EventKind::Other
        }
    }
}

// Serde structs also accept positional sequences. Credentials must be named.
fn auth_object<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<AppAuth, D::Error> {
    struct AuthObject;
    impl<'de> serde::de::Visitor<'de> for AuthObject {
        type Value = AppAuth;

        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("an auth object")
        }

        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            map: M,
        ) -> std::result::Result<AppAuth, M::Error> {
            AppAuth::deserialize(serde::de::value::MapAccessDeserializer::new(map))
        }
    }
    d.deserialize_map(AuthObject)
}

// A string, or a non-negative integer as its decimal text. Reads the value
// directly instead of buffering it for an untagged enum. Every other JSON
// shape is consumed and then fails with the error the untagged
// `Scalar { Text, Number(u64) }` gave, raised after the value as before so
// JSON positions match; syntax errors pass through unchanged.
pub(super) fn scalar<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<String, D::Error> {
    use serde::de::{Error, IgnoredAny, MapAccess, SeqAccess};
    use std::cell::Cell;
    struct Scalar<'a>(&'a Cell<bool>);
    impl Scalar<'_> {
        fn mismatch<E: Error>(&self) -> E {
            self.0.set(true);
            E::custom("not a scalar")
        }
    }
    impl<'de> serde::de::Visitor<'de> for Scalar<'_> {
        type Value = String;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a string or a non-negative integer")
        }
        fn visit_str<E: Error>(self, v: &str) -> std::result::Result<String, E> {
            Ok(v.to_owned())
        }
        fn visit_string<E: Error>(self, v: String) -> std::result::Result<String, E> {
            Ok(v)
        }
        fn visit_u64<E: Error>(self, v: u64) -> std::result::Result<String, E> {
            Ok(v.to_string())
        }
        fn visit_i64<E: Error>(self, v: i64) -> std::result::Result<String, E> {
            u64::try_from(v)
                .map(|v| v.to_string())
                .map_err(|_| self.mismatch())
        }
        fn visit_f64<E: Error>(self, _: f64) -> std::result::Result<String, E> {
            Err(self.mismatch())
        }
        fn visit_bool<E: Error>(self, _: bool) -> std::result::Result<String, E> {
            Err(self.mismatch())
        }
        fn visit_unit<E: Error>(self) -> std::result::Result<String, E> {
            Err(self.mismatch())
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<String, A::Error> {
            while seq.next_element::<IgnoredAny>()?.is_some() {}
            Err(self.mismatch())
        }
        fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<String, A::Error> {
            while map.next_entry::<IgnoredAny, IgnoredAny>()?.is_some() {}
            Err(self.mismatch())
        }
    }
    let mismatch = Cell::new(false);
    d.deserialize_any(Scalar(&mismatch)).map_err(|error| {
        if mismatch.get() {
            Error::custom("data did not match any variant of untagged enum Scalar")
        } else {
            error
        }
    })
}

fn parse_body<T: DeserializeOwned>(content_type: &str, body: &[u8]) -> Result<T> {
    if body.len() > MAX_BODY_BYTES {
        return Err(AppError::TooLarge);
    }
    let media = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    let parsed = if media == "application/json" || media.ends_with("+json") {
        if body.iter().find(|b| !b.is_ascii_whitespace()) != Some(&b'{') {
            return Err(AppError::Invalid("expected a JSON object"));
        }
        serde_json::from_slice(body)
    } else if media == "application/x-www-form-urlencoded" {
        serde_json::from_value(form(body)?)
    } else {
        return Err(AppError::ContentType);
    };
    parsed.map_err(|_| AppError::Invalid("request body"))
}

fn form(body: &[u8]) -> Result<Value> {
    let mut root = Value::Object(Map::new());
    for (key, value) in form_urlencoded::parse(body) {
        if key.contains(['\0', '\u{fffd}']) || value.contains('\u{fffd}') {
            return Err(AppError::Invalid("form encoding"));
        }
        // Validate the whole key before touching the tree, then walk the
        // same segments again: `a[b][]` is `a`, `b`, ``.
        let mut fields = key.split('[');
        let first = fields.next().unwrap_or_default();
        if first.is_empty() || first.contains(']') {
            return Err(AppError::Invalid("form key"));
        }
        for (depth, field) in (1..).zip(fields) {
            let field = field
                .strip_suffix(']')
                .ok_or(AppError::Invalid("form key"))?;
            if field.contains(']') || depth >= 64 {
                return Err(AppError::Invalid("form key"));
            }
        }
        // The first segment has no `]`; every later one ends with it.
        let path = key
            .split('[')
            .map(|field| field.strip_suffix(']').unwrap_or(field));
        let mut node = &mut root;
        for field in path {
            if field.is_empty() {
                if node.is_null() {
                    *node = Value::Array(Vec::new());
                }
                let array = node.as_array_mut().ok_or(AppError::Invalid("form shape"))?;
                array.push(Value::Null);
                node = array.last_mut().expect("just appended");
            } else {
                if node.is_null() {
                    *node = Value::Object(Map::new());
                }
                let map = node
                    .as_object_mut()
                    .ok_or(AppError::Invalid("form shape"))?;
                // Copy the segment only for a new member.
                node = if map.contains_key(field) {
                    map.get_mut(field).expect("present")
                } else {
                    map.entry(field).or_insert(Value::Null)
                };
            }
        }
        if !node.is_null() {
            return Err(AppError::Invalid("duplicate or conflicting form key"));
        }
        *node = Value::String(value.into_owned());
    }
    if let Some(data) = root.get_mut("data") {
        normalize_lists(data);
    }
    Ok(root)
}

// Convert only contiguous 0..len keys. An arbitrary numeric key must never
// determine the size of an allocation. Form nesting is bounded above.
fn normalize_lists(value: &mut Value) {
    match value {
        Value::Array(values) => values.iter_mut().for_each(normalize_lists),
        Value::Object(fields) => {
            fields.values_mut().for_each(normalize_lists);
            // Keys are unique, so n canonical indices below n are exactly 0..n.
            let len = fields.len();
            if len > 0 && fields.keys().all(|key| index(key).is_some_and(|i| i < len)) {
                let mut slots = vec![Value::Null; len];
                for (key, item) in std::mem::take(fields) {
                    slots[index(&key).expect("dense keys")] = item;
                }
                *value = Value::Array(slots);
            }
        }
        _ => {}
    }
}

// A key spelled exactly as `usize::to_string` would: digits, no leading zero.
fn index(key: &str) -> Option<usize> {
    let canonical =
        key == "0" || (!key.starts_with('0') && key.bytes().all(|b| b.is_ascii_digit()));
    canonical.then(|| key.parse().ok()).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn index_accepts_only_what_to_string_produces() {
        for i in [0usize, 1, 9, 10, 4521, usize::MAX] {
            assert_eq!(index(&i.to_string()), Some(i));
        }
        for key in [
            "",
            "00",
            "01",
            "+1",
            "-1",
            " 1",
            "1 ",
            "1e2",
            "a",
            "18446744073709551616",
        ] {
            assert_eq!(index(key), None, "{key:?}");
        }
    }

    #[test]
    fn scalar_matches_the_untagged_enum_it_replaced() {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Scalar {
            Text(String),
            Number(u64),
        }
        #[derive(Deserialize)]
        struct Old {
            #[serde(rename = "v")]
            _v: Scalar,
        }
        #[derive(Deserialize)]
        struct New {
            #[serde(rename = "v", deserialize_with = "scalar")]
            _v: String,
        }
        let old = |s: Scalar| match s {
            Scalar::Text(s) => s,
            Scalar::Number(n) => n.to_string(),
        };
        for v in [
            r#""a\u00e9""#,
            r#""""#,
            "0",
            "18446744073709551615",
            "18446744073709551616",
            "-1",
            "1.5",
            "1e3",
            "true",
            "null",
            "[]",
            "{}",
            r#"{"a":1}"#,
            r#"[{"a":[1, "x"]}, null]"#,
            r#"{"a":{"b":2}, "c": [] }"#,
            r#"{"a":}"#,
            "[1,",
        ] {
            let text = format!(r#"{{"v":{v}}}"#);
            let expected = serde_json::from_str::<Old>(&text);
            let actual = serde_json::from_str::<New>(&text);
            match (expected, actual) {
                (Ok(_), Ok(_)) => {}
                (Err(e), Err(a)) => assert_eq!(e.to_string(), a.to_string(), "{v}"),
                _ => panic!("outcome differs for {v}"),
            }
            let value = serde_json::from_str::<Value>(v).ok();
            if let Some(value) = value {
                let expected = Scalar::deserialize(&value)
                    .map(old)
                    .map_err(|e| e.to_string());
                let actual = scalar(&value).map_err(|e| e.to_string());
                assert_eq!(expected, actual, "{v}");
            }
        }
    }

    #[test]
    fn only_dense_zero_based_objects_become_arrays() {
        let mut value = json!({
            "dense": {"1": "b", "0": "a", "2": {"0": "x"}},
            "gap": {"0": "a", "2": "c"},
            "padded": {"0": "a", "01": "b"},
            "named": {"0": "a", "x": "b"},
            "empty": {}
        });
        normalize_lists(&mut value);
        assert_eq!(
            value,
            json!({
                "dense": ["a", "b", ["x"]],
                "gap": {"0": "a", "2": "c"},
                "padded": {"0": "a", "01": "b"},
                "named": {"0": "a", "x": "b"},
                "empty": {}
            })
        );
    }
}

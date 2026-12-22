use crate::{Error, Result};
use serde::Serialize;

/// Keep serialized map order, including ordered REST v3 sorts and batch commands.
pub(crate) fn object_bytes<P: Serialize + ?Sized>(params: &P) -> Result<Vec<u8>> {
    let body = serde_json::to_vec(params)
        .map_err(|_| Error::Params("cannot serialize parameters".into()))?;
    match body.as_slice() {
        b"null" => Ok(b"{}".to_vec()),
        [b'{', .., b'}'] => Ok(body),
        _ => Err(Error::Params("expected a JSON object".into())),
    }
}

pub(crate) enum Body {
    Json(Vec<u8>),
    /// A REST v3 batch: a JSON array root. It cannot carry `auth`, so an
    /// OAuth token travels in the `Authorization: Bearer` header instead.
    BatchV3(Vec<u8>),
    #[cfg(feature = "multipart")]
    Form(crate::multipart::Upload),
}

/// Reject caller-supplied OAuth credentials and report whether inserting
/// the session field requires a comma. Inspect only top-level keys.
pub(crate) fn validate_oauth_json(body: &[u8]) -> Result<bool> {
    let keys: TopLevelKeys =
        serde_json::from_slice(body).map_err(|_| Error::Params("expected a JSON object".into()))?;
    if keys.auth {
        return Err(Error::Params("auth is managed by the OAuth session".into()));
    }
    Ok(keys.any)
}

/// What [validate_oauth_json] needs from the top-level keys, read without
/// copying them. Values are skipped; the whole document is still parsed.
#[derive(Default)]
struct TopLevelKeys {
    any: bool,
    auth: bool,
}

impl<'de> serde::Deserialize<'de> for TopLevelKeys {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_map(TopLevelKeys::default())
    }
}

impl<'de> serde::de::Visitor<'de> for TopLevelKeys {
    type Value = Self;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a JSON object")
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(mut self, mut map: A) -> Result<Self, A::Error> {
        while let Some(IsAuth(auth)) = map.next_key()? {
            map.next_value::<serde::de::IgnoredAny>()?;
            self.any = true;
            self.auth |= auth;
        }
        Ok(self)
    }
}

/// A key reduced to whether it names `auth` in any letter case.
struct IsAuth(bool);

impl<'de> serde::Deserialize<'de> for IsAuth {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Name;
        impl serde::de::Visitor<'_> for Name {
            type Value = IsAuth;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a key")
            }
            fn visit_str<E>(self, key: &str) -> Result<IsAuth, E> {
                Ok(IsAuth(key.eq_ignore_ascii_case("auth")))
            }
        }
        deserializer.deserialize_str(Name)
    }
}

/// Preserve cmd and sort key order across OAuth rotation. Only the envelope
/// is inspected; nested values stay serialized exactly as prepared.
/// `has_fields` is the result of [validate_oauth_json] for this body.
pub(crate) fn authorized(body: &[u8], token: &str, has_fields: bool) -> Result<Vec<u8>> {
    // Prefix, quotes and comma; an escaped token may still grow the buffer.
    let mut bytes = Vec::with_capacity(body.len() + token.len() + 11);
    bytes.extend_from_slice(br#"{"auth":"#);
    serde_json::to_writer(&mut bytes, token)
        .map_err(|_| Error::Params("cannot encode auth".into()))?;
    if has_fields {
        bytes.push(b',');
    }
    bytes.extend_from_slice(&body[1..]);
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The check before it read keys into a map; keep its answers.
    fn reference(body: &[u8]) -> Result<bool> {
        let object: std::collections::HashMap<String, serde::de::IgnoredAny> =
            serde_json::from_slice(body)
                .map_err(|_| Error::Params("expected a JSON object".into()))?;
        if object.keys().any(|name| name.eq_ignore_ascii_case("auth")) {
            return Err(Error::Params("auth is managed by the OAuth session".into()));
        }
        Ok(!object.is_empty())
    }

    #[test]
    fn oauth_check_matches_a_full_key_map() {
        let bodies: &[&[u8]] = &[
            b"{}",
            b" { } ",
            br#"{"id":1}"#,
            br#"{"a":{"auth":1},"b":[{"auth":2}]}"#,
            br#"{"auth":"x"}"#,
            br#"{"id":1,"AuTh":null}"#,
            br#"{"auth":1}"#,
            br#"{"a\"b":1,"a":2,"a":3}"#,
            br#"{"auth":1"#,
            br#"{"auth":1,}"#,
            br#"{"id":1} x"#,
            br#"[{"id":1}]"#,
            b"null",
            b"\"auth\"",
            b"",
        ];
        for body in bodies {
            let ours = validate_oauth_json(body).map_err(|e| e.to_string());
            let theirs = reference(body).map_err(|e| e.to_string());
            assert_eq!(ours, theirs, "{}", String::from_utf8_lossy(body));
        }
    }

    #[test]
    fn authorized_splices_the_token_first() {
        assert_eq!(authorized(b"{}", "t", false).unwrap(), br#"{"auth":"t"}"#);
        assert_eq!(
            authorized(br#"{"id":1}"#, "a\"b", true).unwrap(),
            br#"{"auth":"a\"b","id":1}"#
        );
    }
}

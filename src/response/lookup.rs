//! Inspect a borrowed JSON result without converting it to a JSON value tree.
//!
//! These functions also work on batch results and the `raw` field of typed rows.
//! A lookup examines only the containers traversed by the path. It does not
//! validate keys inside the returned value or inside unvisited branches.

use super::{object, CallResult, Section};
use serde::de::{Deserializer, SeqAccess, Visitor};
use serde_json::value::RawValue;
use std::{borrow::Cow, cell::Cell, fmt};

/// The six JSON shapes. A [`RawValue`] already contains a JSON value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// JSON null, distinct from a missing key.
    Null,
    /// Either boolean literal.
    Bool,
    /// An integer, decimal or exponent, regardless of precision.
    Number,
    /// A quoted string, including a quoted number.
    String,
    /// An ordered sequence.
    Array,
    /// A collection of named members.
    Object,
}

/// One path step. Keys are literal strings, so `Key("0")` and `Index(0)` differ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Segment<'a> {
    /// A decoded object key, including any dots, slashes or underscores.
    Key(&'a str),
    /// A zero-based array position.
    Index(usize),
}

/// A lookup failure. Diagnostics never include field names or response values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum LookupError {
    /// A traversed object repeats a key after JSON string decoding.
    DuplicateKey,
    /// Multiple keys match a non-exact spelling and none matches exactly.
    AmbiguousKey,
    /// A container or its keys could not be decoded.
    InvalidContainer,
}

impl LookupError {
    fn message(self) -> &'static str {
        match self {
            Self::DuplicateKey => "duplicate JSON key",
            Self::AmbiguousKey => "ambiguous JSON key",
            Self::InvalidContainer => "invalid JSON container",
        }
    }
}

impl fmt::Display for LookupError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for LookupError {}

impl From<LookupError> for crate::Error {
    fn from(error: LookupError) -> Self {
        Self::Protocol(error.message())
    }
}

/// Classify a raw JSON value by its first token, without parsing numbers.
pub fn kind(raw: &RawValue) -> Kind {
    match raw.get().trim_ascii_start().as_bytes()[0] {
        b'{' => Kind::Object,
        b'[' => Kind::Array,
        b'"' => Kind::String,
        b'n' => Kind::Null,
        b't' | b'f' => Kind::Bool,
        _ => Kind::Number,
    }
}

fn members(raw: &RawValue) -> Result<Section<'_>, LookupError> {
    let mut issue = None;
    let fields = object(raw, &mut issue).ok_or(LookupError::InvalidContainer)?;
    if issue.is_some() {
        return Err(LookupError::DuplicateKey);
    }
    Ok(fields)
}

/// Return decoded keys in lexicographic order. An empty object has an empty
/// key list. Other shapes return `None`. Repeated keys are an error.
pub fn keys(raw: &RawValue) -> Result<Option<Vec<String>>, LookupError> {
    if kind(raw) != Kind::Object {
        return Ok(None);
    }
    let mut keys: Vec<_> = members(raw)?.into_keys().map(Cow::into_owned).collect();
    keys.sort_unstable();
    Ok(Some(keys))
}

/// Whether any top-level key satisfies `matches`, or `None` for a non-object.
/// Fails like [keys] on repeated keys, without copying or sorting them.
#[cfg(feature = "typed")]
pub(crate) fn any_key(
    raw: &RawValue,
    matches: impl Fn(&str) -> bool,
) -> Result<Option<bool>, LookupError> {
    if kind(raw) != Kind::Object {
        return Ok(None);
    }
    Ok(Some(members(raw)?.keys().any(|key| matches(key))))
}

/// Follow exact object keys and zero-based indices. An empty path returns
/// the input. Missing keys, wrong container shapes and out-of-bounds indices
/// return `None`. A present JSON null returns `Some` with [`Kind::Null`].
/// Any duplicate key in a traversed object causes [`LookupError::DuplicateKey`].
pub fn path<'a>(
    raw: &'a RawValue,
    steps: &[Segment<'_>],
) -> Result<Option<&'a RawValue>, LookupError> {
    walk(raw, steps, None)
}

/// Like [`path`], with an ASCII case-insensitive fallback at each key.
/// Exact spelling wins. Multiple fallback matches cause [`LookupError::AmbiguousKey`].
/// Underscores and non-ASCII characters remain significant.
pub fn path_ignore_ascii_case<'a>(
    raw: &'a RawValue,
    steps: &[Segment<'_>],
) -> Result<Option<&'a RawValue>, LookupError> {
    walk(raw, steps, Some(str::eq_ignore_ascii_case))
}

/// Like [`path_ignore_ascii_case`], also ignoring underscores as in the Go SDK's
/// `UnwrapFold`. For example, `UF_TASK_WEBDAV_FILES` matches `ufTaskWebdavFiles`.
/// Exact spelling still wins. Digits and hyphens remain significant.
pub fn path_fold<'a>(
    raw: &'a RawValue,
    steps: &[Segment<'_>],
) -> Result<Option<&'a RawValue>, LookupError> {
    walk(raw, steps, Some(|a, b| folded(a).eq(folded(b))))
}

fn folded(key: &str) -> impl Iterator<Item = u8> + '_ {
    key.bytes()
        .filter(|&b| b != b'_')
        .map(|b| b.to_ascii_lowercase())
}

fn walk<'a>(
    mut raw: &'a RawValue,
    steps: &[Segment<'_>],
    fallback: Option<fn(&str, &str) -> bool>,
) -> Result<Option<&'a RawValue>, LookupError> {
    for step in steps {
        let next = match (kind(raw), *step) {
            (Kind::Object, Segment::Key(key)) => {
                let fields = members(raw)?;
                if let Some(value) = fields.get(key) {
                    *value
                } else if let Some(matches) = fallback {
                    let mut candidates = fields.into_iter().filter(|(name, _)| matches(name, key));
                    let first = candidates.next();
                    if candidates.next().is_some() {
                        return Err(LookupError::AmbiguousKey);
                    }
                    first.and_then(|(_, value)| value)
                } else {
                    None
                }
            }
            (Kind::Array, Segment::Index(index)) => {
                let found = Cell::new(None);
                match serde_json::Deserializer::from_str(raw.get()).deserialize_seq(Element {
                    index,
                    found: &found,
                }) {
                    Ok(()) => None,
                    // Element stops the scan with an error once it has the item.
                    Err(_) if found.get().is_some() => found.get(),
                    Err(_) => return Err(LookupError::InvalidContainer),
                }
            }
            _ => None,
        };
        let Some(value) = next else { return Ok(None) };
        raw = value;
    }
    Ok(Some(raw))
}

// Consume the sequence up to the requested item without allocating a vector
// or decoding numbers. A RawValue is valid JSON, so the unread tail cannot
// hold an error; the scan stops early by returning an error once the item is
// stored in `found`.
struct Element<'f, 'de> {
    index: usize,
    found: &'f Cell<Option<&'de RawValue>>,
}

impl<'de> Visitor<'de> for Element<'_, 'de> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a JSON array")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut index = 0;
        while let Some(item) = seq.next_element::<&'de RawValue>()? {
            if index == self.index {
                self.found.set(Some(item));
                return Err(serde::de::Error::custom("found"));
            }
            index += 1;
        }
        Ok(())
    }
}

impl CallResult {
    /// Classify the undecoded `result` member. See [`kind`].
    pub fn kind(&self) -> Kind {
        kind(&self.result)
    }

    /// List sorted top-level keys, or `None` for a non-object. See [`keys`].
    pub fn keys(&self) -> Result<Option<Vec<String>>, LookupError> {
        keys(&self.result)
    }

    /// Borrow a nested value using exact keys and array indices. See [`path`].
    pub fn path(&self, steps: &[Segment<'_>]) -> Result<Option<&RawValue>, LookupError> {
        path(&self.result, steps)
    }

    /// Prefer exact keys, then ignore ASCII case. See [`path_ignore_ascii_case`].
    pub fn path_ignore_ascii_case(
        &self,
        steps: &[Segment<'_>],
    ) -> Result<Option<&RawValue>, LookupError> {
        path_ignore_ascii_case(&self.result, steps)
    }

    /// Prefer exact keys, then ignore ASCII case and underscores. See [`path_fold`].
    pub fn path_fold(&self, steps: &[Segment<'_>]) -> Result<Option<&RawValue>, LookupError> {
        path_fold(&self.result, steps)
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/result-helpers.md")]
struct ResultHelpersGuide;

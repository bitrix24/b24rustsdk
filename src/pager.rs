use crate::response::{member, Key};
use std::collections::VecDeque;
use std::fmt;
use std::time::Duration;

use serde::de::{DeserializeOwned, DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::value::RawValue;
use serde_json::{json, Map, Value};

use crate::client::{CallOptions, Client};
use crate::error::{Error, Result};
use crate::request::object_bytes;

// Keep input entries in wire order until the pager has claimed its keys.
// A JSON map would discard repeated keys and could reorder nested sort objects.
#[derive(Default)]
struct Fields(Vec<(String, Box<RawValue>)>);

impl<'de> Deserialize<'de> for Fields {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries;

        impl<'de> Visitor<'de> for Entries {
            type Value = Fields;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a parameter object")
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Fields, A::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Fields(entries))
            }
        }

        deserializer.deserialize_map(Entries)
    }
}

impl Serialize for Fields {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_map(self.0.iter().map(|(key, value)| (key, value)))
    }
}

impl Fields {
    fn from_params<P: Serialize + ?Sized>(params: &P) -> Result<Self> {
        serde_json::from_slice(&object_bytes(params)?)
            .map_err(|_| Error::Params("expected a parameter object".into()))
    }

    // Only the top-level names owned by this walk are case-insensitive.
    fn take<T: DeserializeOwned>(&mut self, name: &str) -> Result<Option<T>> {
        let mut matches = self
            .0
            .iter()
            .enumerate()
            .filter(|(_, (key, _))| key.eq_ignore_ascii_case(name));
        let Some((index, _)) = matches.next() else {
            return Ok(None);
        };
        if matches.next().is_some() {
            return Err(Error::Params(format!("duplicate pager parameter: {name}")));
        }
        let (_, raw) = self.0.remove(index);
        serde_json::from_str(raw.get())
            .map(Some)
            .map_err(|_| Error::Params(format!("invalid pager parameter: {name}")))
    }
}

#[derive(Serialize)]
struct PageParams {
    #[serde(flatten)]
    other: Fields,
    #[serde(flatten)]
    cursor: Cursor,
    #[serde(skip_serializing_if = "Option::is_none")]
    order: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    filter: Option<ScanFilter>,
}

#[derive(Default, Serialize)]
struct ScanFilter {
    #[serde(flatten)]
    conditions: Fields,
    #[serde(flatten)]
    boundary: Map<String, Value>,
}

#[derive(Clone, Copy, Debug)]
enum Direction {
    Asc,
    Desc,
}

/// Settings for a REST v1 scan over a unique numeric ID.
///
/// The default matches `crm.deal.list` in ascending order. Use `id_field`
/// for the name in the response and `id_key` for the name accepted by
/// both `order` and `filter`. Include the response ID in any explicit `select`.
#[derive(Clone, Debug)]
pub struct ScanOptions {
    direction: Direction,
    id_field: String,
    id_key: String,
    row_path: Option<Vec<String>>,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            direction: Direction::Asc,
            id_field: "ID".into(),
            id_key: "ID".into(),
            row_path: None,
        }
    }
}

impl ScanOptions {
    /// Read from the smallest ID to the largest using an exclusive lower bound.
    pub fn asc() -> Self {
        Self::default()
    }

    /// Read from the largest ID to the smallest using an exclusive upper bound.
    pub fn desc() -> Self {
        Self {
            direction: Direction::Desc,
            ..Self::default()
        }
    }

    /// Choose the case-sensitive ID field in each returned row.
    pub fn id_field(mut self, name: impl Into<String>) -> Self {
        self.id_field = name.into();
        self
    }

    /// Choose the key used to sort and filter records in the request.
    pub fn id_key(mut self, key: impl Into<String>) -> Self {
        self.id_key = key.into();
        self
    }

    /// Follow these object keys inside `result` to find the row array.
    pub fn row_path(mut self, path: &[&str]) -> Self {
        self.row_path = Some(path.iter().map(|s| (*s).to_owned()).collect());
        self
    }

    fn configure(&self, mut other: Fields) -> Result<PageParams> {
        if self.id_field.trim().is_empty() || self.id_key.trim().is_empty() {
            return Err(Error::Params("scan requires an ID field and key".into()));
        }
        if let Some(start) = other.take::<Value>("start")? {
            if start != -1 && start != "-1" {
                return Err(Error::Params("scan requires start=-1".into()));
            }
        }
        let (order, operator) = match self.direction {
            Direction::Asc => ("ASC", ">"),
            Direction::Desc => ("DESC", "<"),
        };
        if let Some(Fields(given)) = other.take("order")? {
            if given.len() > 1
                || given.iter().any(|(key, value)| {
                    !key.eq_ignore_ascii_case(&self.id_key)
                        || !serde_json::from_str::<String>(value.get())
                            .is_ok_and(|s| s.eq_ignore_ascii_case(order))
                })
            {
                return Err(Error::Params(
                    "order conflicts with scan direction or key".into(),
                ));
            }
        }
        let bound = format!("{operator}{}", self.id_key);
        let filter = other.take::<Fields>("filter")?;
        if let Some(Fields(conditions)) = &filter {
            let inclusive = format!("{operator}={}", self.id_key);
            if conditions.iter().any(|(key, _)| {
                key.eq_ignore_ascii_case(&bound) || key.eq_ignore_ascii_case(&inclusive)
            }) {
                return Err(Error::Params(
                    "filter already sets the scan boundary".into(),
                ));
            }
        }
        Ok(PageParams {
            other,
            cursor: Cursor::Scan {
                direction: self.direction,
                id_field: self.id_field.clone(),
                bound,
                last: None,
            },
            order: Some(json!({(self.id_key.as_str()): order})),
            filter: filter.map(|conditions| ScanFilter {
                conditions,
                boundary: Map::new(),
            }),
        })
    }
}

enum Cursor {
    Offset {
        name: String,
        start: u64,
    },
    Scan {
        direction: Direction,
        id_field: String,
        bound: String,
        last: Option<u64>,
    },
}

// Serialize the validated cursor directly, without converting the other
// parameters to a JSON map or keeping a second copy of the offset.
impl Serialize for Cursor {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Offset { name, start } => serializer.collect_map([(name, start)]),
            Self::Scan { .. } => serializer.collect_map([("start", -1)]),
        }
    }
}

/// Walks a REST v1 list using offsets or a strictly ordered ID.
///
/// `next_page` and `take` share a buffer. A failed page leaves the cursor
/// and all previously fetched rows available for another attempt.
///
/// ```no_run
/// # async fn f(client: bitrix24::Client) -> bitrix24::Result<()> {
/// let mut p = client.pages("crm.deal.list", &serde_json::json!({"select": ["ID"]}))?;
/// while let Some(rows) = p.next_page().await? {
///     for row in rows { /* ... */ }
/// }
/// # Ok(()) }
/// ```
pub struct Pager {
    client: Client,
    method: String,
    params: PageParams,
    row_path: Option<Vec<String>>,
    done: bool,
    total: Option<u64>,
    pending: VecDeque<Box<RawValue>>,
}

impl fmt::Debug for Pager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pager")
            .field("method", &self.method)
            .field("done", &self.done)
            .field("total", &self.total)
            .field("buffered", &self.pending.len())
            .finish_non_exhaustive()
    }
}

impl Client {
    /// Walk a REST v1 list from its non-negative `start` offset (default zero).
    /// The top-level `start` name is case-insensitive and must be unique.
    /// Each response must advance `next` or omit it to finish the walk.
    pub fn pages<P: Serialize + ?Sized>(&self, method: &str, params: &P) -> Result<Pager> {
        self.pages_with_cursor(method, params, "start")
    }

    /// Like [Self::pages], using a named offset parameter such as `OFFSET`.
    ///
    /// Use an ASCII identifier other than `auth`, `filter`, `order`, `sort`
    /// or `select` (case-insensitive). The initial offset is read
    /// from that key (case-insensitive, at most once) and defaults to zero.
    /// Each request uses the exact spelling supplied here. Do not also pass
    /// `start` or `auth` when using a custom cursor.
    pub fn pages_with_cursor<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        name: &str,
    ) -> Result<Pager> {
        if self.is_v3() {
            return Err(Error::V3Unsupported("pages"));
        }
        if name.is_empty()
            || name.as_bytes()[0].is_ascii_digit()
            || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
            || ["auth", "filter", "order", "sort", "select"]
                .iter()
                .any(|key| name.eq_ignore_ascii_case(key))
        {
            return Err(Error::Params("invalid offset cursor name".into()));
        }
        let mut other = Fields::from_params(params)?;
        if !name.eq_ignore_ascii_case("start")
            && other.0.iter().any(|(key, _)| {
                key.eq_ignore_ascii_case("start") || key.eq_ignore_ascii_case("auth")
            })
        {
            return Err(Error::Params(
                "custom cursor conflicts with start or auth".into(),
            ));
        }
        let start = match other.take::<Value>(name)? {
            Some(value) => unsigned(&value)
                .ok_or_else(|| Error::Params("offset must be a non-negative integer".into()))?,
            None => 0,
        };
        let params = PageParams {
            other,
            cursor: Cursor::Offset {
                name: name.to_owned(),
                start,
            },
            order: None,
            filter: None,
        };
        Ok(Pager::new(self, method, params, None))
    }

    /// Walk a REST v1 list by unique numeric ID with `start=-1`.
    ///
    /// The first request has no cursor boundary. Each subsequent request
    /// excludes the last ID seen. A short page does not end the scan. Only
    /// an empty page without a continuation does. Concurrent edits may
    /// change the set of rows.
    ///
    /// The scan reserves the sort order and its exclusive filter bound
    /// (`>ID` for ascending scans, `<ID` for descending scans). A conflicting
    /// order or bound fails before the first request. Top-level `filter`, `order`
    /// and `start` are case-insensitive and each must appear at most once.
    ///
    /// ```no_run
    /// # async fn export(client: &bitrix24::Client) -> bitrix24::Result<()> {
    /// use bitrix24::ScanOptions;
    /// let params = serde_json::json!({"select": ["ID", "TITLE"]});
    /// let mut scan = client.scan("crm.deal.list", &params, ScanOptions::desc())?;
    /// let newest = scan.take(10).await?;
    /// # Ok(()) }
    /// ```
    pub fn scan<P: Serialize + ?Sized>(
        &self,
        method: &str,
        params: &P,
        options: ScanOptions,
    ) -> Result<Pager> {
        if self.is_v3() {
            return Err(Error::V3Unsupported("scan"));
        }
        let params = options.configure(Fields::from_params(params)?)?;
        Ok(Pager::new(self, method, params, options.row_path))
    }
}

impl Pager {
    fn new(
        client: &Client,
        method: &str,
        params: PageParams,
        row_path: Option<Vec<String>>,
    ) -> Self {
        Self {
            client: client.clone(),
            method: method.to_owned(),
            params,
            row_path,
            done: false,
            total: None,
            pending: VecDeque::new(),
        }
    }

    /// Override [Client::with_call_timeout] for each subsequent page fetch.
    /// Keeps the current cursor and any rows already buffered by [Self::take].
    #[must_use]
    pub fn with_page_timeout(mut self, timeout: Duration) -> Self {
        self.client = self.client.with_call_timeout(timeout);
        self
    }

    /// Pin where the rows live inside `result`. By default the walk descends
    /// through single-key objects such as `{"tasks": [...]}` until an array.
    pub fn row_path(mut self, path: &[&str]) -> Self {
        self.row_path = Some(path.iter().map(|s| (*s).to_owned()).collect());
        self
    }

    /// The last `total` reported by a successfully validated page.
    pub fn total(&self) -> Option<u64> {
        self.total
    }

    /// True once the end has been confirmed and no buffered rows remain.
    pub fn is_exhausted(&self) -> bool {
        self.done && self.pending.is_empty()
    }

    /// Return buffered rows first, then fetch one page per call until `None`.
    pub async fn next_page(&mut self) -> Result<Option<Vec<Box<RawValue>>>> {
        if self.pending.is_empty() && !self.done {
            self.fetch().await?;
        }
        Ok((!self.pending.is_empty()).then(|| self.take_buffered(usize::MAX)))
    }

    /// Take up to `n` rows without reading ahead. Zero never contacts the portal.
    /// A failed fetch leaves all accumulated rows buffered for the next call.
    pub async fn take(&mut self, n: usize) -> Result<Vec<Box<RawValue>>> {
        self.take_with_page_limit(n, usize::MAX).await
    }

    /// Take up to `n` rows, fetching at most `max_pages` new pages per call.
    /// A zero budget reads only buffered rows. Retries and OAuth refreshes
    /// share the same page timeout and do not count as additional pages.
    /// A short result may mean the budget ran out. Check [Self::is_exhausted].
    /// On error, all previously fetched rows are still buffered.
    pub async fn take_with_page_limit(
        &mut self,
        n: usize,
        max_pages: usize,
    ) -> Result<Vec<Box<RawValue>>> {
        for _ in 0..max_pages {
            if self.pending.len() >= n || self.done {
                break;
            }
            self.fetch().await?;
        }
        Ok(self.take_buffered(n))
    }

    // Hand over the whole buffer without copying when all of it is wanted.
    fn take_buffered(&mut self, n: usize) -> Vec<Box<RawValue>> {
        if n >= self.pending.len() {
            Vec::from(std::mem::take(&mut self.pending))
        } else {
            self.pending.drain(..n).collect()
        }
    }

    async fn fetch(&mut self) -> Result<()> {
        if let Cursor::Scan {
            bound,
            last: Some(id),
            ..
        } = &self.params.cursor
        {
            // The constructor checked the filter shape and reserved this key.
            let filter = self.params.filter.get_or_insert_with(ScanFilter::default);
            filter.boundary.insert(bound.clone(), Value::from(*id));
        }
        let res = self
            .client
            .call_opts(&self.method, &self.params, CallOptions::idempotent())
            .await?;
        let rows =
            find_rows(&res.result, self.row_path.as_deref()).ok_or_else(|| Error::NoRows {
                method: self.method.clone(),
            })?;

        // Validate the entire page before committing any part of it.
        if let Some(next) = res.next.filter(|_| rows.is_empty()) {
            return Err(Error::CursorStalled {
                method: self.method.clone(),
                next,
            });
        }
        match &mut self.params.cursor {
            Cursor::Offset { start, .. } => match res.next {
                Some(next) if next <= *start => {
                    return Err(Error::CursorStalled {
                        method: self.method.clone(),
                        next,
                    });
                }
                Some(next) => *start = next,
                None => self.done = true,
            },
            Cursor::Scan {
                direction,
                id_field,
                last,
                ..
            } => {
                let mut previous = *last;
                for row in &rows {
                    let id = row_id(row, id_field)
                        .ok_or(Error::Protocol("scan row requires an unsigned integer ID"))?;
                    if previous.is_some_and(|prev| match direction {
                        Direction::Asc => id <= prev,
                        Direction::Desc => id >= prev,
                    }) {
                        return Err(Error::Protocol("scan IDs are not strictly ordered"));
                    }
                    previous = Some(id);
                }
                *last = previous;
                self.done = rows.is_empty();
            }
        }
        self.total = res.total.or(self.total);
        if self.pending.is_empty() {
            // Adopt the page's own buffer; next_page can then return it as is.
            self.pending = rows.into();
        } else {
            self.pending.extend(rows);
        }
        Ok(())
    }
}

fn unsigned(value: &Value) -> Option<u64> {
    match value {
        Value::String(s) if s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
        _ => value.as_u64(),
    }
}

fn row_id(row: &RawValue, field: &str) -> Option<u64> {
    let value = serde_json::from_str(member(row, field)?.get()).ok()?;
    unsigned(&value)
}

fn find_rows(result: &RawValue, path: Option<&[String]>) -> Option<Vec<Box<RawValue>>> {
    // One pass over the page: descend and collect the rows as raw slices,
    // which preserves the original JSON, including large integers.
    let seed = match path {
        Some(path) => Rows::Path(path),
        None => Rows::Wrapped(3),
    };
    let mut decoder = serde_json::Deserializer::from_str(result.get());
    let rows = seed.deserialize(&mut decoder).ok()?;
    decoder.end().ok()?;
    Some(rows)
}

// Where the row array is expected. Any other shape, a missing key or a
// repeated key fails the whole parse, which find_rows reports as no rows.
#[derive(Clone, Copy)]
enum Rows<'p> {
    // Up to this many objects with exactly one member each around the array.
    Wrapped(usize),
    // These object keys in order, each present exactly once, then the array.
    Path(&'p [String]),
}

impl<'de> DeserializeSeed<'de> for Rows<'_> {
    type Value = Vec<Box<RawValue>>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        match self {
            Self::Wrapped(0) | Self::Path([]) => deserializer.deserialize_seq(self),
            Self::Wrapped(_) => deserializer.deserialize_any(self),
            Self::Path(_) => deserializer.deserialize_map(self),
        }
    }
}

impl<'de> Visitor<'de> for Rows<'_> {
    type Value = Vec<Box<RawValue>>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a row array")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
        let mut rows = Vec::new();
        while let Some(row) = seq.next_element()? {
            rows.push(row);
        }
        Ok(rows)
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        use serde::de::Error as _;
        let not_rows = || A::Error::custom("no row array");
        match self {
            Self::Wrapped(depth) => {
                map.next_key::<IgnoredAny>()?.ok_or_else(not_rows)?;
                let rows = map.next_value_seed(Self::Wrapped(depth - 1))?;
                match map.next_key::<IgnoredAny>()? {
                    Some(_) => Err(not_rows()),
                    None => Ok(rows),
                }
            }
            Self::Path([key, rest @ ..]) => {
                let mut rows = None;
                while let Some(name) = map.next_key_seed(Key)? {
                    if name != key.as_str() {
                        map.next_value::<IgnoredAny>()?;
                    } else if rows.is_some() {
                        return Err(not_rows());
                    } else {
                        rows = Some(map.next_value_seed(Self::Path(rest))?);
                    }
                }
                rows.ok_or_else(not_rows)
            }
            Self::Path([]) => Err(not_rows()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(s: &str) -> Box<RawValue> {
        RawValue::from_string(s.to_owned()).unwrap()
    }

    #[test]
    fn rows_found_through_single_key_wrapper() {
        assert_eq!(find_rows(&raw(r#"[{"ID":"1"}]"#), None).unwrap().len(), 1);
        assert_eq!(
            find_rows(&raw(r#"{"tasks":[{"id":"1"},{"id":"2"}]}"#), None)
                .unwrap()
                .len(),
            2
        );
        assert!(find_rows(&raw(r#"{"a":[],"b":[]}"#), None).is_none());
        let p = vec!["items".to_owned()];
        assert_eq!(
            find_rows(&raw(r#"{"items":[1],"x":2}"#), Some(&p))
                .unwrap()
                .len(),
            1
        );
    }

    // The map-per-level walk that find_rows replaced, kept as the reference.
    fn find_rows_by_maps(result: &RawValue, path: Option<&[String]>) -> Option<Vec<String>> {
        use crate::response::object;
        let mut cur = result;
        if let Some(path) = path {
            for key in path {
                let fields = object(cur, &mut None)?;
                cur = fields.get(key.as_str()).copied().flatten()?;
            }
        } else {
            for _ in 0..3 {
                if !cur.get().trim_start().starts_with('{') {
                    break;
                }
                let fields = object(cur, &mut None)?;
                if fields.len() != 1 {
                    return None;
                }
                cur = fields.into_values().next()??;
            }
        }
        let rows: Vec<Box<RawValue>> = serde_json::from_str(cur.get()).ok()?;
        Some(rows.iter().map(|row| row.get().to_owned()).collect())
    }

    #[test]
    fn rows_match_the_map_walk() {
        let pages = [
            r#"[]"#,
            r#" [ {"ID": "1"} , 2, "x", null, [3] ] "#,
            r#"{"tasks":[{"id":"1"},{"id":"2"}]}"#,
            r#"{"a":{"b":{"c":[1, 2]}}}"#,
            r#"{"a":{"b":{"c":{"d":[1]}}}}"#,
            r#"{"a":[1],"a":[2]}"#,
            r#"{"a":[1],"b":[2]}"#,
            r#"{"a":{"b":[1],"b":[1]}}"#,
            r#"{"tasks":[{"id":"1"}]}"#,
            r#"{"items":[1],"x":2}"#,
            r#"{"x":{"items":[1]},"items":[7, 8]}"#,
            r#"{"items":[1],"x":2,"items":[3]}"#,
            r#"{"items":{"tasks":[5]},"y":null}"#,
            r#"{"items":"no"}"#,
            r#"{"items":null}"#,
            r#"{}"#,
            r#"{"a":1}"#,
            r#"{"a":{}}"#,
            r#""rows""#,
            r#"null"#,
            r#"12345678901234567890123"#,
            r#"[12345678901234567890123, 1.000000000000000000001]"#,
        ];
        let paths: [Option<Vec<String>>; 5] = [
            None,
            Some(vec![]),
            Some(vec!["items".into()]),
            Some(vec!["items".into(), "tasks".into()]),
            Some(vec!["tasks".into()]),
        ];
        for page in pages {
            let page = raw(page);
            for path in &paths {
                let fused = find_rows(&page, path.as_deref())
                    .map(|rows| rows.iter().map(|row| row.get().to_owned()).collect());
                assert_eq!(
                    fused,
                    find_rows_by_maps(&page, path.as_deref()),
                    "{} with {path:?}",
                    page.get()
                );
            }
        }
    }
}

#[cfg(doctest)]
#[doc = include_str!("../docs/pager-batch.md")]
struct PagerBatchGuide;

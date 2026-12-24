use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::io::Write as _;
use std::sync::Arc;

use crate::response::{Key, Section};
use serde::de::{DeserializeOwned, DeserializeSeed, Deserializer, IgnoredAny};
use serde::Serialize;
use serde_json::value::RawValue;
use serde_json::{Map, Value};

use crate::client::{params_object, Client};
use crate::error::{ApiError, Error, Result};
use crate::phpq;
use crate::Id;

/// Commands the server executes in one batch. Enforced client-side: the server
/// answers an over-long batch with a per-command error for each surplus
/// command, which looks like a partial success instead of a rejected call.
pub const MAX_BATCH_COMMANDS: usize = 50;

/// Identifies one command inside a batch: the key its result comes back under
/// and the name a `$result[...]` placeholder refers to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CmdId(String);

impl CmdId {
    /// The key used for this command in the request and response.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CmdId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for CmdId {
    fn from(s: &str) -> Self {
        CmdId(s.to_owned())
    }
}

impl From<String> for CmdId {
    fn from(s: String) -> Self {
        CmdId(s)
    }
}

#[derive(Clone)]
struct Cmd {
    id: CmdId,
    method: Arc<str>,
    params: Map<String, Value>,
}

/// An ordered plan of REST calls executed in requests of up to 50 commands.
///
/// Saves the FREQUENCY limit (one token instead of fifty), not the work: the
/// commands still run sequentially and are charged to the resource-intensity
/// limit. 50 `crm.deal.add` take ~30 s inside one HTTP request.
#[derive(Clone, Default)]
pub struct Batch {
    /// Stop at the first failure the portal detects, including across requests.
    /// The portal treats nested BI Connector errors as successful results, so
    /// later commands in the same request can still run. The SDK stops sending
    /// subsequent requests once it detects such an error.
    /// Required for [result_ref] and hand-written result placeholders.
    pub halt: bool,
    cmds: Vec<Cmd>,
    seen: HashSet<CmdId>,
    auto: usize,
}

impl Batch {
    /// Create an empty batch with halt disabled.
    pub fn new() -> Self {
        Self::default()
    }

    /// Add a command under a generated id (`cmd1`, `cmd2`, ...).
    pub fn add<P: Serialize + ?Sized>(&mut self, method: &str, params: &P) -> Result<CmdId> {
        let id = loop {
            self.auto += 1;
            let id = CmdId(format!("cmd{}", self.auto));
            if !self.seen.contains(&id) {
                break id;
            }
        };
        self.add_as(id.clone(), method, params)?;
        Ok(id)
    }

    /// Add a command under a chosen id. Purely numeric keys are rejected
    /// because PHP may serialize the result map as a positional array.
    pub fn add_as<P: Serialize + ?Sized>(
        &mut self,
        id: impl Into<CmdId>,
        method: &str,
        params: &P,
    ) -> Result<()> {
        let id = id.into();
        check_cmd_id(id.as_str())?;
        if self.seen.contains(&id) {
            return Err(Error::Batch("duplicate command id".into()));
        }
        let params = params_object(params)?;
        self.seen.insert(id.clone());
        self.cmds.push(Cmd {
            id,
            method: method.into(),
            params,
        });
        Ok(())
    }

    /// Number of commands across all chunks.
    pub fn len(&self) -> usize {
        self.cmds.len()
    }

    /// Whether there are no commands to send.
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }

    /// Split into batches of at most [`MAX_BATCH_COMMANDS`], keeping order and `halt`.
    /// Use [Self::prepare] to validate the entire plan before executing any part.
    pub fn chunks(&self) -> Vec<Batch> {
        self.cmds
            .chunks(MAX_BATCH_COMMANDS)
            .map(|c| Batch {
                halt: self.halt,
                seen: c.iter().map(|x| x.id.clone()).collect(),
                cmds: c.to_vec(),
                auto: 0,
            })
            .collect()
    }

    /// Validate and encode *all* chunks in submission order without doing I/O.
    /// References require halt and an earlier command in the same chunk.
    /// The existence of the referenced field cannot be checked locally.
    /// Method names accept ASCII letters, digits, dots, underscores and hyphens.
    ///
    /// For automatic stopping on errors use [Client::call_batch_chunked].
    /// To checkpoint writes, execute the prepared chunks sequentially and save
    /// each result, including the partial result on [Error::Chunked].
    ///
    /// ```no_run
    /// # async fn run(client: &bitrix24::Client, batch: &bitrix24::Batch) -> bitrix24::Result<()> {
    /// for chunk in batch.prepare()? {
    ///     let result = chunk.execute(client).await?;
    ///     // Persist the confirmed IDs here before continuing.
    ///     if batch.halt && result.has_errors() {
    ///         break;
    ///     }
    /// }
    /// # Ok(()) }
    /// ```
    pub fn prepare(&self) -> Result<Vec<BatchChunk<'_>>> {
        self.cmds
            .chunks(MAX_BATCH_COMMANDS)
            .enumerate()
            .map(|(index, cmds)| BatchChunk::new(index, cmds, self.halt))
            .collect()
    }
}

impl fmt::Debug for Batch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Batch")
            .field("halt", &self.halt)
            .field("len", &self.len())
            .finish_non_exhaustive()
    }
}

/// One validated request from [Batch::prepare]. The original batch remains
/// borrowed so its commands cannot change between validation and execution.
pub struct BatchChunk<'a> {
    index: usize,
    cmds: &'a [Cmd],
    halt: bool,
    body: Vec<u8>,
}

impl fmt::Debug for BatchChunk<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BatchChunk")
            .field("index", &self.index)
            .field("len", &self.cmds.len())
            .finish_non_exhaustive()
    }
}

impl<'a> BatchChunk<'a> {
    fn new(index: usize, cmds: &'a [Cmd], halt: bool) -> Result<Self> {
        // A sorted JSON object would run cmd10 before cmd2. Write the keys in
        // submission order, leaving JSON string escaping of ids to serde_json.
        let mut body = Vec::with_capacity(64 + 256 * cmds.len());
        write!(body, r#"{{"halt":{halt},"cmd":{{"#).expect("write to Vec");
        for (i, cmd) in cmds.iter().enumerate() {
            let method = &cmd.method;
            crate::endpoint::validate_method(method)?;
            if method.eq_ignore_ascii_case("batch") {
                return Err(Error::Batch("nested batch is not supported".into()));
            }
            if i != 0 {
                body.push(b',');
            }
            serde_json::to_writer(&mut body, cmd.id.as_str()).expect("string");
            body.extend_from_slice(b":\"");
            // The method passed validate_method and phpq output is plain
            // ASCII without quotes, backslashes or control bytes, so both are
            // already valid JSON string content.
            body.extend_from_slice(method.as_bytes());
            body.push(b'?');
            let query = body.len();
            phpq::encode_into(&mut body, &cmd.params, |value| {
                check_refs(value, halt, &cmds[..i])
            })?;
            debug_assert!(body[query..]
                .iter()
                .all(|&b| b.is_ascii_graphic() && b != b'"' && b != b'\\'));
            body.push(b'"');
        }
        body.extend_from_slice(b"}}");
        Ok(Self {
            index,
            cmds,
            halt,
            body,
        })
    }

    /// Zero-based index in the original plan.
    pub fn index(&self) -> usize {
        self.index
    }

    /// Commands in wire order.
    pub fn ids(&self) -> impl ExactSizeIterator<Item = &CmdId> {
        self.cmds.iter().map(|cmd| &cmd.id)
    }

    /// Send just this chunk. Its result covers only this chunk. The caller
    /// controls whether to proceed to the next one after a command failure.
    pub async fn execute(self, client: &Client) -> Result<BatchResult> {
        if client.is_v3() {
            return Err(Error::V3Unsupported("call_batch"));
        }
        client.run_prepared(vec![self]).await
    }
}

/// Placeholder the server replaces with an earlier command's result:
/// `result_ref(&id, &["ID"])` → `$result[cmd1][ID]`. Pass no path when the
/// result IS the value (`crm.contact.add` answers a bare id).
///
/// A missing path segment does not fail server-side: it substitutes the last
/// resolved ancestor. A suffix after the placeholder is eaten by the server.
pub fn result_ref(id: &CmdId, path: &[&str]) -> Result<String> {
    check_cmd_id(id.as_str())?;
    let mut s = format!("$result[{id}]");
    for seg in path {
        check_ref_part(seg, "path segment")?;
        s.push('[');
        s.push_str(seg);
        s.push(']');
    }
    Ok(s)
}

fn check_cmd_id(s: &str) -> Result<()> {
    if s.bytes().all(|c| c.is_ascii_digit()) {
        return Err(Error::BadRef("command id must contain a non-digit".into()));
    }
    check_ref_part(s, "command id")
}

fn check_ref_part(s: &str, what: &str) -> Result<()> {
    if s.is_empty() || s.contains(char::is_whitespace) || s.contains(['$', '[', ']', '\0']) {
        return Err(Error::BadRef(format!("invalid {what}")));
    }
    Ok(())
}

// Values may contain several placeholders, including ones constructed by
// hand. Only the already encoded prefix of this request can be referenced.
fn check_refs(mut value: &str, halt: bool, earlier: &[Cmd]) -> Result<()> {
    while let Some((_, tail)) = value.split_once("$result") {
        value = tail;
        if !tail.starts_with('[') {
            if tail.is_empty() || tail.starts_with(']') {
                return Err(Error::BadRef("missing command id".into()));
            }
            continue;
        }
        if !halt {
            return Err(Error::BadRef("references require halt=true".into()));
        }
        let mut first = true;
        while let Some(rest) = value.strip_prefix('[') {
            let (part, tail) = rest
                .split_once(']')
                .ok_or_else(|| Error::BadRef("unterminated reference".into()))?;
            check_ref_part(part, if first { "command id" } else { "path segment" })?;
            if first && !earlier.iter().any(|cmd| cmd.id.as_str() == part) {
                return Err(Error::BadRef(
                    "expected an earlier command in this chunk".into(),
                ));
            }
            first = false;
            value = tail;
        }
        if value.starts_with(']') {
            return Err(Error::BadRef("unexpected closing bracket".into()));
        }
    }
    Ok(())
}

/// What the response establishes about a command in the original plan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum CmdState {
    /// The server returned a value, including explicit JSON null.
    Success,
    /// The server reported a command error.
    Failed,
    /// An earlier command stopped this request under halt.
    Skipped,
    /// Sent, but there is no reliable confirmation. Reconcile before replay.
    Unknown,
    /// Execution stopped before this request was sent.
    NotSent,
}

#[derive(Clone)]
enum Outcome {
    Success(Box<RawValue>),
    Failed(Box<ApiError>),
    Skipped,
    Unknown,
    NotSent,
}

#[derive(Clone)]
struct Entry {
    method: Arc<str>,
    outcome: Outcome,
    next: Option<u64>,
    total: Option<u64>,
}

/// All commands in submission order, including those without a reply.
///
/// A valid response with command errors still returns a [BatchResult]. A
/// transport or protocol failure returns [Error::Chunked] with the same
/// information for the entire plan, even when the first chunk failed.
#[derive(Clone, Default)]
#[must_use = "a batch can fail partially: check has_errors()"]
pub struct BatchResult {
    order: Vec<CmdId>,
    entries: HashMap<CmdId, Entry>,
}

impl fmt::Debug for BatchResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BatchResult")
            .field("len", &self.order.len())
            .field("has_errors", &self.has_errors())
            .finish_non_exhaustive()
    }
}

impl BatchResult {
    fn for_plan(chunks: &[BatchChunk<'_>]) -> Self {
        let mut result = Self::default();
        for cmd in chunks.iter().flat_map(|chunk| chunk.cmds) {
            result.order.push(cmd.id.clone());
            result.entries.insert(
                cmd.id.clone(),
                Entry {
                    method: cmd.method.clone(),
                    outcome: Outcome::NotSent,
                    next: None,
                    total: None,
                },
            );
        }
        result
    }

    /// Every command ID in submission order, including unsent chunks.
    pub fn order(&self) -> &[CmdId] {
        &self.order
    }

    /// Returns None only for an ID outside this plan.
    pub fn state(&self, id: &CmdId) -> Option<CmdState> {
        Some(match self.entries.get(id)?.outcome {
            Outcome::Success(_) => CmdState::Success,
            Outcome::Failed(_) => CmdState::Failed,
            Outcome::Skipped => CmdState::Skipped,
            Outcome::Unknown => CmdState::Unknown,
            Outcome::NotSent => CmdState::NotSent,
        })
    }

    /// Get the raw result or the error for this command. Use [Self::state]
    /// to distinguish skipped, unconfirmed and unsent commands.
    pub fn get(&self, id: &CmdId) -> Result<&RawValue> {
        match self.entries.get(id).map(|entry| &entry.outcome) {
            Some(Outcome::Success(raw)) => Ok(raw),
            Some(Outcome::Failed(error)) => Err(Error::Api(error.clone())),
            Some(Outcome::Skipped) => {
                Err(Error::Batch("command did not run (halted earlier)".into()))
            }
            Some(Outcome::Unknown) => Err(Error::Batch("command outcome is unknown".into())),
            Some(Outcome::NotSent) => Err(Error::Batch("command was not sent".into())),
            None => Err(Error::Batch("no such command".into())),
        }
    }

    /// Decode the result of a successful command.
    pub fn decode<T: DeserializeOwned>(&self, id: &CmdId) -> Result<T> {
        let raw = self.get(id)?;
        serde_json::from_str(raw.get()).map_err(|source| Error::Decode {
            method: self.entries[id].method.to_string(),
            source: source.into(),
        })
    }

    /// True only if execution was confirmed by a result or command error.
    pub fn executed(&self, id: &CmdId) -> bool {
        matches!(self.state(id), Some(CmdState::Success | CmdState::Failed))
    }

    /// True if any command failed or lacks a confirmed success.
    pub fn has_errors(&self) -> bool {
        self.entries
            .values()
            .any(|entry| !matches!(entry.outcome, Outcome::Success(_)))
    }

    /// Failed commands in submission order.
    pub fn errors(&self) -> impl Iterator<Item = (&CmdId, &ApiError)> {
        self.order
            .iter()
            .filter_map(|id| match &self.entries[id].outcome {
                Outcome::Failed(error) => Some((id, error.as_ref())),
                _ => None,
            })
    }

    /// Decode known outcomes as IDs in submission order. Failures and skipped
    /// commands yield errors. For the entire plan, including Unknown and
    /// NotSent, see [Self::ids_by_position] or inspect [Self::state].
    pub fn ids(&self) -> Vec<(CmdId, Result<Id>)> {
        self.order
            .iter()
            .filter(|id| !matches!(self.state(id), Some(CmdState::Unknown | CmdState::NotSent)))
            .map(|id| (id.clone(), self.decode::<Id>(id)))
            .collect()
    }

    /// One slot per command in [Self::order], including unsent chunks.
    ///
    /// Only a successful bare positive ID (integer or decimal string) yields
    /// `Some`. Use [Self::state] and [Self::get] to distinguish a non-ID
    /// result from a failed, skipped, unconfirmed or unsent command.
    pub fn ids_by_position(&self) -> Vec<Option<Id>> {
        self.order
            .iter()
            .map(|id| match &self.entries[id].outcome {
                Outcome::Success(raw) => serde_json::from_str::<Id>(raw.get())
                    .ok()
                    .filter(|value| value.get() != 0),
                _ => None,
            })
            .collect()
    }

    /// Offset of the following page, when provided.
    pub fn next(&self, id: &CmdId) -> Option<u64> {
        self.entries.get(id)?.next
    }

    /// Number of matching rows, or `None` if omitted or unknown (`im.recent.list`).
    pub fn total(&self, id: &CmdId) -> Option<u64> {
        self.entries.get(id)?.total
    }

    // Read sections independently. A malformed cursor, for example, must
    // never discard the IDs of writes that the server already confirmed.
    fn apply(&mut self, cmds: &[Cmd], halt: bool, raw: &RawValue, attempt: u32) -> Result<bool> {
        let mut issue = None;
        // The fast pass reads scalar sections with deserialize_any, which
        // rejects numbers out of f64 range (1e999) and would fail the whole
        // object. Such a scalar is only a per-section issue, so on failure
        // read again with each section skipped as raw text first.
        let read = |careful| {
            let mut sections = Sections::default();
            let mut decoder = serde_json::Deserializer::from_str(raw.get());
            decoder
                .deserialize_map(SectionsVisitor(&mut sections, careful))
                .and_then(|()| decoder.end())
                .map(|()| sections)
        };
        let sections = read(false)
            .or_else(|_| read(true))
            .map_err(|_| Error::Protocol("expected a batch result object"))?;
        if sections.duplicate {
            issue = Some("duplicate batch section");
        }
        let [mut values, mut errors, mut next, mut total, mut time] =
            sections.parsed.map(|entries| section(entries, &mut issue));

        // An error embedded in a successful command result is invisible to
        // server-side halt. Only stop future requests, never infer a skip.
        let mut embedded_failure = false;
        let mut stopped = false;
        let mut contradicted = false;
        for cmd in cmds {
            let id = cmd.id.as_str();
            let entry = self.entries.get_mut(&cmd.id).expect("planned command");
            let value = values.remove(id);
            let error = errors.remove(id);
            if stopped && (value.is_some() || error.is_some()) {
                contradicted = true;
                issue.get_or_insert("batch returned an outcome after halt");
            }
            entry.outcome = match (value, error) {
                (Some(None), _) | (_, Some(None)) => Outcome::Unknown,
                (Some(Some(raw)), None) => {
                    match crate::response::biconnector_error(&cmd.method, raw) {
                        Some(mut error) => {
                            error.method = cmd.method.to_string();
                            error.attempt = attempt;
                            error.raw_body = raw.get().to_owned();
                            embedded_failure = true;
                            Outcome::Failed(Box::new(error))
                        }
                        None => Outcome::Success(raw.to_owned()),
                    }
                }
                (None, Some(Some(raw))) => match sub_error(raw) {
                    Some(mut error) => {
                        error.method = cmd.method.to_string();
                        error.attempt = attempt;
                        stopped = halt;
                        Outcome::Failed(Box::new(error))
                    }
                    None => {
                        issue.get_or_insert("invalid batch command error");
                        Outcome::Unknown
                    }
                },
                (None, None) if stopped => Outcome::Skipped,
                (None, None) => {
                    issue.get_or_insert("missing batch command outcome");
                    Outcome::Unknown
                }
                (Some(_), Some(_)) => {
                    issue.get_or_insert("conflicting batch command outcomes");
                    Outcome::Unknown
                }
            };
            let offset = next.remove(id);
            let count = total.remove(id);
            let timing = time.remove(id);
            if matches!(entry.outcome, Outcome::Skipped) {
                if offset.is_some() || count.is_some() || timing.is_some() {
                    contradicted = true;
                    issue.get_or_insert("metadata for skipped batch command");
                }
                continue;
            }
            entry.next = metadata(offset.flatten(), "result_next", &mut issue);
            let total = count
                .flatten()
                .filter(|raw| !crate::response::unknown_total(&cmd.method, raw));
            entry.total = metadata(total, "result_total", &mut issue);
        }
        if contradicted {
            // Later outcomes or metadata make it unsafe to assume execution halted.
            for cmd in cmds {
                let entry = self.entries.get_mut(&cmd.id).expect("planned command");
                if matches!(entry.outcome, Outcome::Skipped) {
                    entry.outcome = Outcome::Unknown;
                }
            }
        }
        if [&values, &errors, &next, &total, &time]
            .iter()
            .any(|m| !m.is_empty())
        {
            issue.get_or_insert("unexpected batch command id");
        }
        match issue {
            Some(reason) => Err(Error::Protocol(reason)),
            None => Ok(stopped || (halt && embedded_failure)),
        }
    }
}

const SECTIONS: [&str; 5] = [
    "result",
    "result_error",
    "result_next",
    "result_total",
    "result_time",
];

/// Each command map as parsed, with the issue its own shape raised.
type Parsed<'a> = (Section<'a>, Option<&'static str>);

/// The batch result object read in one pass: every occurrence of each of
/// [SECTIONS], in that order, and whether any top-level key repeated.
#[derive(Default)]
struct Sections<'a> {
    parsed: [Vec<Parsed<'a>>; 5],
    seen: HashSet<Cow<'a, str>>,
    duplicate: bool,
}

struct SectionsVisitor<'s, 'a>(&'s mut Sections<'a>, bool);

impl<'de> serde::de::Visitor<'de> for SectionsVisitor<'_, 'de> {
    type Value = ();

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a batch result object")
    }

    fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<(), M::Error> {
        let (sections, careful) = (self.0, self.1);
        while let Some(key) = map.next_key_seed(Key)? {
            match SECTIONS.iter().position(|name| *name == key) {
                Some(i) => {
                    let parsed = map.next_value_seed(CommandMap(SECTIONS[i], careful))?;
                    sections.parsed[i].push(parsed);
                }
                None => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
            if !sections.seen.insert(key) {
                sections.duplicate = true;
            }
        }
        Ok(())
    }
}

fn section<'a>(entries: Vec<Parsed<'a>>, issue: &mut Option<&'static str>) -> Section<'a> {
    let mut note = |found: Option<&'static str>| {
        if let Some(found) = found {
            issue.get_or_insert(found);
        }
    };
    if entries.len() <= 1 {
        return entries
            .into_iter()
            .next()
            .map_or_else(Section::new, |(map, found)| {
                note(found);
                map
            });
    }
    // A repeated result_error must not hide a conflict with a success.
    // Mark only the commands mentioned in the ambiguous sections.
    let mut ambiguous = Section::new();
    for (map, found) in entries {
        note(found);
        for id in map.into_keys() {
            ambiguous.insert(id, None);
        }
    }
    ambiguous
}

/// Reads one section as a map of command id to value. PHP serializes empty
/// associative arrays as []. No other array is a map; any other shape yields
/// an empty map and the section name as the issue.
/// With the flag set, the section is first skipped as raw text and only a
/// container is walked, so a scalar never reaches number parsing.
struct CommandMap(&'static str, bool);

impl<'de> DeserializeSeed<'de> for CommandMap {
    type Value = Parsed<'de>;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Self::Value, D::Error> {
        if !self.1 {
            return deserializer.deserialize_any(self);
        }
        let raw = <&'de RawValue as serde::Deserialize>::deserialize(deserializer)?;
        match raw.get().as_bytes().first() {
            Some(b'{' | b'[') => serde_json::Deserializer::from_str(raw.get())
                .deserialize_any(self)
                .map_err(serde::de::Error::custom),
            _ => Ok(self.other()),
        }
    }
}

impl<'de> serde::de::Visitor<'de> for CommandMap {
    type Value = Parsed<'de>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a batch section")
    }

    fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut fields = Section::new();
        let mut issue = None;
        while let Some(key) = map.next_key_seed(Key)? {
            let value: &RawValue = map.next_value()?;
            fields
                .entry(key)
                .and_modify(|slot| {
                    issue.get_or_insert("duplicate response key");
                    *slot = None;
                })
                .or_insert(Some(value));
        }
        Ok((fields, issue))
    }

    fn visit_seq<S: serde::de::SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
        let mut issue = None;
        while seq.next_element::<IgnoredAny>()?.is_some() {
            issue = Some(self.0);
        }
        Ok((Section::new(), issue))
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
        Ok(self.other())
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
        Ok(self.other())
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
        Ok(self.other())
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
        Ok(self.other())
    }

    fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
        Ok(self.other())
    }

    fn visit_unit<E>(self) -> Result<Self::Value, E> {
        Ok(self.other())
    }
}

impl CommandMap {
    fn other<'a>(&self) -> Parsed<'a> {
        (Section::new(), Some(self.0))
    }
}

fn metadata(
    raw: Option<&RawValue>,
    name: &'static str,
    issue: &mut Option<&'static str>,
) -> Option<u64> {
    let text = raw?.get();
    let digits = if text.starts_with('"') {
        serde_json::from_str::<Cow<'_, str>>(text).ok()
    } else {
        Some(Cow::Borrowed(text))
    };
    if let Some(digits) = digits.filter(|s| s.bytes().all(|b| b.is_ascii_digit())) {
        if let Ok(n) = digits.parse() {
            return Some(n);
        }
    }
    issue.get_or_insert(name);
    None
}

fn sub_error(raw: &RawValue) -> Option<ApiError> {
    let mut error = ApiError {
        raw_body: raw.get().to_owned(),
        ..Default::default()
    };
    match serde_json::from_str(raw.get()).ok()? {
        Value::String(code) if !code.is_empty() => error.code = code,
        Value::Object(fields) if !fields.is_empty() => {
            // Mirrors fill_error in response.rs, so a batch command fails like a single call.
            let code = match fields.get("error") {
                Some(Value::String(code)) => Some(code.clone()),
                Some(v) if v.as_u64() == Some(0) => Some("0".to_owned()),
                _ => None,
            };
            error.description = match fields.get("error_description") {
                Some(Value::String(s)) => s.clone(),
                Some(v) if code.is_some() && !v.is_null() => v.to_string(),
                _ => String::new(),
            };
            error.code = code.unwrap_or_default();
        }
        _ => return None,
    }
    Some(error)
}

impl Client {
    /// Run one REST v1 request of up to [MAX_BATCH_COMMANDS] commands.
    /// Like [Self::call_batch_chunked], a failed request preserves a partial
    /// result in [Error::Chunked] with chunk index zero.
    pub async fn call_batch(&self, b: &Batch) -> Result<BatchResult> {
        if self.is_v3() {
            return Err(Error::V3Unsupported("call_batch"));
        }
        if b.len() > MAX_BATCH_COMMANDS {
            return Err(Error::BatchTooLong(b.len()));
        }
        self.run_prepared(b.prepare()?).await
    }

    /// Validate and encode the entire plan before sending the first request.
    /// With [Batch::halt], a command error stops subsequent chunks too.
    /// A protocol or request failure always stops execution and returns
    /// [Error::Chunked] with the original order and all confirmed results.
    pub async fn call_batch_chunked(&self, b: &Batch) -> Result<BatchResult> {
        if self.is_v3() {
            return Err(Error::V3Unsupported("call_batch_chunked"));
        }
        self.run_prepared(b.prepare()?).await
    }

    async fn run_prepared(&self, chunks: Vec<BatchChunk<'_>>) -> Result<BatchResult> {
        let mut result = BatchResult::for_plan(&chunks);
        for chunk in chunks {
            // Only mark the chunk unknown once the client attempted a request.
            // In particular, a blocked OAuth session can fail before transport.
            let mut attempts = 0;
            let response = self
                .execute_counted(
                    "batch",
                    crate::request::Body::Json(chunk.body),
                    false,
                    &mut attempts,
                )
                .await;
            if attempts > 0 {
                for cmd in chunk.cmds {
                    result
                        .entries
                        .get_mut(&cmd.id)
                        .expect("planned command")
                        .outcome = Outcome::Unknown;
                }
            }
            match response.and_then(|env| {
                let stopped = result.apply(chunk.cmds, chunk.halt, &env.result, attempts)?;
                env.validate_metadata()?;
                Ok(stopped)
            }) {
                Ok(true) => break,
                Ok(false) => continue,
                Err(source) => {
                    return Err(Error::Chunked {
                        chunk: chunk.index,
                        partial: Box::new(result),
                        source: Box::new(source),
                    });
                }
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn body_keeps_submission_order() {
        let mut b = Batch::new();
        for i in 0..11 {
            b.add(
                "crm.deal.add",
                &json!({"fields": {"TITLE": format!("d{i}")}}),
            )
            .unwrap();
        }
        b.add_as("address_11", "user.current", &()).unwrap();
        let body = String::from_utf8(b.prepare().unwrap().remove(0).body).unwrap();
        let p2 = body.find("\"cmd2\"").unwrap();
        let p10 = body.find("\"cmd10\"").unwrap();
        let pa = body.find("\"address_11\"").unwrap();
        assert!(p2 < p10 && p10 < pa, "{body}");
        assert!(body.contains("\"address_11\":\"user.current?\""));
    }

    #[test]
    fn golden_body() {
        let mut b = Batch::new();
        b.halt = true;
        let first = b
            .add(
                "crm.deal.add",
                &json!({
                    "fields": {
                        "TITLE": "Сделка \"№1\" & <b>\\ 100%",
                        "OPPORTUNITY": 1000000.5,
                        "SMALL": -0.25,
                        "BIG": 18446744073709551615u64,
                        "NEG": -42,
                        "OPENED": true,
                        "CLOSED": false,
                        "COMMENTS": null,
                        "PHONE": [{"VALUE": "+7 900 000-00-00", "VALUE_TYPE": "WORK"}, {"VALUE": "a=b&c", "VALUE_TYPE": "HOME"}],
                        "EMPTY": {}, "NONE": [],
                        "UF_CRM_1": [[1, 2], ["x", {"y z": "\u{1}\n\t"}]],
                    },
                    "params": {"REGISTER_SONET_EVENT": "Y"},
                }),
            )
            .unwrap();
        b.add_as(
            "q\"x\\y",
            "crm.deal.update",
            &json!({"id": result_ref(&first, &["ID"]).unwrap(), "filter": {">=DATE": "2024-01-01T00:00:00+03:00", "!ID": [1, 2]}}),
        )
        .unwrap();
        b.add_as("u", "user.current", &()).unwrap();
        let body = String::from_utf8(b.prepare().unwrap().remove(0).body).unwrap();
        assert_eq!(
            body,
            concat!(
                r#"{"halt":true,"cmd":{"cmd1":"crm.deal.add?fields[TITLE]=%D0%A1%D0%B4%D0%B5%D0%BB%D0%BA%D0%B"#,
                r#"0+%22%E2%84%961%22+%26+%3Cb%3E%5C+100%25&fields[OPPORTUNITY]=1000000.5&fields[SMALL]=-0.25"#,
                r#"&fields[BIG]=18446744073709551615&fields[NEG]=-42&fields[OPENED]=1&fields[CLOSED]=0&fields"#,
                r#"[COMMENTS]=&fields[PHONE][0][VALUE]=%2B7+900+000-00-00&fields[PHONE][0][VALUE_TYPE]=WORK&f"#,
                r#"ields[PHONE][1][VALUE]=a%3Db%26c&fields[PHONE][1][VALUE_TYPE]=HOME&fields[UF_CRM_1][0][0]="#,
                r#"1&fields[UF_CRM_1][0][1]=2&fields[UF_CRM_1][1][0]=x&fields[UF_CRM_1][1][1][y+z]=%01%0A%09&"#,
                r#"params[REGISTER_SONET_EVENT]=Y","q\"x\\y":"crm.deal.update?id=%24result%5Bcmd1%5D%5BID%5D&"#,
                r#"filter[%3E%3DDATE]=2024-01-01T00%3A00%3A00%2B03%3A00&filter[%21ID][0]=1&filter[%21ID][1]=2"#,
                r#"","u":"user.current?"}}"#,
            )
        );
    }

    fn summary(result: &BatchResult) -> Vec<String> {
        result
            .order()
            .iter()
            .map(|id| {
                let outcome = match result.get(id) {
                    Ok(raw) => raw.get().to_owned(),
                    Err(Error::Api(e)) => {
                        format!(
                            "{}|{}|{}|{}|{}",
                            e.code, e.description, e.method, e.attempt, e.raw_body
                        )
                    }
                    Err(e) => e.to_string(),
                };
                format!(
                    "{id} {:?} {outcome} {:?} {:?}",
                    result.state(id),
                    result.next(id),
                    result.total(id)
                )
            })
            .collect()
    }

    #[test]
    fn single_pass_sections_match_the_reference_reader() {
        let mut batch = Batch::new();
        for _ in 0..3 {
            batch.add("crm.deal.add", &()).unwrap();
        }
        let cases = [
            r#"{"result":{"cmd1":1,"cmd2":{"ID":2},"cmd3":null}}"#,
            r#"{"result":{"cmd1":1},"result_error":{"cmd2":{"error":"E","error_description":"d"}}}"#,
            r#"{"result":[],"result_error":[ ],"result_next":[],"result_total":[],"result_time":[]}"#,
            r#"{"result":[1],"result_error":"x","result_next":true,"result_total":3,"result_time":null}"#,
            r#"{"result_time":1.5,"result_total":[1,2],"result":{"cmd1":1},"result_next":-1}"#,
            r#"{"result":{"cmd1":1,"cmd1":2},"result_error":{"cmd2":"A","cmd2":"B"},"result":{}}"#,
            r#"{"result":{},"result":{"cmd3":1},"result_error":[],"result_error":"bad"}"#,
            r#"{"result_error":{"cmd1":"A"},"result":{"cmd1":5},"other":1,"other":2}"#,
            r#"{"other":[1,{"a":2}],"res\u0075lt":{"cmd\u0031":7},"result_next":{"cmd1":"50"},"result_total":{"cmd1":"x"}}"#,
            r#"{"result":{"cmd1":1,"cmd2":2,"cmd3":3},"result_next":{"cmd2":10,"cmd9":1},"result_total":{"cmd3":"7"},"result_time":{"cmd1":{"start":1}}}"#,
            r#"{"result":{"cmd1":1},"result_error":{"cmd2":"DENIED"},"result_next":{"cmd3":1}}"#,
            r#"{"result":{"cmd1":1},"result_error":{"cmd2":""},"result_time":{"cmd3":{}}}"#,
            r#"{"result":{"cmd1":1},"result_error":{"cmd2":{}},"result":[],"result_total":{}}"#,
            r#"{"result":{"cmd1":1},"result_time":1e999}"#,
            r#"{"result":{"cmd1":1},"result_next":-1e400,"result_error":{"cmd2":"E"}}"#,
            r#"{"result_total":1e999,"result":{"cmd1":1e999}}"#,
            r#"[]"#,
            r#""result""#,
            r#"{}"#,
        ];
        for halt in [false, true] {
            for text in cases {
                let raw: Box<RawValue> = serde_json::from_str(text).unwrap();
                let chunks = batch.prepare().unwrap();
                let mut new = BatchResult::for_plan(&chunks);
                let mut old = new.clone();
                let a = new
                    .apply(&batch.cmds, halt, &raw, 2)
                    .map_err(|e| e.to_string());
                let b = old
                    .apply_reference(&batch.cmds, halt, &raw, 2)
                    .map_err(|e| e.to_string());
                assert_eq!(a, b, "{text} halt={halt}");
                assert_eq!(summary(&new), summary(&old), "{text} halt={halt}");
            }
        }
    }

    #[test]
    fn connector_errors_with_partial_details_fail_the_batch_command() {
        let mut batch = Batch::new();
        let cmd = batch.add("biconnector.table.fields.update", &()).unwrap();
        for (error, code, description) in [
            (
                json!({"error":0,"error_description":"Table was not found."}),
                "0",
                "Table was not found.",
            ),
            (
                json!({"error":"","error_description":"Could not save columns"}),
                "",
                "Could not save columns",
            ),
            (
                json!({"error":"DATASET_UPDATE_ERROR"}),
                "DATASET_UPDATE_ERROR",
                "",
            ),
        ] {
            let raw = serde_json::value::to_raw_value(&json!({
                "result":{"cmd1":{"error":error}}
            }))
            .unwrap();
            let mut result = BatchResult::for_plan(&batch.prepare().unwrap());
            result.apply(&batch.cmds, false, &raw, 1).unwrap();
            assert_eq!(result.state(&cmd), Some(CmdState::Failed));
            let Err(Error::Api(error)) = result.get(&cmd) else {
                panic!("expected connector error")
            };
            assert_eq!(error.code, code);
            assert_eq!(error.description, description);
        }
    }

    #[test]
    fn embedded_connector_error_preserves_other_command_results() {
        let mut batch = Batch::new();
        let bad = batch.add("biconnector.connector.get", &()).unwrap();
        let key = batch.add("biconnector.key.get", &()).unwrap();
        let other = batch.add("user.current", &()).unwrap();
        let payload =
            json!({"error":{"error":"CONNECTOR_NOT_FOUND","error_description":"missing"}});
        let raw = serde_json::value::to_raw_value(&json!({
            "result":{"cmd1":payload,"cmd2":payload,"cmd3":payload}
        }))
        .unwrap();
        for halt in [false, true] {
            let mut result = BatchResult::for_plan(&batch.prepare().unwrap());
            assert_eq!(result.apply(&batch.cmds, halt, &raw, 2).unwrap(), halt);
            assert_eq!(result.state(&bad), Some(CmdState::Failed));
            assert!(result.executed(&bad));
            let Err(Error::Api(error)) = result.get(&bad) else {
                panic!("expected connector error")
            };
            assert_eq!(error.code, "CONNECTOR_NOT_FOUND");
            assert_eq!(error.description, "missing");
            assert_eq!(error.method, "biconnector.connector.get");
            assert_eq!(error.attempt, 2);
            assert_eq!(error.raw_body, payload.to_string());
            assert_eq!(result.decode::<Value>(&key).unwrap(), payload);
            assert_eq!(result.decode::<Value>(&other).unwrap(), payload);
        }
        let partial = serde_json::value::to_raw_value(&json!({"result":{"cmd1":payload}})).unwrap();
        let mut result = BatchResult::for_plan(&batch.prepare().unwrap());
        assert!(result.apply(&batch.cmds, true, &partial, 1).is_err());
        assert_eq!(result.state(&bad), Some(CmdState::Failed));
        assert_eq!(result.state(&key), Some(CmdState::Unknown));
    }

    #[cfg(feature = "test-support")]
    #[tokio::test]
    async fn embedded_connector_error_does_not_replay_batch_or_send_next_chunk() {
        use crate::testing::{Portal, Reply, Version::V1};
        let portal = Portal::start().await;
        let mut batch = Batch::new();
        batch.halt = true;
        let bad = batch.add("biconnector.connector.add", &()).unwrap();
        let mut values =
            json!({"cmd1":{"error":{"error":"QUERY_LIMIT_EXCEEDED","error_description":"limit"}}});
        for n in 2..=MAX_BATCH_COMMANDS {
            let id = batch.add("crm.deal.add", &()).unwrap();
            values[id.as_str()] = json!(n);
        }
        let pending = batch.add("user.current", &()).unwrap();
        portal
            .enqueue(V1, "batch", Reply::ok(json!({"result":values})))
            .unwrap();
        let result = portal
            .client(V1)
            .unwrap()
            .call_batch_chunked(&batch)
            .await
            .unwrap();
        assert_eq!(portal.calls_to(V1, "batch").len(), 1);
        assert_eq!(result.state(&bad), Some(CmdState::Failed));
        assert_eq!(result.decode::<u64>(&CmdId::from("cmd2")).unwrap(), 2);
        assert_eq!(result.state(&pending), Some(CmdState::NotSent));
        portal.verify().unwrap();
    }

    #[test]
    fn refs() {
        let id = CmdId::from("c");
        assert_eq!(result_ref(&id, &["ID"]).unwrap(), "$result[c][ID]");
        assert_eq!(result_ref(&id, &[]).unwrap(), "$result[c]");
        assert!(result_ref(&id, &["A B"]).is_err());
        assert!(result_ref(&CmdId::from("a]"), &[]).is_err());
    }

    #[test]
    fn duplicate_and_bad_ids_refused() {
        let mut b = Batch::new();
        b.add_as("x", "user.current", &()).unwrap();
        assert!(b.add_as("x", "user.current", &()).is_err());
        assert!(b.add_as("a b", "user.current", &()).is_err());
        // auto ids skip a taken name
        b.add_as("cmd1", "user.current", &()).unwrap();
        assert_eq!(b.add("user.current", &()).unwrap().as_str(), "cmd2");
    }

    #[test]
    fn chunks_of_fifty() {
        let mut b = Batch::new();
        for _ in 0..120 {
            b.add("user.current", &()).unwrap();
        }
        let c = b.chunks();
        assert_eq!(
            c.iter().map(Batch::len).collect::<Vec<_>>(),
            vec![50, 50, 20]
        );
    }

    // The section parsing before it was merged into one pass, kept to show the
    // single-pass reader returns the same outcomes and the same first issue.
    mod reference {
        use super::super::*;
        use crate::response::{object, visit_fields};

        impl BatchResult {
            pub(super) fn apply_reference(
                &mut self,
                cmds: &[Cmd],
                halt: bool,
                raw: &RawValue,
                attempt: u32,
            ) -> Result<bool> {
                let mut issue = None;
                let mut sections = HashMap::<Cow<str>, Vec<_>>::new();
                visit_fields(raw.get().as_bytes(), |key, value| {
                    let entries = sections.entry(key).or_default();
                    if !entries.is_empty() {
                        issue.get_or_insert("duplicate batch section");
                    }
                    entries.push(value);
                })
                .map_err(|_| Error::Protocol("expected a batch result object"))?;
                let mut values = reference_section(&sections, "result", &mut issue);
                let mut errors = reference_section(&sections, "result_error", &mut issue);
                let mut next = reference_section(&sections, "result_next", &mut issue);
                let mut total = reference_section(&sections, "result_total", &mut issue);
                let mut time = reference_section(&sections, "result_time", &mut issue);

                let mut stopped = false;
                let mut contradicted = false;
                for cmd in cmds {
                    let id = cmd.id.as_str();
                    let entry = self.entries.get_mut(&cmd.id).expect("planned command");
                    let value = values.remove(id);
                    let error = errors.remove(id);
                    if stopped && (value.is_some() || error.is_some()) {
                        contradicted = true;
                        issue.get_or_insert("batch returned an outcome after halt");
                    }
                    entry.outcome = match (value, error) {
                        (Some(None), _) | (_, Some(None)) => Outcome::Unknown,
                        (Some(Some(raw)), None) => Outcome::Success(raw.to_owned()),
                        (None, Some(Some(raw))) => match sub_error(raw) {
                            Some(mut error) => {
                                error.method = cmd.method.to_string();
                                error.attempt = attempt;
                                stopped = halt;
                                Outcome::Failed(Box::new(error))
                            }
                            None => {
                                issue.get_or_insert("invalid batch command error");
                                Outcome::Unknown
                            }
                        },
                        (None, None) if stopped => Outcome::Skipped,
                        (None, None) => {
                            issue.get_or_insert("missing batch command outcome");
                            Outcome::Unknown
                        }
                        (Some(_), Some(_)) => {
                            issue.get_or_insert("conflicting batch command outcomes");
                            Outcome::Unknown
                        }
                    };
                    let offset = next.remove(id);
                    let count = total.remove(id);
                    let timing = time.remove(id);
                    if matches!(entry.outcome, Outcome::Skipped) {
                        if offset.is_some() || count.is_some() || timing.is_some() {
                            contradicted = true;
                            issue.get_or_insert("metadata for skipped batch command");
                        }
                        continue;
                    }
                    entry.next = metadata(offset.flatten(), "result_next", &mut issue);
                    entry.total = metadata(count.flatten(), "result_total", &mut issue);
                }
                if contradicted {
                    // Later outcomes or metadata make it unsafe to assume execution halted.
                    for cmd in cmds {
                        let entry = self.entries.get_mut(&cmd.id).expect("planned command");
                        if matches!(entry.outcome, Outcome::Skipped) {
                            entry.outcome = Outcome::Unknown;
                        }
                    }
                }
                if [&values, &errors, &next, &total, &time]
                    .iter()
                    .any(|m| !m.is_empty())
                {
                    issue.get_or_insert("unexpected batch command id");
                }
                match issue {
                    Some(reason) => Err(Error::Protocol(reason)),
                    None => Ok(stopped),
                }
            }
        }

        fn reference_section<'a>(
            sections: &HashMap<Cow<'a, str>, Vec<&'a RawValue>>,
            name: &'static str,
            issue: &mut Option<&'static str>,
        ) -> Section<'a> {
            let Some(entries) = sections.get(name) else {
                return Section::new();
            };
            if let [raw] = entries.as_slice() {
                return reference_command_map(raw, name, issue);
            }
            // A repeated result_error must not hide a conflict with a success.
            // Mark only the commands mentioned in the ambiguous sections.
            let mut ambiguous = Section::new();
            for raw in entries {
                for id in reference_command_map(raw, name, issue).into_keys() {
                    ambiguous.insert(id, None);
                }
            }
            ambiguous
        }

        // PHP serializes empty associative arrays as []. No other array is a map.
        fn reference_command_map<'a>(
            raw: &'a RawValue,
            name: &'static str,
            issue: &mut Option<&'static str>,
        ) -> Section<'a> {
            let text = raw.get();
            if text
                .strip_prefix('[')
                .is_some_and(|rest| rest.trim_start() == "]")
            {
                return Section::new();
            }
            object(raw, issue).unwrap_or_else(|| {
                issue.get_or_insert(name);
                Section::new()
            })
        }
    }
}

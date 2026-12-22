use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::value::RawValue;

use crate::client::Client;
use crate::error::{Error, Result};
use crate::request::{object_bytes, Body};
use crate::CmdState;

/// Commands accepted in one REST v3 batch. REST 3.0 documentation does not
/// publish a limit; the SDK keeps the REST v1 value and checks it locally.
pub const MAX_BATCH_V3_COMMANDS: usize = 50;

static NEXT_PLAN: AtomicU64 = AtomicU64::new(1);

/// Position of one command in a [BatchV3]. Only valid for results of the
/// same batch value; a clone of the batch has its own slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BatchV3Slot {
    plan: u64,
    index: usize,
}

impl BatchV3Slot {
    /// Zero-based position in the request and in the response array.
    pub fn index(&self) -> usize {
        self.index
    }
}

#[derive(Clone)]
struct Command {
    method: Arc<str>,
    query: Vec<u8>,
}

/// An ordered REST v3 batch: one request whose body is the JSON array
/// `[{"method":…,"query":{…}}, …]` and whose `result` is an array in the
/// same order.
///
/// REST v3 reports no per-command errors. When any command is rejected, the
/// portal answers the whole request with an error and no results, so it is
/// unknown which commands ran. [Client::call_batch_v3] therefore never
/// replays a batch after an uncertain outcome (see `docs/batch-v3-probe.md`).
pub struct BatchV3 {
    plan: u64,
    cmds: Vec<Command>,
}

/// A clone is a separate batch: it receives a new identity, so a
/// [BatchV3Slot] from one copy is refused by results of the other even when
/// both still hold the same commands.
impl Clone for BatchV3 {
    fn clone(&self) -> Self {
        Self {
            cmds: self.cmds.clone(),
            ..Self::new()
        }
    }
}

impl Default for BatchV3 {
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for BatchV3 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BatchV3")
            .field("len", &self.cmds.len())
            .finish_non_exhaustive()
    }
}

impl BatchV3 {
    /// Create an empty batch.
    pub fn new() -> Self {
        Self {
            plan: NEXT_PLAN.fetch_add(1, Ordering::Relaxed),
            cmds: Vec::new(),
        }
    }

    /// Append a command. `query` must serialize to a JSON object or `null`;
    /// its key order is kept, which matters for REST v3 `order`.
    /// Fails without changing the batch on an invalid method name, a nested
    /// batch or more than [MAX_BATCH_V3_COMMANDS] commands.
    pub fn add<P: Serialize + ?Sized>(&mut self, method: &str, query: &P) -> Result<BatchV3Slot> {
        crate::endpoint::validate_method(method)?;
        if method.eq_ignore_ascii_case("batch") {
            return Err(Error::Batch("nested batch is not supported".into()));
        }
        if self.cmds.len() >= MAX_BATCH_V3_COMMANDS {
            return Err(Error::Batch(format!(
                "REST v3 batch holds at most {MAX_BATCH_V3_COMMANDS} commands"
            )));
        }
        let query = object_bytes(query)?;
        self.cmds.push(Command {
            method: method.into(),
            query,
        });
        Ok(BatchV3Slot {
            plan: self.plan,
            index: self.cmds.len() - 1,
        })
    }

    /// Number of commands.
    pub fn len(&self) -> usize {
        self.cmds.len()
    }

    /// Whether there are no commands to send.
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }

    fn body(&self) -> Vec<u8> {
        let mut body = b"[".to_vec();
        for (i, cmd) in self.cmds.iter().enumerate() {
            if i != 0 {
                body.push(b',');
            }
            body.extend_from_slice(br#"{"method":"#);
            serde_json::to_writer(&mut body, &*cmd.method).expect("string");
            body.extend_from_slice(br#","query":"#);
            body.extend_from_slice(&cmd.query);
            body.push(b'}');
        }
        body.push(b']');
        body
    }
}

#[derive(Clone)]
enum Outcome {
    Success(Box<RawValue>),
    Unknown,
    NotSent,
}

/// Results of a [BatchV3] by position.
///
/// A successful [Client::call_batch_v3] holds a result for every command.
/// Inside [Error::BatchV3] the commands are [CmdState::Unknown] after a request
/// was attempted, or [CmdState::NotSent] when it failed before HTTP.
#[derive(Clone)]
#[must_use]
pub struct BatchV3Result {
    plan: u64,
    methods: Vec<Arc<str>>,
    outcomes: Vec<Outcome>,
}

impl fmt::Debug for BatchV3Result {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BatchV3Result")
            .field("len", &self.outcomes.len())
            .field("complete", &self.is_complete())
            .finish_non_exhaustive()
    }
}

impl BatchV3Result {
    fn new(batch: &BatchV3, outcome: Outcome) -> Self {
        Self::with_outcomes(batch, vec![outcome; batch.cmds.len()])
    }

    fn with_outcomes(batch: &BatchV3, outcomes: Vec<Outcome>) -> Self {
        Self {
            plan: batch.plan,
            methods: batch.cmds.iter().map(|c| c.method.clone()).collect(),
            outcomes,
        }
    }

    fn entry(&self, slot: BatchV3Slot) -> Result<&Outcome> {
        if slot.plan != self.plan {
            return Err(Error::Batch("slot belongs to another batch".into()));
        }
        self.outcomes
            .get(slot.index)
            .ok_or_else(|| Error::Batch("no such command".into()))
    }

    /// Number of commands, equal to the batch length.
    pub fn len(&self) -> usize {
        self.outcomes.len()
    }

    /// Whether the batch had no commands.
    pub fn is_empty(&self) -> bool {
        self.outcomes.is_empty()
    }

    /// True when every command has a confirmed result.
    pub fn is_complete(&self) -> bool {
        self.outcomes
            .iter()
            .all(|o| matches!(o, Outcome::Success(_)))
    }

    /// Command states in submission order: only `Success`, `Unknown` or `NotSent`.
    pub fn states(&self) -> impl ExactSizeIterator<Item = CmdState> + '_ {
        self.outcomes.iter().map(|o| match o {
            Outcome::Success(_) => CmdState::Success,
            Outcome::Unknown => CmdState::Unknown,
            Outcome::NotSent => CmdState::NotSent,
        })
    }

    /// State of one command. Fails for a slot of another batch.
    pub fn state(&self, slot: BatchV3Slot) -> Result<CmdState> {
        Ok(match self.entry(slot)? {
            Outcome::Success(_) => CmdState::Success,
            Outcome::Unknown => CmdState::Unknown,
            Outcome::NotSent => CmdState::NotSent,
        })
    }

    /// Raw `result` element of a successful command.
    pub fn get(&self, slot: BatchV3Slot) -> Result<&RawValue> {
        match self.entry(slot)? {
            Outcome::Success(raw) => Ok(raw),
            Outcome::Unknown => Err(Error::Batch("command outcome is unknown".into())),
            Outcome::NotSent => Err(Error::Batch("command was not sent".into())),
        }
    }

    /// Decode the result of a successful command.
    pub fn decode<T: DeserializeOwned>(&self, slot: BatchV3Slot) -> Result<T> {
        let raw = self.get(slot)?;
        serde_json::from_str(raw.get()).map_err(|source| Error::Decode {
            method: self.methods[slot.index].to_string(),
            source: source.into(),
        })
    }
}

impl Client {
    /// Run a [BatchV3] as one REST v3 request. The SDK never resends it.
    ///
    /// Checked before HTTP: a REST v3 client (webhook `/rest/api/…` or
    /// [Client::from_session_v3]), at least one command. An OAuth token is
    /// sent as `Authorization: Bearer`, because the array body has no room
    /// for `auth`.
    ///
    /// Any failure returns [Error::BatchV3] with the original error in
    /// `source`. Every command is [CmdState::NotSent] when the request was
    /// never sent (for example an invalid token header, a failed OAuth
    /// session or a zero call timeout) and [CmdState::Unknown] otherwise:
    /// a whole-batch REST error, a transport failure or a result array of
    /// the wrong length. This includes `QUERY_LIMIT_EXCEEDED` and
    /// `expired_token`, because the portal may check them per command after
    /// earlier commands have written. The caller decides whether to resend.
    ///
    /// After `expired_token` an OAuth session rotates the token before this
    /// call returns, so the next call uses the new token. A failed rotation
    /// surfaces on the next call as [Error::OAuth].
    pub async fn call_batch_v3(&self, batch: &BatchV3) -> Result<BatchV3Result> {
        if !self.is_v3() {
            return Err(Error::V1Unsupported("call_batch_v3"));
        }
        if batch.is_empty() {
            return Err(Error::Batch("empty batch".into()));
        }
        let mut attempts = 0;
        let response = self
            .execute_counted("batch", Body::BatchV3(batch.body()), false, &mut attempts)
            .await
            .and_then(|env| env.validate_metadata())
            .and_then(|env| results(&env.result, batch.len()));
        match response {
            Ok(values) => {
                let outcomes = values.into_iter().map(Outcome::Success).collect();
                Ok(BatchV3Result::with_outcomes(batch, outcomes))
            }
            Err(source) => {
                // Attempts count only requests handed to the HTTP client:
                // endpoint, session, deadline and header errors come first.
                let state = if attempts > 0 {
                    Outcome::Unknown
                } else {
                    Outcome::NotSent
                };
                Err(Error::BatchV3 {
                    partial: Box::new(BatchV3Result::new(batch, state)),
                    source: Box::new(source),
                })
            }
        }
    }
}

// Exactly one element per command. REST v3 documents no per-command
// errors, so an element whose top-level `error` or `error_description` is
// not null is refused: it would neither prove success nor identify a failure.
fn results(raw: &RawValue, expected: usize) -> Result<Vec<Box<RawValue>>> {
    let values: Vec<Box<RawValue>> = serde_json::from_str(raw.get())
        .map_err(|_| Error::Protocol("expected a REST v3 batch result array"))?;
    if values.len() != expected {
        return Err(Error::Protocol("REST v3 batch result count mismatch"));
    }
    for value in &values {
        let mut error = false;
        if value.get().trim_start().starts_with('{') {
            crate::response::visit_fields(value.get().as_bytes(), |key, raw| {
                error |= (key == "error" || key == "error_description") && raw.get() != "null";
            })
            .map_err(|_| Error::Protocol("invalid REST v3 batch result"))?;
        }
        if error {
            return Err(Error::Protocol("REST v3 batch result holds an error"));
        }
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn body_is_an_ordered_array() {
        let mut b = BatchV3::new();
        b.add(
            "crm.item.list",
            &json!({"order":{"title":"desc","id":"asc"}}),
        )
        .unwrap();
        b.add("user.current", &()).unwrap();
        assert_eq!(
            String::from_utf8(b.body()).unwrap(),
            r#"[{"method":"crm.item.list","query":{"order":{"title":"desc","id":"asc"}}},{"method":"user.current","query":{}}]"#
        );
    }

    #[test]
    fn invalid_commands_are_refused() {
        let mut b = BatchV3::new();
        for method in ["", "crm.deal.get.json", "a b", "BaTcH", "crm..get"] {
            assert!(b.add(method, &()).is_err(), "{method}");
        }
        assert!(matches!(b.add("crm.deal.get", &[1]), Err(Error::Params(_))));
        for _ in 0..MAX_BATCH_V3_COMMANDS {
            b.add("user.current", &()).unwrap();
        }
        assert!(matches!(b.add("user.current", &()), Err(Error::Batch(_))));
        assert_eq!(b.len(), MAX_BATCH_V3_COMMANDS);
    }

    #[test]
    fn slots_of_another_batch_are_refused() {
        let mut a = BatchV3::new();
        let mut b = BatchV3::new();
        let slot = a.add("user.current", &()).unwrap();
        b.add("user.current", &()).unwrap();
        let result = BatchV3Result::new(&b, Outcome::Unknown);
        assert!(matches!(result.state(slot), Err(Error::Batch(_))));
        let result = BatchV3Result::new(&a, Outcome::NotSent);
        assert_eq!(result.state(slot).unwrap(), CmdState::NotSent);
        // A clone holds the same commands under a new identity.
        let mut clone = a.clone();
        assert_eq!(clone.len(), 1);
        let own = clone.add("profile", &()).unwrap();
        let result = BatchV3Result::new(&clone, Outcome::NotSent);
        assert!(matches!(result.state(slot), Err(Error::Batch(_))));
        assert_eq!(result.state(own).unwrap(), CmdState::NotSent);
        assert_eq!(a.len(), 1);
    }

    #[test]
    fn strict_result_array() {
        let raw = |s: &str| RawValue::from_string(s.into()).unwrap();
        assert_eq!(results(&raw(r#"[1,{"id":2},null]"#), 3).unwrap().len(), 3);
        let nulls = r#"[{"id":1,"error":null,"error_description":null}]"#;
        assert_eq!(results(&raw(nulls), 1).unwrap().len(), 1);
        for (body, n) in [
            ("[1]", 2),
            ("[1,2,3]", 2),
            (r#"{"0":1,"1":2}"#, 2),
            (r#"[1,{"error":"X"}]"#, 2),
            (r#"[{"error_description":"X"}]"#, 1),
        ] {
            assert!(matches!(results(&raw(body), n), Err(Error::Protocol(_))));
        }
    }
}

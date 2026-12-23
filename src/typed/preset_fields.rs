//! REST v1 fields of CRM requisite presets. Use [Client::preset_fields].
//! Field IDs are scoped to a preset. REST v3 preset projections omit them.

use std::{collections::HashSet, fmt};

use serde::de::{
    value::SeqAccessDeserializer, DeserializeOwned, Error as _, MapAccess, SeqAccess, Visitor,
};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, value::RawValue, Value};

pub use super::requisites::{Field, Fields, SortIndex, YesNo};
use crate::{response::object, CallOptions, CallResult, Client, Error, Id, Result};

/// A field within one specific requisite preset.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PresetFieldKey {
    /// Parent preset, sent as `preset.ID`.
    pub preset_id: Id,
    /// Field ID within this preset, sent as the top-level `ID`.
    pub id: Id,
}

impl PresetFieldKey {
    /// Identify a configured field by preset ID and field ID, in that order.
    pub fn new(preset_id: Id, id: Id) -> Self {
        Self { preset_id, id }
    }
}

record! {
    /// A configured field. An empty title requests the standard label.
    PresetField, false, {
        id: Id => "ID",
        field_name: String => "FIELD_NAME",
        field_title: String => "FIELD_TITLE",
        sort: SortIndex => "SORT",
        in_short_list: YesNo => "IN_SHORT_LIST",
    }
}

/// The codes that can still be added to a preset, in server order.
#[derive(Clone)]
#[non_exhaustive]
pub struct AvailableFields {
    /// Standard and custom requisite field codes.
    pub codes: Vec<String>,
    /// Original JSON array, which can include portal-specific field names.
    pub raw: Box<RawValue>,
}

impl fmt::Debug for AvailableFields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AvailableFields")
            .field("len", &self.codes.len())
            .finish_non_exhaustive()
    }
}

/// Fields shared by creation and update. Unset optional properties are omitted.
#[derive(Clone, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct FieldValues {
    /// Requisite field code, required even when changing only the title.
    pub field_name: String,
    /// Override the standard title. An empty string resets the override.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_title: Option<String>,
    /// Sort index, including zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// Legacy short-list flag, retained for compatibility.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_short_list: Option<YesNo>,
}

impl FieldValues {
    /// Supply a code from [PresetFields::available_to_add] or the current field.
    pub fn new(field_name: impl Into<String>) -> Self {
        Self {
            field_name: field_name.into(),
            field_title: None,
            sort: None,
            in_short_list: None,
        }
    }
}

impl fmt::Debug for FieldValues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FieldValues").finish_non_exhaustive()
    }
}

fn valid_code(name: &str) -> bool {
    matches!(name.split_once('_'), Some(("RQ" | "UF", suffix))
        if !suffix.is_empty() && suffix.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_'))
}

fn decode<T: DeserializeOwned>(response: &CallResult, reason: &'static str) -> Result<T> {
    response.decode().map_err(|_| Error::Protocol(reason))
}

impl PresetField {
    fn checked_id(&self, preset_id: Id) -> Result<Id> {
        let id = self
            .id
            .filter(|id| id.get() > 0)
            .ok_or(Error::Protocol("missing or invalid preset field ID"))?;
        if !self.field_name.as_deref().is_some_and(valid_code) {
            return Err(Error::Protocol("invalid preset field code"));
        }
        // The response normally omits the parent. Reject contradictory identities.
        let fields = object(&self.raw, &mut None)
            .ok_or(Error::Protocol("expected a preset field object"))?;
        if fields.contains_key("id")
            || fields.get("PRESET_ID").is_some_and(|value| {
                value.and_then(|v| serde_json::from_str::<Id>(v.get()).ok()) != Some(preset_id)
            })
        {
            return Err(Error::Protocol("conflicting preset field identity"));
        }
        Ok(id)
    }
}

// PHP preserves holes after deletion. Numeric object keys are positions,
// not field IDs. A HashMap would discard repeats and the supplied order.
struct Rows;

impl<'de> Visitor<'de> for Rows {
    type Value = Vec<PresetField>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an array or sparse object of preset fields")
    }

    fn visit_seq<S: SeqAccess<'de>>(self, seq: S) -> Result<Self::Value, S::Error> {
        Vec::deserialize(SeqAccessDeserializer::new(seq))
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut positions = HashSet::new();
        let mut rows = Vec::new();
        while let Some((position, row)) = map.next_entry::<String, PresetField>()? {
            if position.is_empty()
                || !position.bytes().all(|b| b.is_ascii_digit())
                || (position.starts_with('0') && position.len() > 1)
                || !positions.insert(position)
            {
                return Err(M::Error::custom(
                    "invalid or repeated preset field position",
                ));
            }
            rows.push(row);
        }
        Ok(rows)
    }
}

/// REST v1 operations on fields configured in a requisite preset.
pub struct PresetFields<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 requisite preset fields.
    pub fn preset_fields(&self) -> PresetFields<'_> {
        PresetFields(self)
    }
}

impl PresetFields<'_> {
    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.0)
    }

    /// Read the direct map of field descriptions.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.requisite.preset.field.fields";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let entries = object(&response.result, &mut None)
            .ok_or(Error::Protocol("expected preset field descriptions"))?;
        entries
            .into_iter()
            .map(|(name, raw)| {
                let raw = raw.ok_or(Error::Protocol("duplicate preset field description"))?;
                let field: Field = serde_json::from_str(raw.get())
                    .map_err(|_| Error::Protocol("invalid preset field description"))?;
                if name.trim().is_empty()
                    || matches!(&*name, "fields" | "result")
                    || field
                        .field_type
                        .as_deref()
                        .is_none_or(|kind| kind.trim().is_empty())
                {
                    return Err(Error::Protocol("invalid preset field metadata"));
                }
                Ok((name.into_owned(), field))
            })
            .collect()
    }

    /// Read all codes still available for this preset without pagination.
    pub async fn available_to_add(&self, preset_id: Id) -> Result<AvailableFields> {
        const METHOD: &str = "crm.requisite.preset.field.availabletoadd";
        let response = self
            .v1(METHOD)?
            .call_opts(
                METHOD,
                &params(preset_id, None, None)?,
                CallOptions::idempotent(),
            )
            .await?;
        let codes: Vec<String> = decode(&response, "expected available field codes")?;
        complete(&response, codes.len())?;
        let mut seen = HashSet::new();
        if codes
            .iter()
            .any(|code| !valid_code(code) || !seen.insert(code))
        {
            return Err(Error::Protocol("invalid or repeated available field code"));
        }
        Ok(AvailableFields {
            codes,
            raw: response.result,
        })
    }

    /// Read one configured field and check its ID. Legacy v1 operation.
    pub async fn get(&self, key: PresetFieldKey) -> Result<PresetField> {
        const METHOD: &str = "crm.requisite.preset.field.get";
        let response = self
            .v1(METHOD)?
            .call_opts(
                METHOD,
                &params(key.preset_id, Some(key.id), None)?,
                CallOptions::idempotent(),
            )
            .await?;
        let row: PresetField = decode(&response, "expected a configured preset field")?;
        if row.checked_id(key.preset_id)? != key.id {
            return Err(Error::Protocol("unexpected preset field ID"));
        }
        Ok(row)
    }

    /// Read all configured fields in response order. Legacy v1 operation.
    pub async fn list(&self, preset_id: Id) -> Result<Vec<PresetField>> {
        const METHOD: &str = "crm.requisite.preset.field.list";
        let response = self
            .v1(METHOD)?
            .call_opts(
                METHOD,
                &params(preset_id, None, None)?,
                CallOptions::idempotent(),
            )
            .await?;
        let rows = serde_json::Deserializer::from_str(response.result.get())
            .deserialize_any(Rows)
            .map_err(|_| Error::Protocol("invalid preset field collection"))?;
        complete(&response, rows.len())?;
        let mut ids = HashSet::new();
        for row in &rows {
            if !ids.insert(row.checked_id(preset_id)?) {
                return Err(Error::Protocol("duplicate preset field ID"));
            }
        }
        Ok(rows)
    }

    /// Add an existing requisite field to the preset and return its local ID.
    pub async fn add(&self, preset_id: Id, fields: &FieldValues) -> Result<Id> {
        const METHOD: &str = "crm.requisite.preset.field.add";
        let response = self
            .v1(METHOD)?
            .call(METHOD, &params(preset_id, None, Some(fields))?)
            .await?;
        let id: Id = decode(&response, "expected a preset field ID")?;
        if id.get() == 0 {
            return Err(Error::Protocol("expected a positive preset field ID"));
        }
        Ok(id)
    }

    /// Update one field. Send its current code even if only changing the title.
    pub async fn update(&self, key: PresetFieldKey, fields: &FieldValues) -> Result<bool> {
        const METHOD: &str = "crm.requisite.preset.field.update";
        let response = self
            .v1(METHOD)?
            .call(METHOD, &params(key.preset_id, Some(key.id), Some(fields))?)
            .await?;
        decode(&response, "expected a preset field update boolean")
    }

    /// Remove one field from the preset and return the server's boolean.
    pub async fn delete(&self, key: PresetFieldKey) -> Result<bool> {
        const METHOD: &str = "crm.requisite.preset.field.delete";
        let response = self
            .v1(METHOD)?
            .call(METHOD, &params(key.preset_id, Some(key.id), None)?)
            .await?;
        decode(&response, "expected a preset field delete boolean")
    }
}

fn params(preset_id: Id, id: Option<Id>, fields: Option<&FieldValues>) -> Result<Value> {
    if preset_id.get() == 0 || id == Some(Id(0)) {
        return Err(Error::Params(
            "expected positive preset and field IDs".into(),
        ));
    }
    let mut body = json!({"preset":{"ID":preset_id}});
    if let Some(id) = id {
        body["ID"] = json!(id);
    }
    if let Some(fields) = fields {
        // Only writes use the CRM user-field limit. valid_code accepts ASCII only.
        let name = &fields.field_name;
        if !valid_code(name) || (name.starts_with("UF_CRM_") && name.len() > 50) {
            return Err(Error::Params("invalid preset FIELD_NAME".into()));
        }
        body["fields"] = json!(fields);
    }
    Ok(body)
}

fn complete(response: &CallResult, len: usize) -> Result<()> {
    if response.next.is_some() || response.total.is_some_and(|total| total != len as u64) {
        return Err(Error::Protocol("incomplete preset field collection"));
    }
    Ok(())
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-preset-fields.md")]
struct PresetFieldsGuide;

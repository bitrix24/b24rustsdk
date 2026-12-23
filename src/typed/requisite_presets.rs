//! REST v1 requisite presets for compatibility. See [Client::requisite_presets].
//! The v1 fields, get and list routes are deprecated. The v3 owner-specific
//! presets have a different response shape and do not accept v1 filters.

use std::collections::HashSet;

use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Map, Value};

pub use super::addresses::REQUISITE;
pub use super::requisites::{
    Direction, EntityTypeId, Field, Fields, ListParams, Order, Sort, SortIndex, YesNo,
};
use crate::{lookup, CallOptions, CallResult, Client, Error, Id, Result};

// The same field codes apply to select, order and the operand of a filter.
macro_rules! preset_columns {
    ($($field:ident: $ty:ty => $key:literal),+ $(,)?) => {
        record! {
            /// A template for a requisite, or a projection from a single list page.
            Preset, false, { $($field: $ty => $key,)+ }
        }

        fn column(key: &str) -> bool {
            matches!(key, $($key)|+)
        }
    };
}

preset_columns! {
    id: Id => "ID",
    entity_type_id: EntityTypeId => "ENTITY_TYPE_ID",
    country_id: Id => "COUNTRY_ID",
    date_create: String => "DATE_CREATE",
    date_modify: String => "DATE_MODIFY",
    created_by_id: Id => "CREATED_BY_ID",
    modify_by_id: Id => "MODIFY_BY_ID",
    name: String => "NAME",
    xml_id: String => "XML_ID",
    active: YesNo => "ACTIVE",
    sort: SortIndex => "SORT",
}

record! {
    /// A preset country. Use its numeric ID as COUNTRY_ID, not its ISO code.
    Country, false, {
        id: Id => "ID",
        code: String => "CODE",
        title: String => "TITLE",
    }
}

/// One page in server order, with pagination from the outer REST envelope.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Presets in the requested projection.
    pub presets: Vec<Preset>,
    /// Offset to send as `start` for the next page, when supplied.
    pub next: Option<u64>,
    /// Number of matches, when counted.
    pub total: Option<u64>,
}

write_fields! {
    /// Writable preset fields. NAME is required for both add and update.
    /// Only the six documented field codes are accepted, including in `extra`.
    PresetFields {
        entity_type_id: EntityTypeId => "ENTITY_TYPE_ID",
        country_id: Id => "COUNTRY_ID",
        name: String => "NAME",
        xml_id: String => "XML_ID",
        active: YesNo => "ACTIVE",
        sort: i64 => "SORT",
    }
}

impl PresetFields {
    /// Prepare a new preset for a country returned by [RequisitePresets::countries].
    pub fn new(country_id: Id, name: impl Into<String>) -> Self {
        Self {
            entity_type_id: Some(REQUISITE),
            country_id: Some(country_id),
            name: Some(name.into()),
            ..Default::default()
        }
    }

    fn checked(&self, creating: bool) -> Result<Map<String, Value>> {
        let fields = self.values();
        if fields
            .get("NAME")
            .and_then(Value::as_str)
            .is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::Params("expected a nonblank preset NAME".into()));
        }
        if creating && !(fields.contains_key("ENTITY_TYPE_ID") && fields.contains_key("COUNTRY_ID"))
        {
            return Err(Error::Params("missing preset type or country".into()));
        }
        for (key, value) in &fields {
            let valid = match key.as_str() {
                "NAME" => true,
                "ENTITY_TYPE_ID" => {
                    creating && EntityTypeId::deserialize(value).ok() == Some(REQUISITE)
                }
                "COUNTRY_ID" => creating && Id::deserialize(value).is_ok_and(|id| id.get() > 0),
                "XML_ID" => value
                    .as_str()
                    .is_some_and(|s| !s.trim_start().starts_with("#CRM_REQUISITE_PRESET_DEF_")),
                "ACTIVE" => YesNo::deserialize(value).is_ok(),
                "SORT" => value.is_i64(),
                _ => false,
            };
            if !valid {
                return Err(Error::Params("invalid or immutable preset field".into()));
            }
        }
        Ok(fields)
    }
}

fn check_list(params: &ListParams) -> Result<(bool, Option<Id>)> {
    let select = params.select.as_deref().unwrap_or_default();
    if select.iter().any(|key| key != "*" && !column(key))
        || params.order.0.iter().any(|sort| !column(&sort.field))
    {
        return Err(Error::Params(
            "invalid preset selection or sort field".into(),
        ));
    }
    let mut exact_id = None;
    for (key, value) in params.filter.iter().flatten() {
        let (op, field) = key.split_at(
            key.find(|c: char| c.is_ascii_alphabetic())
                .unwrap_or(key.len()),
        );
        let valid = match op {
            "@" | "!@" => value.is_array(),
            "" | "=" | "!" | "!=" | ">" | "<" | ">=" | "<=" | "%" | "=%" | "%=" | "!%" | "!=%"
            | "!%=" => !value.is_object(),
            _ => false,
        };
        if !valid || !column(field) {
            return Err(Error::Params("invalid preset filter".into()));
        }
        if field == "ID" && matches!(op, "" | "=" | "@" | "!@") {
            let parse = |v: &Value| {
                Id::deserialize(v).map_err(|_| Error::Params("invalid preset filter ID".into()))
            };
            if let Some(values) = value.as_array() {
                for member in values {
                    parse(member)?;
                }
            } else {
                // Only scalar ID and =ID constrain the row to one known identity.
                let id = parse(value)?;
                if exact_id.replace(id).is_some_and(|prev| prev != id) {
                    return Err(Error::Params("conflicting preset ID filters".into()));
                }
            }
        }
    }
    let needs_id = select.is_empty() || select.iter().any(|key| key == "ID" || key == "*");
    Ok((needs_id, exact_id))
}

// A projection can omit ID, but cannot substitute a nested response or a
// second spelling of the row identity. Preserve unrelated keys in raw.
fn check_row(raw: &serde_json::value::RawValue) -> Result<()> {
    let conflict = lookup::any_key(raw, |key| {
        matches!(
            key,
            "id" | "item" | "items" | "preset" | "presets" | "result"
        )
    })?
    .ok_or(Error::Protocol("expected a preset row"))?;
    if conflict {
        return Err(Error::Protocol("conflicting preset response members"));
    }
    Ok(())
}

impl Preset {
    fn check(&self, needs_id: bool) -> Result<()> {
        check_row(&self.raw)?;
        if (needs_id && self.id.is_none())
            || self.id == Some(Id(0))
            || self.country_id == Some(Id(0))
            || self.entity_type_id.is_some_and(|id| id != REQUISITE)
        {
            return Err(Error::Protocol("invalid preset identity"));
        }
        Ok(())
    }
}

fn decode<T: DeserializeOwned>(response: &CallResult) -> Result<T> {
    response
        .decode()
        .map_err(|_| Error::Protocol("invalid requisite preset result"))
}

/// REST v1 methods for managing CRM requisite presets.
pub struct RequisitePresets<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 requisite preset calls.
    pub fn requisite_presets(&self) -> RequisitePresets<'_> {
        RequisitePresets(self)
    }
}

impl RequisitePresets<'_> {
    fn v1(&self, method: &'static str, id: Option<Id>) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        if id == Some(Id(0)) {
            return Err(Error::Params("expected a positive preset ID".into()));
        }
        Ok(self.0)
    }

    /// Read the direct field description map of a preset, not its form entries.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.requisite.preset.fields";
        let response = self
            .v1(METHOD, None)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        // Detect duplicate field names before decoding into a map.
        if response.keys()?.is_none_or(|keys| keys.is_empty()) {
            return Err(Error::Protocol("expected a preset field map"));
        }
        let fields: Fields = decode(&response)?;
        for (name, field) in &fields {
            if name.trim().is_empty()
                || matches!(name.as_str(), "fields" | "result")
                || field
                    .field_type
                    .as_deref()
                    .is_none_or(|kind| kind.trim().is_empty())
            {
                return Err(Error::Protocol("invalid preset field description"));
            }
        }
        Ok(fields)
    }

    /// Read one preset and verify that its ID matches the requested ID.
    pub async fn get(&self, id: Id) -> Result<Preset> {
        const METHOD: &str = "crm.requisite.preset.get";
        let response = self
            .v1(METHOD, Some(id))?
            .call_opts(METHOD, &json!({"id":id}), CallOptions::idempotent())
            .await?;
        let preset: Preset = decode(&response)?;
        preset.check(true)?;
        if preset.id != Some(id) {
            return Err(Error::Protocol("unexpected preset ID"));
        }
        Ok(preset)
    }

    /// Read one page. Only explicit selections without ID or * may omit the ID.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.requisite.preset.list";
        let client = self.v1(METHOD, None)?;
        let (needs_id, exact_id) = check_list(params)?;
        let response = client
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let presets: Vec<Preset> = decode(&response)?;
        let mut ids = HashSet::new();
        for row in &presets {
            row.check(needs_id)?;
            if row
                .id
                .zip(exact_id)
                .is_some_and(|(id, expected)| id != expected)
            {
                return Err(Error::Protocol("preset ID conflicts with list filter"));
            }
            if row.id.is_some_and(|id| !ids.insert(id)) {
                return Err(Error::Protocol("duplicate preset ID"));
            }
        }
        Ok(ListResult {
            presets,
            next: response.next,
            total: response.total,
        })
    }

    /// List country IDs, ISO two-letter codes and localized titles in server order.
    pub async fn countries(&self) -> Result<Vec<Country>> {
        const METHOD: &str = "crm.requisite.preset.countries";
        let response = self
            .v1(METHOD, None)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let countries: Vec<Country> = decode(&response)?;
        let mut ids = HashSet::new();
        let mut codes = HashSet::new();
        for country in &countries {
            check_row(&country.raw)?;
            if country.id.is_none_or(|id| id.get() == 0 || !ids.insert(id))
                || country.code.as_deref().is_none_or(|code| {
                    code.len() != 2
                        || !code.bytes().all(|c| c.is_ascii_uppercase())
                        || !codes.insert(code)
                })
                || country.title.as_deref().is_none_or(|s| s.trim().is_empty())
            {
                return Err(Error::Protocol("invalid or duplicate preset country"));
            }
        }
        Ok(countries)
    }

    /// Create a preset and return its positive ID.
    pub async fn add(&self, fields: &PresetFields) -> Result<Id> {
        const METHOD: &str = "crm.requisite.preset.add";
        let client = self.v1(METHOD, None)?;
        let fields = fields.checked(true)?;
        let response = client.call(METHOD, &json!({"fields":fields})).await?;
        let id: Id = decode(&response)?;
        if id == Id(0) {
            return Err(Error::Protocol("expected a positive new preset ID"));
        }
        Ok(id)
    }

    /// Update a preset by ID. Preserve the server's boolean, including false.
    pub async fn update(&self, id: Id, fields: &PresetFields) -> Result<bool> {
        const METHOD: &str = "crm.requisite.preset.update";
        let client = self.v1(METHOD, Some(id))?;
        let fields = fields.checked(false)?;
        let response = client
            .call(METHOD, &json!({"id":id,"fields":fields}))
            .await?;
        decode(&response)
    }

    /// Delete a preset by ID and return the server's boolean.
    pub async fn delete(&self, id: Id) -> Result<bool> {
        const METHOD: &str = "crm.requisite.preset.delete";
        let response = self
            .v1(METHOD, Some(id))?
            .call(METHOD, &json!({"id":id}))
            .await?;
        decode(&response)
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-requisite-presets-v1.md")]
struct RequisitePresetsGuide;

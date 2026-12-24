//! REST v1 definitions of CRM requisite user fields. See [Client::requisite_userfields].
//! To assign a field to a template, use [Client::preset_fields].

use std::{
    collections::{BTreeMap, HashSet},
    fmt,
};

use serde::{de::DeserializeOwned, Deserialize, Serialize, Serializer};
use serde_json::{json, value::RawValue, Map, Value};

pub use super::requisites::{Direction, Order, Sort, SortIndex, YesNo};
use crate::{lookup, CallOptions, CallResult, Client, Error, Id, Result};

const ENTITY: &str = "CRM_REQUISITE";
const PREFIX: &str = "UF_CRM_";

/// A single caption or translations keyed by language code.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum Label {
    /// One caption for all languages on write, or the requested language on list.
    Text(String),
    /// Translations, as returned by get.
    Localized(BTreeMap<String, String>),
}

record! {
    /// A stored enumeration option. Only list normally supplies XML_ID.
    EnumItem, false, {
        id: Id => "ID",
        value: String => "VALUE",
        sort: SortIndex => "SORT",
        def: YesNo => "DEF",
        xml_id: String => "XML_ID",
        user_field_id: Id => "USER_FIELD_ID",
    }
}

record! {
    /// A field definition. The stored SHOW_FILTER mode differs from the write flag.
    UserField, false, {
        id: Id => "ID",
        entity_id: String => "ENTITY_ID",
        field_name: String => "FIELD_NAME",
        user_type_id: String => "USER_TYPE_ID",
        xml_id: String => "XML_ID",
        sort: SortIndex => "SORT",
        multiple: YesNo => "MULTIPLE",
        mandatory: YesNo => "MANDATORY",
        show_filter: String => "SHOW_FILTER",
        show_in_list: YesNo => "SHOW_IN_LIST",
        edit_in_list: YesNo => "EDIT_IN_LIST",
        is_searchable: YesNo => "IS_SEARCHABLE",
        edit_form_label: Label => "EDIT_FORM_LABEL",
        list_column_label: Label => "LIST_COLUMN_LABEL",
        list_filter_label: Label => "LIST_FILTER_LABEL",
        error_message: Label => "ERROR_MESSAGE",
        help_message: Label => "HELP_MESSAGE",
        list: Vec<EnumItem> => "LIST",
        settings: Value => "SETTINGS",
    }
}

write_fields! {
    /// Create an option with VALUE, or modify an existing option by ID on update.
    EnumValue {
        id: Id => "ID",
        value: String => "VALUE",
        sort: i64 => "SORT",
        def: YesNo => "DEF",
        xml_id: String => "XML_ID",
        del: YesNo => "DEL",
    }
}

impl EnumValue {
    /// Add a new option without supplying an ID.
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value: Some(value.into()),
            ..Self::default()
        }
    }

    /// Explicitly remove an existing option during update.
    pub fn remove(id: Id) -> Self {
        Self {
            id: Some(id),
            del: Some(YesNo::Yes),
            ..Self::default()
        }
    }
}

impl Serialize for EnumValue {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.view().serialize(serializer)
    }
}

write_fields! {
    /// Fields to create or patch. The name, type and multiplicity are creation-only.
    /// Use settings for type-specific keys and extra for additional field properties.
    FieldValues {
        field_name: String => "FIELD_NAME",
        user_type_id: String => "USER_TYPE_ID",
        label: String => "LABEL",
        xml_id: String => "XML_ID",
        sort: i64 => "SORT",
        multiple: YesNo => "MULTIPLE",
        mandatory: YesNo => "MANDATORY",
        show_filter: YesNo => "SHOW_FILTER",
        show_in_list: YesNo => "SHOW_IN_LIST",
        edit_in_list: YesNo => "EDIT_IN_LIST",
        is_searchable: YesNo => "IS_SEARCHABLE",
        edit_form_label: Label => "EDIT_FORM_LABEL",
        list_column_label: Label => "LIST_COLUMN_LABEL",
        list_filter_label: Label => "LIST_FILTER_LABEL",
        error_message: Label => "ERROR_MESSAGE",
        help_message: Label => "HELP_MESSAGE",
        list: Vec<EnumValue> => "LIST",
        settings: Map<String, Value> => "SETTINGS",
    }
}

/// Stored modes for the exact SHOW_FILTER condition. Writes take [YesNo].
#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum FilterMode {
    /// N.
    #[serde(rename = "N")]
    Hidden,
    /// I.
    #[serde(rename = "I")]
    Exact,
    /// E.
    #[serde(rename = "E")]
    Mask,
    /// S.
    #[serde(rename = "S")]
    Substring,
}

/// Equality conditions only. LANG asks for translated labels in the result.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct Filter {
    /// Positive user field ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Id>,
    /// Full stored code, including UF_CRM_.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_name: Option<String>,
    /// Data type, including portal-specific types.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_type_id: Option<String>,
    /// External code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub xml_id: Option<String>,
    /// Sorting index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// Multiple values allowed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multiple: Option<YesNo>,
    /// Required value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mandatory: Option<YesNo>,
    /// Stored filter mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_filter: Option<FilterMode>,
    /// Visible in lists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub show_in_list: Option<YesNo>,
    /// Editable in lists.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_in_list: Option<YesNo>,
    /// Indexed for search.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_searchable: Option<YesNo>,
    /// Language code for captions.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
}

/// Request the complete collection. This route has no start or select parameter.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// Exact conditions combined with AND.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    /// Sorting keys in priority order.
    #[serde(skip_serializing_if = "empty_order")]
    pub order: Order,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

/// The complete result in server order.
#[derive(Clone)]
#[non_exhaustive]
pub struct ListResult {
    /// Fields matching the filter.
    pub fields: Vec<UserField>,
    /// Count from the envelope, when supplied.
    pub total: Option<u64>,
}

macro_rules! redacted_debug {
    ($($name:ident),+) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )+};
}

redacted_debug!(
    Label,
    EnumValue,
    FieldValues,
    FilterMode,
    Filter,
    ListParams,
    ListResult
);

fn valid_suffix(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// Check the size after the server uppercases and adds or replaces the prefix.
// Send the caller's spelling unchanged. Legacy responses can exceed this limit.
fn valid_new_name(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    let suffix = upper
        .strip_prefix(PREFIX)
        .or_else(|| upper.strip_prefix("UF_"))
        .unwrap_or(&upper);
    valid_suffix(suffix) && suffix.len() + PREFIX.len() <= 50
}

fn stored_name(name: &str) -> bool {
    name.strip_prefix(PREFIX).is_some_and(valid_suffix)
}

fn nonblank(value: &Value) -> bool {
    value.as_str().is_some_and(|s| !s.trim().is_empty())
}

fn check_options(value: &Value, creating: bool) -> Result<()> {
    let invalid = || Error::Params("invalid enumeration option".into());
    let mut ids = HashSet::new();
    let mut codes = HashSet::new();
    for item in value.as_array().ok_or_else(invalid)? {
        let option = item.as_object().ok_or_else(invalid)?;
        for (key, value) in option {
            let canonical = key.trim().to_ascii_uppercase();
            let valid = match canonical.as_str() {
                "" | "USER_FIELD_ID" => false,
                "ID" => {
                    !creating
                        && Id::deserialize(value).is_ok_and(|id| id.get() > 0 && ids.insert(id))
                }
                "DEL" => !creating && YesNo::deserialize(value).is_ok(),
                "DEF" => YesNo::deserialize(value).is_ok(),
                "VALUE" => nonblank(value),
                "SORT" => value.is_i64(),
                "XML_ID" => value
                    .as_str()
                    .is_some_and(|s| s.is_empty() || codes.insert(s)),
                _ => continue,
            };
            if !valid || key != &canonical {
                return Err(invalid());
            }
        }
        if !option.contains_key("ID") && (!option.contains_key("VALUE") || item["DEL"] == "Y") {
            return Err(invalid());
        }
    }
    Ok(())
}

impl FieldValues {
    /// Set the two required fields for creation. The server supplies UF_CRM_.
    pub fn new(name: impl Into<String>, user_type_id: impl Into<String>) -> Self {
        Self {
            field_name: Some(name.into()),
            user_type_id: Some(user_type_id.into()),
            ..Self::default()
        }
    }

    fn checked(&self, creating: bool) -> Result<Map<String, Value>> {
        let fields = self.values();
        let kind = fields.get("USER_TYPE_ID").and_then(Value::as_str);
        if fields.is_empty() || (creating && (kind.is_none() || !fields.contains_key("FIELD_NAME")))
        {
            return Err(Error::Params(
                "missing requisite user field parameters".into(),
            ));
        }
        for (key, value) in &fields {
            let canonical = key.trim().to_ascii_uppercase();
            let valid = match canonical.as_str() {
                "" | "ID" => false,
                "ENTITY_ID" => creating && value == ENTITY,
                "FIELD_NAME" => creating && value.as_str().is_some_and(valid_new_name),
                "USER_TYPE_ID" => creating && nonblank(value),
                "LABEL" => creating && value.is_string(),
                "MULTIPLE" => {
                    creating
                        && YesNo::deserialize(value).is_ok()
                        && !(kind == Some("boolean") && value == "Y")
                }
                "XML_ID" => value.is_string() || value.is_null(),
                "SORT" => value.is_i64(),
                "MANDATORY" | "SHOW_FILTER" | "SHOW_IN_LIST" | "EDIT_IN_LIST" | "IS_SEARCHABLE" => {
                    YesNo::deserialize(value).is_ok()
                }
                "EDIT_FORM_LABEL" | "LIST_COLUMN_LABEL" | "LIST_FILTER_LABEL" | "ERROR_MESSAGE"
                | "HELP_MESSAGE" => {
                    value.is_string()
                        || value.as_object().is_some_and(|labels| {
                            labels
                                .iter()
                                .all(|(lang, text)| !lang.trim().is_empty() && text.is_string())
                        })
                }
                "LIST" => {
                    check_options(value, creating)?;
                    !creating || kind == Some("enumeration")
                }
                "SETTINGS" => {
                    value.is_object()
                        && (creating && kind != Some("string")
                            || value
                                .get("ROWS")
                                .is_none_or(|n| matches!(n.as_u64(), Some(1..=50))))
                }
                _ => continue,
            };
            if !valid || key != &canonical {
                return Err(Error::Params(
                    "invalid or immutable requisite user field property".into(),
                ));
            }
        }
        Ok(fields)
    }
}

impl ListParams {
    fn checked_identity(&self) -> Result<(Option<Id>, Option<&str>)> {
        if self.order.0.iter().any(|sort| {
            !matches!(
                sort.field.as_str(),
                "ID" | "ENTITY_ID" | "FIELD_NAME" | "USER_TYPE_ID" | "XML_ID" | "SORT"
            )
        }) {
            return Err(Error::Params("invalid user field order".into()));
        }
        let Some(filter) = &self.filter else {
            return Ok((None, None));
        };
        if filter.id == Some(Id(0))
            || filter
                .field_name
                .as_deref()
                .is_some_and(|name| !stored_name(name))
            || [&filter.lang, &filter.user_type_id]
                .into_iter()
                .flatten()
                .any(|s| s.trim().is_empty())
        {
            return Err(Error::Params("invalid user field filter".into()));
        }
        Ok((filter.id, filter.field_name.as_deref()))
    }
}

fn checked_id(raw: &RawValue, id: Option<Id>) -> Result<Id> {
    let id = id.filter(|id| id.get() > 0).ok_or(Error::Protocol(
        "missing or invalid user field or option ID",
    ))?;
    if lookup::any_key(raw, |key| {
        matches!(
            key,
            "item" | "items" | "result" | "userfield" | "userfields"
        ) || (key != "ID" && key.trim().eq_ignore_ascii_case("ID"))
    })? != Some(false)
    {
        return Err(Error::Protocol("conflicting user field response members"));
    }
    Ok(id)
}

impl UserField {
    fn check(&self, expected: Option<Id>) -> Result<Id> {
        let id = checked_id(&self.raw, self.id)?;
        if expected.is_some_and(|wanted| id != wanted)
            || self
                .entity_id
                .as_deref()
                .is_some_and(|entity| entity != ENTITY)
            || self
                .field_name
                .as_deref()
                .is_some_and(|name| !stored_name(name))
            || self
                .user_type_id
                .as_deref()
                .is_some_and(|s| s.trim().is_empty())
        {
            return Err(Error::Protocol("unexpected requisite user field identity"));
        }
        let mut seen = HashSet::new();
        for option in self.list.iter().flatten() {
            if !seen.insert(checked_id(&option.raw, option.id)?)
                || option.user_field_id.is_some_and(|parent| parent != id)
            {
                return Err(Error::Protocol("conflicting enumeration option ID"));
            }
        }
        Ok(id)
    }
}

fn decode<T: DeserializeOwned>(response: &CallResult) -> Result<T> {
    response
        .decode()
        .map_err(|_| Error::Protocol("invalid requisite user field result"))
}

/// REST v1 operations on user field definitions for CRM requisites.
pub struct RequisiteUserfields<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 requisite user field methods.
    pub fn requisite_userfields(&self) -> RequisiteUserfields<'_> {
        RequisiteUserfields(self)
    }
}

impl RequisiteUserfields<'_> {
    fn v1(&self, method: &'static str, id: Option<Id>) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        if id == Some(Id(0)) {
            return Err(Error::Params("expected a positive user field ID".into()));
        }
        Ok(self.0)
    }

    /// Create a field and return its positive ID.
    pub async fn add(&self, fields: &FieldValues) -> Result<Id> {
        const METHOD: &str = "crm.requisite.userfield.add";
        let client = self.v1(METHOD, None)?;
        let fields = fields.checked(true)?;
        let response = client.call(METHOD, &json!({"fields":fields})).await?;
        let id: Id = decode(&response)?;
        if id == Id(0) {
            return Err(Error::Protocol("expected a positive new user field ID"));
        }
        Ok(id)
    }

    /// Patch mutable properties. Omitted enumeration options remain unchanged.
    pub async fn update(&self, id: Id, fields: &FieldValues) -> Result<bool> {
        const METHOD: &str = "crm.requisite.userfield.update";
        let client = self.v1(METHOD, Some(id))?;
        let fields = fields.checked(false)?;
        let response = client
            .call(METHOD, &json!({"id":id, "fields":fields}))
            .await?;
        decode(&response)
    }

    /// Read a definition by ID, including labels in all languages.
    pub async fn get(&self, id: Id) -> Result<UserField> {
        const METHOD: &str = "crm.requisite.userfield.get";
        let response = self
            .v1(METHOD, Some(id))?
            .call_opts(METHOD, &json!({"id":id}), CallOptions::idempotent())
            .await?;
        let field: UserField = decode(&response)?;
        field.check(Some(id))?;
        Ok(field)
    }

    /// Read all matching fields and verify the optional count.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.requisite.userfield.list";
        let client = self.v1(METHOD, None)?;
        let (expected_id, expected_name) = params.checked_identity()?;
        let response = client
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let fields: Vec<UserField> = decode(&response)?;
        if response.next.is_some()
            || response
                .total
                .is_some_and(|count| count != fields.len() as u64)
        {
            return Err(Error::Protocol(
                "incomplete requisite user field collection",
            ));
        }
        // A code identifies at most one field even if the server omitted it
        // from the returned rows. Do not synthesize that code in the raw data.
        if expected_name.is_some() && fields.len() > 1 {
            return Err(Error::Protocol(
                "multiple fields for the requested field name",
            ));
        }
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        for field in &fields {
            if !ids.insert(field.check(expected_id)?) {
                return Err(Error::Protocol("duplicate requisite user field ID"));
            }
            if let Some(name) = field.field_name.as_deref() {
                if expected_name.is_some_and(|expected| name != expected) {
                    return Err(Error::Protocol(
                        "user field name conflicts with list filter",
                    ));
                }
                if !names.insert(name) {
                    return Err(Error::Protocol("duplicate requisite user field name"));
                }
            }
        }
        Ok(ListResult {
            fields,
            total: response.total,
        })
    }

    /// Delete a field and its stored values from all requisites.
    pub async fn delete(&self, id: Id) -> Result<bool> {
        const METHOD: &str = "crm.requisite.userfield.delete";
        let response = self
            .v1(METHOD, Some(id))?
            .call(METHOD, &json!({"id":id}))
            .await?;
        decode(&response)
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-requisite-userfields.md")]
struct RequisiteUserfieldsGuide;

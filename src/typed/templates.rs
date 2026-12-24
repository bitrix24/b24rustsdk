//! REST v1 CRM document templates. Access with [`Client::templates`].

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::de::{Error as _, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, value::RawValue, Map, Value};

pub use super::crm::items::{Direction, EntityTypeId, Order, Sort, YesNo};
use crate::{CallOptions, CallResult, Client, Error, Id, Result};

const ADD: &str = "crm.documentgenerator.template.add";
const UPDATE: &str = "crm.documentgenerator.template.update";

/// A template's access codes. List and single-template responses differ.
#[derive(Clone, Deserialize)]
#[serde(untagged)]
#[non_exhaustive]
pub enum Users {
    /// A list projection, e.g. `["U42"]`.
    Codes(Vec<String>),
    /// The object returned by get, add and update, e.g. `{"U42":"U42"}`.
    ByCode(BTreeMap<String, String>),
}

pub use super::SortIndex;

record! {
    /// Template metadata. The download links and original JSON may contain credentials.
    Template, false, {
        id: Id => "id",
        name: String => "name",
        region: String => "region",
        code: String => "code",
        download: String => "download",
        download_machine: String => "downloadMachine",
        active: YesNo => "active",
        module_id: String => "moduleId",
        numerator_id: Id => "numeratorId",
        with_stamps: YesNo => "withStamps",
        users: Users => "users",
        is_deleted: YesNo => "isDeleted",
        sort: SortIndex => "sort",
        entity_type_id: Vec<String> => "entityTypeId",
        create_time: String => "createTime",
        update_time: String => "updateTime",
        timezone: String => "timezone",
        title_pattern: String => "titlePattern",
    }
}

record! {
    /// A computed field. Values may include arrays of options with a boolean `selected`.
    TemplateField, false, {
        title: String => "title",
        value: Value => "value",
        default: Value => "default",
        required: YesNo => "required",
        field_type: String => "type",
        group: Vec<String> => "group",
        chain: String => "chain",
    }
}

/// One `crm.documentgenerator.template.list` page request.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// Add `users` and `entityTypeId` explicitly to select their bindings.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    /// REST v1 conditions, including operator prefixes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Map<String, Value>>,
    /// Sort keys in decreasing priority.
    #[serde(skip_serializing_if = "empty_order")]
    pub order: Order,
    /// Page offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

/// Templates in response order, with the original map key kept separately from the projection.
#[derive(Clone)]
#[non_exhaustive]
pub struct ListResult {
    /// The key is present even if the selection omitted `id`.
    pub templates: Vec<(Id, Template)>,
    /// Offset for the next page, if supplied.
    pub next: Option<u64>,
    /// Number of matches, if supplied.
    pub total: Option<u64>,
}

impl fmt::Debug for ListResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ListResult").finish_non_exhaustive()
    }
}

/// Parameters for computing template fields in a CRM context.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldsParams {
    /// Template ID.
    pub id: Id,
    /// Numeric CRM type, without a category suffix.
    pub entity_type_id: EntityTypeId,
    /// Optional source record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<Id>,
    /// Additional substitutions keyed by field code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Map<String, Value>>,
}

impl FieldsParams {
    /// Compute fields for a template and object type without a source record.
    pub fn new(id: Id, entity_type_id: EntityTypeId) -> Self {
        Self {
            id,
            entity_type_id,
            entity_id: None,
            values: None,
        }
    }
}

/// Computed fields keyed by their template codes.
#[derive(Clone)]
#[non_exhaustive]
pub struct Fields {
    /// Entries from `result.templateFields`.
    pub fields: BTreeMap<String, TemplateField>,
}

impl fmt::Debug for Fields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Fields").finish_non_exhaustive()
    }
}

/// The JSON pair `[filename, base64]` in `fields.file`.
#[derive(Clone, Serialize)]
pub struct TemplateFile(String, String);

impl TemplateFile {
    /// Use standard base64 content without a data URL prefix.
    pub fn new(filename: impl Into<String>, base64: impl Into<String>) -> Self {
        Self(filename.into(), base64.into())
    }

    /// Encode raw file bytes, e.g. a DOCX read from disk, as standard padded base64.
    /// Fails with [`Error::Params`], as `Upload::base64_file` does, if the bytes
    /// are empty, the filename is empty or contains control characters, or the
    /// filename and encoded content exceed 16 MiB, the default `Upload` limit.
    pub fn from_bytes(filename: impl Into<String>, bytes: &[u8]) -> Result<Self> {
        use base64::{engine::general_purpose::STANDARD, Engine};
        let filename = filename.into();
        if bytes.is_empty() || filename.is_empty() || filename.chars().any(char::is_control) {
            return Err(Error::Params("invalid template file".into()));
        }
        base64::encoded_len(bytes.len(), true)
            .and_then(|n| n.checked_add(filename.len()))
            .filter(|&n| n <= crate::UPLOAD_LIMIT)
            .ok_or_else(|| Error::Params("template file exceeds size limit".into()))?;
        Ok(Self(filename, STANDARD.encode(bytes)))
    }
}

impl fmt::Debug for TemplateFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TemplateFile").finish_non_exhaustive()
    }
}

/// JSON fields for creation and partial updates. Omitted fields are not sent.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateFields {
    /// Display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Filename and base64 content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<TemplateFile>,
    /// Document numerator.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numerator_id: Option<Id>,
    /// Region code, e.g. `ru`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    /// Provider codes, including category suffixes such as `2_category_0`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_type_id: Option<Vec<String>>,
    /// Access codes, e.g. `U42`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub users: Option<Vec<String>>,
    /// Template availability.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<YesNo>,
    /// Include seals and signatures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub with_stamps: Option<YesNo>,
    /// Sort index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// IANA timezone. Use `Some(None)` for an explicit JSON null.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<Option<String>>,
    /// Document title pattern. Use `Some(None)` for an explicit JSON null.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_pattern: Option<Option<String>>,
}

impl fmt::Debug for TemplateFields {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TemplateFields").finish_non_exhaustive()
    }
}

impl TemplateFields {
    /// Set the required fields for JSON creation.
    pub fn new(
        name: impl Into<String>,
        file: TemplateFile,
        numerator_id: Id,
        region: impl Into<String>,
        entity_type_id: Vec<String>,
    ) -> Self {
        Self {
            name: Some(name.into()),
            file: Some(file),
            numerator_id: Some(numerator_id),
            region: Some(region.into()),
            entity_type_id: Some(entity_type_id),
            ..Self::default()
        }
    }

    fn validate(&self, creating: bool) -> Result<()> {
        if creating
            && (self.name.is_none()
                || self.region.is_none()
                || self.file.is_none()
                || self.numerator_id.is_none()
                || self.entity_type_id.as_ref().is_none_or(Vec::is_empty))
        {
            return Err(Error::Params("missing required template fields".into()));
        }
        if self.name.as_ref().is_some_and(|s| s.trim().is_empty())
            || self.region.as_ref().is_some_and(|s| s.trim().is_empty())
            || self.numerator_id == Some(Id(0))
            || self
                .entity_type_id
                .iter()
                .flatten()
                .any(|code| code.trim().is_empty() || code == "0")
        {
            return Err(Error::Params("invalid template fields".into()));
        }
        if let Some(TemplateFile(name, content)) = &self.file {
            if name.trim().is_empty()
                || name.chars().any(char::is_control)
                || content.trim().is_empty()
            {
                return Err(Error::Params("invalid template file pair".into()));
            }
        }
        Ok(())
    }
}

// Read named objects directly from the raw response. This keeps duplicate keys
// visible and avoids accepting Serde's positional array form for structs.
fn member<'a>(response: &'a CallResult, key: &str) -> Result<&'a RawValue> {
    let mut issue = None;
    let object = crate::response::object(&response.result, &mut issue)
        .ok_or(Error::Protocol("expected a template result object"))?;
    if issue.is_some() {
        return Err(Error::Protocol("duplicate template result key"));
    }
    if object.contains_key("id")
        || ["template", "templates", "templateFields"]
            .into_iter()
            .any(|other| other != key && object.contains_key(other))
    {
        return Err(Error::Protocol("conflicting template result members"));
    }
    object
        .get(key)
        .copied()
        .flatten()
        .ok_or(Error::Protocol("missing template result member"))
}

fn single(response: CallResult, expected: Option<Id>) -> Result<Template> {
    let template: Template = serde_json::from_str(member(&response, "template")?.get())
        .map_err(|_| Error::Protocol("expected a valid result.template"))?;
    if template.id.is_none_or(|id| id.get() == 0) || (expected.is_some() && template.id != expected)
    {
        return Err(Error::Protocol("missing or unexpected template ID"));
    }
    Ok(template)
}

// A map deserialized into BTreeMap would reorder the server's sort and
// silently discard repeated IDs. The only array form is an empty page.
struct Rows;

impl<'de> Visitor<'de> for Rows {
    type Value = Vec<(Id, Template)>;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("templates keyed by ID or an empty array")
    }

    fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
        let mut rows = Vec::new();
        let mut seen = HashSet::new();
        while let Some((key, template)) = map.next_entry::<String, Template>()? {
            let id = key
                .parse::<Id>()
                .map_err(|_| M::Error::custom("invalid template key"))?;
            if id.get() == 0 || !seen.insert(id) || template.id.is_some_and(|actual| actual != id) {
                return Err(M::Error::custom("invalid or conflicting template ID"));
            }
            rows.push((id, template));
        }
        Ok(rows)
    }

    fn visit_seq<S: serde::de::SeqAccess<'de>>(self, mut seq: S) -> Result<Self::Value, S::Error> {
        if seq.next_element::<serde::de::IgnoredAny>()?.is_some() {
            return Err(S::Error::custom("expected an empty array"));
        }
        Ok(Vec::new())
    }
}

fn check_id(id: Id) -> Result<()> {
    if id.get() == 0 {
        return Err(Error::Params("expected a positive template ID".into()));
    }
    Ok(())
}

/// REST v1 CRM document template methods.
pub struct Templates<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 `crm.documentgenerator.template.*`.
    pub fn templates(&self) -> Templates<'_> {
        Templates(self)
    }
}

impl Templates<'_> {
    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.0)
    }

    /// Read a template with `crm.documentgenerator.template.get`.
    pub async fn get(&self, id: Id) -> Result<Template> {
        const METHOD: &str = "crm.documentgenerator.template.get";
        let client = self.v1(METHOD)?;
        check_id(id)?;
        let response = client
            .call_opts(METHOD, &json!({"id":id}), CallOptions::idempotent())
            .await?;
        single(response, Some(id))
    }

    /// Read one page with `crm.documentgenerator.template.list`.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.documentgenerator.template.list";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let data = member(&response, "templates")?;
        let templates = serde_json::Deserializer::from_str(data.get())
            .deserialize_any(Rows)
            .map_err(|_| Error::Protocol("invalid result.templates"))?;
        Ok(ListResult {
            templates,
            next: response.next,
            total: response.total,
        })
    }

    /// Compute `result.templateFields` with `crm.documentgenerator.template.getfields`.
    pub async fn fields(&self, params: &FieldsParams) -> Result<Fields> {
        const METHOD: &str = "crm.documentgenerator.template.getfields";
        let client = self.v1(METHOD)?;
        check_id(params.id)?;
        if params.entity_type_id.get() == 0 || params.entity_id == Some(Id(0)) {
            return Err(Error::Params("expected a positive CRM ID".into()));
        }
        let response = client
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let raw = member(&response, "templateFields")?;
        let mut issue = None;
        let entries = crate::response::object(raw, &mut issue)
            .ok_or(Error::Protocol("expected a result.templateFields object"))?;
        let mut fields = BTreeMap::new();
        for (key, entry) in entries {
            let entry = entry.ok_or(Error::Protocol("duplicate template field"))?;
            let field = serde_json::from_str(entry.get())
                .map_err(|_| Error::Protocol("invalid template field"))?;
            fields.insert(key.into_owned(), field);
        }
        Ok(Fields { fields })
    }

    async fn write(
        &self,
        method: &'static str,
        id: Option<Id>,
        fields: &TemplateFields,
    ) -> Result<Template> {
        #[derive(Serialize)]
        struct Write<'a> {
            #[serde(skip_serializing_if = "Option::is_none")]
            id: Option<Id>,
            fields: &'a TemplateFields,
        }

        let client = self.v1(method)?;
        if let Some(id) = id {
            check_id(id)?;
        }
        fields.validate(id.is_none())?;
        single(client.call(method, &Write { id, fields }).await?, id)
    }

    /// Add a template with a JSON filename and base64 pair.
    /// Build the pair from raw bytes with [`TemplateFile::from_bytes`].
    pub async fn add(&self, fields: &TemplateFields) -> Result<Template> {
        self.write(ADD, None, fields).await
    }

    /// Update only the supplied fields. Replacing the file is optional.
    pub async fn update(&self, id: Id, fields: &TemplateFields) -> Result<Template> {
        self.write(UPDATE, Some(id), fields).await
    }

    /// Add a template using an existing form. Use [`crate::Upload::base64_file`] for `fields[file]`;
    /// binary parts from [`crate::Upload::file`] are rejected before HTTP.
    #[cfg(feature = "multipart")]
    pub async fn add_multipart(&self, form: crate::Upload) -> Result<Template> {
        let client = self.v1(ADD)?;
        form.validate_template_fields()?;
        single(client.call_multipart(ADD, form).await?, None)
    }

    /// Update using a form containing only `fields[...]`. This method supplies the top-level ID.
    #[cfg(feature = "multipart")]
    pub async fn update_multipart(&self, id: Id, fields: crate::Upload) -> Result<Template> {
        let client = self.v1(UPDATE)?;
        check_id(id)?;
        fields.validate_template_fields()?;
        let form = fields.field("id", id.to_string());
        single(client.call_multipart(UPDATE, form).await?, Some(id))
    }

    /// Delete the template or mark it deleted if documents still reference it.
    pub async fn delete(&self, id: Id) -> Result<()> {
        const METHOD: &str = "crm.documentgenerator.template.delete";
        let client = self.v1(METHOD)?;
        check_id(id)?;
        let response = client.call(METHOD, &json!({"id":id})).await?;
        if response.result.get().trim() != "null" {
            return Err(Error::Protocol("expected a null template.delete result"));
        }
        Ok(())
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-templates.md")]
struct TemplatesGuide;

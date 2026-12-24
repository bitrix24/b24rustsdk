//! REST v1 CRM dictionaries and stages. Access these methods via [`Client::statuses`].
//! The numeric record ID, dictionary code and symbolic status code are distinct.

use serde::{de::DeserializeOwned, Serialize};
use serde_json::json;

pub use super::crm::items::{Direction, EntityTypeId, Field, Fields, Order, Sort, YesNo};
use crate::{CallOptions, CallResult, Client, Error, Id, Result};

pub use super::SortIndex;

record! {
    /// Display hints in the `EXTRA` object, including the UI's semantic label.
    Extra, false, {
        semantics: String => "SEMANTICS",
        color: String => "COLOR",
    }
}

record! {
    /// A dictionary entry from `crm.status.get` or `crm.status.list`.
    Status, false, {
        id: Id => "ID",
        entity_id: String => "ENTITY_ID",
        status_id: String => "STATUS_ID",
        name: String => "NAME",
        name_init: String => "NAME_INIT",
        sort: SortIndex => "SORT",
        system: YesNo => "SYSTEM",
        category_id: Id => "CATEGORY_ID",
        color: String => "COLOR",
        semantics: String => "SEMANTICS",
        extra: Extra => "EXTRA",
    }
}

record! {
    /// An abbreviated entry from `crm.status.entity.items`, identified by its code.
    EntityItem, false, {
        name: String => "NAME",
        sort: SortIndex => "SORT",
        status_id: String => "STATUS_ID",
    }
}

record! {
    /// Stage boundaries. The API also sends an empty array for some dictionaries.
    SemanticInfo, true, {
        start_field: String => "START_FIELD",
        final_success_field: String => "FINAL_SUCCESS_FIELD",
        final_unsuccess_field: String => "FINAL_UNSUCCESS_FIELD",
        final_sort: SortIndex => "FINAL_SORT",
    }
}

record! {
    /// A dictionary from `crm.status.entity.types`. Use its string `id` as `ENTITY_ID`.
    EntityType, false, {
        id: String => "ID",
        name: String => "NAME",
        entity_type_id: EntityTypeId => "ENTITY_TYPE_ID",
        semantic_info: SemanticInfo => "SEMANTIC_INFO",
        prefix: String => "PREFIX",
        field_attribute_scope: String => "FIELD_ATTRIBUTE_SCOPE",
        is_enabled: bool => "IS_ENABLED",
        category_id: Id => "CATEGORY_ID",
        parent_id: String => "PARENT_ID",
        category_name: String => "CATEGORY_NAME",
        category_sort: SortIndex => "CATEGORY_SORT",
        is_default_category: bool => "IS_DEFAULT_CATEGORY",
    }
}

/// Exact field filters for `crm.status.list`. The API requires scalar strings
/// for `ENTITY_ID`, `STATUS_ID`, `SORT` and `SEMANTICS`.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct Filter {
    /// Dictionary entry ID.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<Id>,
    /// Dictionary code, for example `DEAL_STAGE`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity_id: Option<String>,
    /// Symbolic value within a dictionary.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_id: Option<String>,
    /// Current entry name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Initial entry name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_init: Option<String>,
    /// Decimal string, including `"0"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<String>,
    /// Match system or custom entries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub system: Option<YesNo>,
    /// Pipeline identifier, including zero for the general pipeline.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category_id: Option<Id>,
    /// Kanban color.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Stage group.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantics: Option<Semantics>,
}

/// Stage groups used by `crm.status.add` and `crm.status.list`.
#[derive(Clone, Copy, Debug, Serialize)]
#[non_exhaustive]
pub enum Semantics {
    /// In progress (empty string).
    #[serde(rename = "")]
    InProgress,
    /// Successful stage (`S`).
    #[serde(rename = "S")]
    Success,
    /// Failed stage (`F`).
    #[serde(rename = "F")]
    Failure,
}

/// Parameters of `crm.status.list`.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// Sort fields in priority order.
    #[serde(skip_serializing_if = "empty_order")]
    pub order: Order,
    /// Optional dictionary filters.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

impl ListParams {
    /// Limit the list to a dictionary code obtained from [`Statuses::entity_types`].
    pub fn for_entity(entity_id: impl Into<String>) -> Self {
        Self {
            filter: Some(Filter {
                entity_id: Some(entity_id.into()),
                ..Default::default()
            }),
            ..Default::default()
        }
    }
}

/// Entries and the count from the outer REST envelope.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Entries in server order.
    pub statuses: Vec<Status>,
    /// Total matches, when supplied.
    pub total: Option<u64>,
}

/// Fields for `crm.status.add`.
#[derive(Clone, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct AddFields {
    /// Dictionary code.
    pub entity_id: String,
    /// Symbolic code unique within the dictionary.
    pub status_id: String,
    /// Display name.
    pub name: String,
    /// Sorting index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// Hexadecimal color for a stage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Stage group for a new stage.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub semantics: Option<Semantics>,
}

impl AddFields {
    /// Set the required dictionary code, status code and name.
    pub fn new(
        entity_id: impl Into<String>,
        status_id: impl Into<String>,
        name: impl Into<String>,
    ) -> Self {
        Self {
            entity_id: entity_id.into(),
            status_id: status_id.into(),
            name: name.into(),
            sort: None,
            color: None,
            semantics: None,
        }
    }
}

/// Mutable fields of an existing entry. Omitted fields are left unchanged.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct UpdateFields {
    /// New display name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// New sorting index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// New hexadecimal color.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
}

/// Deletion by numeric ID. Passing an [`Id`] directly omits `params`.
#[derive(Clone, Copy, Serialize)]
pub struct DeleteParams {
    id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    params: Option<DeleteFlags>,
}

#[derive(Clone, Copy, Serialize)]
struct DeleteFlags {
    #[serde(rename = "FORCED")]
    forced: YesNo,
}

impl From<Id> for DeleteParams {
    fn from(id: Id) -> Self {
        Self { id, params: None }
    }
}

impl DeleteParams {
    /// Explicitly allow removal of a system entry with `params.FORCED = "Y"`.
    pub fn forced(id: Id) -> Self {
        Self {
            id,
            params: Some(DeleteFlags { forced: YesNo::Yes }),
        }
    }
}

/// CRM dictionary methods for REST v1.
pub struct Statuses<'a>(&'a Client);

impl Client {
    /// Borrow this client for `crm.status.*` calls.
    pub fn statuses(&self) -> Statuses<'_> {
        Statuses(self)
    }
}

fn decode<T: DeserializeOwned>(response: &CallResult, message: &'static str) -> Result<T> {
    response.decode().map_err(|_| Error::Protocol(message))
}

fn check_id(id: Id) -> Result<()> {
    if id.get() == 0 {
        return Err(Error::Params("expected a positive status ID".into()));
    }
    Ok(())
}

impl Statuses<'_> {
    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.0)
    }

    /// Read a single entry with `crm.status.get`. Its ID must match the request.
    pub async fn get(&self, id: Id) -> Result<Status> {
        const METHOD: &str = "crm.status.get";
        let client = self.v1(METHOD)?;
        check_id(id)?;
        let response = client
            .call_opts(METHOD, &json!({"id":id}), CallOptions::idempotent())
            .await?;
        let status: Status = decode(&response, "expected a crm.status.get object")?;
        if status.id != Some(id) {
            return Err(Error::Protocol("missing or unexpected status ID"));
        }
        Ok(status)
    }

    /// Retrieve entries using `crm.status.list`.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.status.list";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let statuses: Vec<Status> = decode(&response, "expected a crm.status.list array")?;
        if statuses.iter().any(|row| row.id == Some(Id(0))) {
            return Err(Error::Protocol("zero ID in crm.status.list"));
        }
        Ok(ListResult {
            statuses,
            total: response.total,
        })
    }

    /// Get the field map directly from `crm.status.fields`.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.status.fields";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let mut issue = None;
        let entries = crate::response::object(&response.result, &mut issue)
            .ok_or(Error::Protocol("expected a crm.status.fields object"))?;
        entries
            .into_iter()
            .map(|(name, raw)| {
                let raw = raw.ok_or(Error::Protocol("duplicate crm.status.fields key"))?;
                let field = serde_json::from_str(raw.get())
                    .map_err(|_| Error::Protocol("invalid crm.status.fields value"))?;
                Ok((name.into_owned(), field))
            })
            .collect()
    }

    /// Discover dictionary codes with `crm.status.entity.types`.
    pub async fn entity_types(&self) -> Result<Vec<EntityType>> {
        const METHOD: &str = "crm.status.entity.types";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        decode(&response, "expected a crm.status.entity.types array")
    }

    /// Retrieve abbreviated values sorted by the portal with `crm.status.entity.items`.
    pub async fn entity_items(&self, entity_id: &str) -> Result<Vec<EntityItem>> {
        const METHOD: &str = "crm.status.entity.items";
        let client = self.v1(METHOD)?;
        if entity_id.trim().is_empty() {
            return Err(Error::Params("expected a dictionary code".into()));
        }
        let response = client
            .call_opts(
                METHOD,
                &json!({"entityId":entity_id}),
                CallOptions::idempotent(),
            )
            .await?;
        decode(&response, "expected a crm.status.entity.items array")
    }

    /// Create an entry with `crm.status.add` and return its positive numeric ID.
    pub async fn add(&self, fields: &AddFields) -> Result<Id> {
        const METHOD: &str = "crm.status.add";
        let client = self.v1(METHOD)?;
        if [&fields.entity_id, &fields.status_id, &fields.name]
            .iter()
            .any(|v| v.trim().is_empty())
        {
            return Err(Error::Params(
                "expected nonblank ENTITY_ID, STATUS_ID and NAME".into(),
            ));
        }
        let response = client.call(METHOD, &json!({"fields":fields})).await?;
        let id: Id = decode(&response, "expected a crm.status.add ID")?;
        if id.get() == 0 {
            return Err(Error::Protocol("expected a positive crm.status.add ID"));
        }
        Ok(id)
    }

    /// Update mutable fields with `crm.status.update` and return the boolean result.
    pub async fn update(&self, id: Id, fields: &UpdateFields) -> Result<bool> {
        const METHOD: &str = "crm.status.update";
        let client = self.v1(METHOD)?;
        check_id(id)?;
        let response = client
            .call(METHOD, &json!({"id":id,"fields":fields}))
            .await?;
        decode(&response, "expected a crm.status.update boolean")
    }

    /// Remove an entry with `crm.status.delete`. Passing an [`Id`] uses normal deletion.
    pub async fn delete(&self, params: impl Into<DeleteParams>) -> Result<bool> {
        const METHOD: &str = "crm.status.delete";
        let client = self.v1(METHOD)?;
        let params = params.into();
        check_id(params.id)?;
        let response = client.call(METHOD, &params).await?;
        decode(&response, "expected a crm.status.delete boolean")
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-statuses.md")]
struct StatusesGuide;

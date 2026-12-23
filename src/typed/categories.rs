//! REST v1 CRM categories (pipelines). Obtain a handle with [`Client::categories`].

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Map, Value};

pub use super::crm::items::{EntityTypeId, Field, Fields, YesNo};
use crate::{CallOptions, CallResult, Client, Error, Id, Result};

record! {
    /// A pipeline. The general pipeline can have ID zero. Menu rows may
    /// include a counter instead of the entity-specific fields.
    Category, false, {
        id: Id => "id",
        name: String => "name",
        sort: i64 => "sort",
        entity_type_id: EntityTypeId => "entityTypeId",
        is_default: YesNo => "isDefault",
        origin_id: String => "originId",
        originator_id: String => "originatorId",
        is_system: YesNo => "isSystem",
        code: String => "code",
        counter: u64 => "counter",
    }
}

impl Category {
    fn check_type(&self, expected: EntityTypeId) -> Result<()> {
        if self.entity_type_id.is_some_and(|actual| actual != expected) {
            return Err(Error::Protocol("unexpected category entityTypeId"));
        }
        Ok(())
    }
}

/// Exact code match, the only filter supported by `crm.category.list`.
#[derive(Clone, Serialize)]
pub struct Filter {
    /// Symbolic category code.
    pub code: String,
}

impl Filter {
    /// Match this exact code.
    pub fn new(code: impl Into<String>) -> Self {
        Self { code: code.into() }
    }
}

/// Request the full list of accessible pipelines for one CRM entity type.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    /// CRM entity type that owns the pipelines.
    pub entity_type_id: EntityTypeId,
    /// Restrict the result to an exact category code.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Filter>,
    /// Request menu rows with the current user's counter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_category_menu: Option<bool>,
}

impl ListParams {
    /// Retrieve all accessible pipelines using the server's default view.
    pub fn new(entity_type_id: EntityTypeId) -> Self {
        Self {
            entity_type_id,
            filter: None,
            is_category_menu: None,
        }
    }
}

/// The unpaginated result of `crm.category.list`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Matching categories in server order.
    pub categories: Vec<Category>,
    /// Top-level count when supplied by the portal.
    pub total: Option<u64>,
}

/// The two identifiers required by `crm.category.get`.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    /// Type of CRM entity.
    pub entity_type_id: EntityTypeId,
    /// Pipeline identifier, including zero for the general pipeline.
    pub id: Id,
}

impl GetParams {
    /// Identify a pipeline within its CRM entity type.
    pub fn new(entity_type_id: EntityTypeId, id: Id) -> Self {
        Self { entity_type_id, id }
    }
}

write_fields! {
    /// Values for `crm.category.add` or `crm.category.update`. Creation
    /// requires a name. Use `extra` for additional fields and explicit nulls.
    CategoryFields {
        name: String => "name",
        sort: i64 => "sort",
        is_default: bool => "isDefault",
        origin_id: String => "originId",
        originator_id: String => "originatorId",
    }
}

impl CategoryFields {
    /// Set the name required to create a pipeline.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }
}

// Reject positional arrays even for single-field Serde wrappers.
fn decode_object<T: DeserializeOwned>(response: &CallResult, invalid: &'static str) -> Result<T> {
    if !response.result.get().trim_start().starts_with('{') {
        return Err(Error::Protocol(invalid));
    }
    response.decode().map_err(|_| Error::Protocol(invalid))
}

fn decode_category(
    response: &CallResult,
    entity_type_id: EntityTypeId,
    expected_id: Option<Id>,
) -> Result<Category> {
    #[derive(Deserialize)]
    struct Single {
        category: Category,
    }

    let Single { category } = decode_object(response, "expected a valid result.category")?;
    category.check_type(entity_type_id)?;
    // Only creation must produce a new, positive ID. get/update may target ID 0.
    match (expected_id, category.id) {
        (Some(expected), Some(actual)) if expected == actual => Ok(category),
        (None, Some(id)) if id.get() > 0 => Ok(category),
        _ => Err(Error::Protocol("missing or unexpected category ID")),
    }
}

/// REST v1 CRM pipeline methods. Obtain with [`Client::categories`].
pub struct Categories<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 `crm.category.*` calls.
    pub fn categories(&self) -> Categories<'_> {
        Categories(self)
    }
}

impl Categories<'_> {
    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.0)
    }

    async fn read(&self, method: &'static str, params: &impl Serialize) -> Result<CallResult> {
        self.v1(method)?
            .call_opts(method, params, CallOptions::idempotent())
            .await
    }

    /// Fetch all matching pipelines with `crm.category.list`.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        #[derive(Deserialize)]
        struct List {
            categories: Vec<Category>,
        }

        let response = self.read("crm.category.list", params).await?;
        let List { categories } =
            decode_object(&response, "expected a valid result.categories array")?;
        for category in &categories {
            category.check_type(params.entity_type_id)?;
        }
        Ok(ListResult {
            categories,
            total: response.total,
        })
    }

    /// Retrieve one pipeline with `crm.category.get`.
    pub async fn get(&self, params: &GetParams) -> Result<Category> {
        let response = self.read("crm.category.get", params).await?;
        decode_category(&response, params.entity_type_id, Some(params.id))
    }

    /// Retrieve field descriptions keyed by name with `crm.category.fields`.
    pub async fn fields(&self, entity_type_id: EntityTypeId) -> Result<Fields> {
        #[derive(Deserialize)]
        struct Schema {
            fields: Fields,
        }

        let params = json!({"entityTypeId": entity_type_id});
        let response = self.read("crm.category.fields", &params).await?;
        let Schema { fields } = decode_object(&response, "expected a valid result.fields object")?;
        Ok(fields)
    }

    async fn write(
        &self,
        method: &'static str,
        entity_type_id: EntityTypeId,
        id: Option<Id>,
        fields: &CategoryFields,
    ) -> Result<Category> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Write {
            entity_type_id: EntityTypeId,
            #[serde(skip_serializing_if = "Option::is_none")]
            id: Option<Id>,
            fields: Map<String, Value>,
        }

        let client = self.v1(method)?;
        let fields = fields.values();
        if id.is_none()
            && fields
                .get("name")
                .and_then(Value::as_str)
                .is_none_or(|name| name.trim().is_empty() || name.chars().count() > 255)
        {
            return Err(Error::Params(
                "expected a nonblank category name of at most 255 characters".into(),
            ));
        }
        let params = Write {
            entity_type_id,
            id,
            fields,
        };
        let response = client.call(method, &params).await?;
        decode_category(&response, entity_type_id, id)
    }

    /// Create a named pipeline with `crm.category.add` and return the saved record.
    pub async fn add(
        &self,
        entity_type_id: EntityTypeId,
        fields: &CategoryFields,
    ) -> Result<Category> {
        self.write("crm.category.add", entity_type_id, None, fields)
            .await
    }

    /// Change only supplied fields with `crm.category.update`.
    pub async fn update(
        &self,
        entity_type_id: EntityTypeId,
        id: Id,
        fields: &CategoryFields,
    ) -> Result<Category> {
        self.write("crm.category.update", entity_type_id, Some(id), fields)
            .await
    }

    /// Delete a pipeline with `crm.category.delete`. Success requires JSON `null`.
    pub async fn delete(&self, entity_type_id: EntityTypeId, id: Id) -> Result<()> {
        const METHOD: &str = "crm.category.delete";
        let params = GetParams::new(entity_type_id, id);
        let response = self.v1(METHOD)?.call(METHOD, &params).await?;
        if response.result.get().trim() != "null" {
            return Err(Error::Protocol(
                "expected a null crm.category.delete result",
            ));
        }
        Ok(())
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-categories.md")]
struct CategoriesGuide;

//! REST v1 smart process settings. Use [`Client::items`] for individual CRM records.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{json, Map, Value};

pub use super::items::{Direction, EntityTypeId, Field, Fields, Order, Sort, YesNo};
use crate::{CallOptions, CallResult, Client, Error, Id, Result};

/// Request one page of smart process settings.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// REST v1 conditions, including nested groups and operator prefixes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Map<String, Value>>,
    /// Sort keys in priority order. Duplicate keys fail before HTTP.
    #[serde(skip_serializing_if = "empty_order")]
    pub order: Order,
    /// Offset from `next`, or -1 to omit the count and next offset.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

/// One page with pagination metadata from the REST envelope.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Smart processes in server order.
    pub types: Vec<CrmType>,
    /// Next offset, when provided.
    pub next: Option<u64>,
    /// Number of matches, when counted.
    pub total: Option<u64>,
}

record! {
    /// A related CRM object type, including system-defined links.
    Relation, false, {
        entity_type_id: EntityTypeId => "entityTypeId",
        is_children_list_enabled: YesNo => "isChildrenListEnabled",
        is_predefined: YesNo => "isPredefined",
    }
}

record! {
    /// Relation groups returned by single-type calls.
    Relations, false, {
        parent: Vec<Relation> => "parent",
        child: Vec<Relation> => "child",
    }
}

record! {
    /// Smart process settings. Use `id` to edit the settings and
    /// `entity_type_id` to access the records through [`Client::items`].
    CrmType, false, {
        id: Id => "id",
        entity_type_id: EntityTypeId => "entityTypeId",
        title: String => "title",
        code: String => "code",
        created_by: Id => "createdBy",
        updated_by: Id => "updatedBy",
        created_time: String => "createdTime",
        updated_time: String => "updatedTime",
        custom_section_id: Id => "customSectionId",
        additional_custom_section_ids: Vec<Id> => "additionalCustomSectionIds",
        days_before_close: u16 => "daysBeforeClose",
        is_initialized: YesNo => "isInitialized",
        is_start_catalog_enabled: YesNo => "isStartCatalogEnabled",
        is_create_by_form_enabled: YesNo => "isCreateByFormEnabled",
        start_catalog_form_id: Id => "startCatalogFormId",
        is_categories_enabled: YesNo => "isCategoriesEnabled",
        is_stages_enabled: YesNo => "isStagesEnabled",
        is_begin_close_dates_enabled: YesNo => "isBeginCloseDatesEnabled",
        is_client_enabled: YesNo => "isClientEnabled",
        is_use_in_userfield_enabled: YesNo => "isUseInUserfieldEnabled",
        is_link_with_products_enabled: YesNo => "isLinkWithProductsEnabled",
        is_mycompany_enabled: YesNo => "isMycompanyEnabled",
        is_documents_enabled: YesNo => "isDocumentsEnabled",
        is_source_enabled: YesNo => "isSourceEnabled",
        is_observers_enabled: YesNo => "isObserversEnabled",
        is_recyclebin_enabled: YesNo => "isRecyclebinEnabled",
        is_automation_enabled: YesNo => "isAutomationEnabled",
        is_biz_proc_enabled: YesNo => "isBizProcEnabled",
        is_set_open_permissions: YesNo => "isSetOpenPermissions",
        is_recurring_enabled: YesNo => "isRecurringEnabled",
        is_multifields_enabled: YesNo => "isMultifieldsEnabled",
        is_person_enabled: YesNo => "isPersonEnabled",
        is_payments_enabled: YesNo => "isPaymentsEnabled",
        is_counters_enabled: YesNo => "isCountersEnabled",
        relations: Relations => "relations",
        linked_user_fields: BTreeMap<String, YesNo> => "linkedUserFields",
    }
}

/// Nested link settings require the strings `"true"` and `"false"` on write.
/// The same settings come back as [`YesNo`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkFlag(pub bool);

impl Serialize for LinkFlag {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(if self.0 { "true" } else { "false" })
    }
}

/// A link to another CRM object type.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelationInput {
    /// Target type, e.g. [`EntityTypeId::DEAL`].
    pub entity_type_id: EntityTypeId,
    /// Show the children in the parent's card.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_children_list_enabled: Option<LinkFlag>,
}

impl RelationInput {
    /// Link to the given type with the portal's default settings.
    pub fn new(entity_type_id: EntityTypeId) -> Self {
        Self {
            entity_type_id,
            is_children_list_enabled: None,
        }
    }
}

/// A supplied group replaces its existing links. Omit a group to keep it.
#[derive(Clone, Default, Serialize)]
pub struct RelationsInput {
    /// CRM types that can be parents of this type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Vec<RelationInput>>,
    /// CRM types that can be children of this type.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub child: Option<Vec<RelationInput>>,
}

write_fields! {
    /// Changes for `crm.type.add` and `crm.type.update`. A title is required
    /// on creation. Only creation accepts an explicit `entityTypeId`.
    /// Use `extra` with an explicit null to remove `daysBeforeClose`.
    TypeFields {
        title: String => "title",
        code: String => "code",
        entity_type_id: EntityTypeId => "entityTypeId",
        days_before_close: u16 => "daysBeforeClose",
        is_categories_enabled: YesNo => "isCategoriesEnabled",
        is_stages_enabled: YesNo => "isStagesEnabled",
        is_begin_close_dates_enabled: YesNo => "isBeginCloseDatesEnabled",
        is_client_enabled: YesNo => "isClientEnabled",
        is_use_in_userfield_enabled: YesNo => "isUseInUserfieldEnabled",
        is_link_with_products_enabled: YesNo => "isLinkWithProductsEnabled",
        is_mycompany_enabled: YesNo => "isMycompanyEnabled",
        is_documents_enabled: YesNo => "isDocumentsEnabled",
        is_source_enabled: YesNo => "isSourceEnabled",
        is_observers_enabled: YesNo => "isObserversEnabled",
        is_recyclebin_enabled: YesNo => "isRecyclebinEnabled",
        is_automation_enabled: YesNo => "isAutomationEnabled",
        is_biz_proc_enabled: YesNo => "isBizProcEnabled",
        is_set_open_permissions: YesNo => "isSetOpenPermissions",
        is_recurring_enabled: YesNo => "isRecurringEnabled",
        is_multifields_enabled: YesNo => "isMultifieldsEnabled",
        is_person_enabled: YesNo => "isPersonEnabled",
        is_payments_enabled: YesNo => "isPaymentsEnabled",
        is_counters_enabled: YesNo => "isCountersEnabled",
        relations: RelationsInput => "relations",
        linked_user_fields: BTreeMap<String, LinkFlag> => "linkedUserFields",
    }
}

impl TypeFields {
    /// Create a request with a title and all other settings left to the portal.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: Some(title.into()),
            ..Default::default()
        }
    }
}

// Serde also accepts positional arrays for structs. REST wrappers must be objects.
fn decode_object<T: DeserializeOwned>(response: &CallResult, invalid: &'static str) -> Result<T> {
    if !response.result.get().trim_start().starts_with('{') {
        return Err(Error::Protocol(invalid));
    }
    response.decode().map_err(|_| Error::Protocol(invalid))
}

fn single(
    response: CallResult,
    id: Option<Id>,
    entity_type_id: Option<EntityTypeId>,
) -> Result<CrmType> {
    #[derive(Deserialize)]
    struct Single {
        #[serde(rename = "type")]
        settings: CrmType,
    }

    let Single { settings } = decode_object(&response, "expected a valid result.type")?;
    if settings.id.is_none_or(|value| value.get() == 0) || (id.is_some() && settings.id != id) {
        return Err(Error::Protocol("missing or unexpected result.type.id"));
    }
    if settings
        .entity_type_id
        .is_some_and(|value| value.get() == 0)
        || (entity_type_id.is_some() && settings.entity_type_id != entity_type_id)
    {
        return Err(Error::Protocol(
            "missing or unexpected result.type.entityTypeId",
        ));
    }
    Ok(settings)
}

/// REST v1 smart process settings. Obtain with [`Client::crm_types`].
pub struct CrmTypes<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 `crm.type.*` calls.
    pub fn crm_types(&self) -> CrmTypes<'_> {
        CrmTypes(self)
    }
}

impl CrmTypes<'_> {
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

    /// Read one `crm.type.list` page. Use a single-type call for relations and linked fields.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        #[derive(Deserialize)]
        struct Page {
            types: Vec<CrmType>,
        }

        let response = self.read("crm.type.list", params).await?;
        let Page { types } = decode_object(&response, "expected a valid result.types array")?;
        for row in &types {
            if row.id == Some(Id(0)) {
                return Err(Error::Protocol("zero id in result.types"));
            }
            if row.entity_type_id == Some(EntityTypeId::new(0)) {
                return Err(Error::Protocol("zero entityTypeId in result.types"));
            }
        }
        Ok(ListResult {
            types,
            next: response.next,
            total: response.total,
        })
    }

    /// Look up settings by their record ID with `crm.type.get`.
    pub async fn get(&self, id: Id) -> Result<CrmType> {
        let response = self.read("crm.type.get", &json!({"id": id})).await?;
        single(response, Some(id), None)
    }

    /// Look up settings by CRM object type with `crm.type.getByEntityTypeId`.
    pub async fn get_by_entity_type_id(&self, entity_type_id: EntityTypeId) -> Result<CrmType> {
        let response = self
            .read(
                "crm.type.getByEntityTypeId",
                &json!({"entityTypeId": entity_type_id}),
            )
            .await?;
        single(response, None, Some(entity_type_id))
    }

    /// Read field descriptions for the settings themselves with `crm.type.fields`.
    pub async fn fields(&self) -> Result<Fields> {
        #[derive(Deserialize)]
        struct Schema {
            fields: Fields,
        }

        let response = self.read("crm.type.fields", &()).await?;
        let Schema { fields } = decode_object(&response, "expected a valid result.fields object")?;
        Ok(fields)
    }

    async fn write(
        &self,
        method: &'static str,
        id: Option<Id>,
        fields: &TypeFields,
    ) -> Result<CrmType> {
        #[derive(Serialize)]
        struct Write {
            #[serde(skip_serializing_if = "Option::is_none")]
            id: Option<Id>,
            fields: Map<String, Value>,
        }

        let client = self.v1(method)?;
        let fields = fields.values();
        if (id.is_none() || fields.contains_key("title"))
            && fields
                .get("title")
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::Params(
                "expected a non-empty smart process title".into(),
            ));
        }
        if fields
            .get("daysBeforeClose")
            .is_some_and(|v| !v.is_null() && v.as_u64().is_none_or(|n| n > 365))
        {
            return Err(Error::Params(
                "daysBeforeClose must be 0..=365 or null".into(),
            ));
        }
        let entity_type_id = match fields.get("entityTypeId") {
            None => None,
            Some(_) if id.is_some() => {
                return Err(Error::Params("entityTypeId is immutable".into()))
            }
            Some(value) => {
                let value = value
                    .as_u64()
                    .filter(|&n| (128..=191).contains(&n) || (n >= 1030 && n % 2 == 0))
                    .ok_or_else(|| Error::Params("invalid entityTypeId for crm.type.add".into()))?;
                Some(EntityTypeId::new(value))
            }
        };
        let response = client.call(method, &Write { id, fields }).await?;
        single(response, id, entity_type_id)
    }

    /// Create a smart process with `crm.type.add` and return its settings.
    pub async fn add(&self, fields: &TypeFields) -> Result<CrmType> {
        self.write("crm.type.add", None, fields).await
    }

    /// Apply `crm.type.update` by settings ID. Each supplied relation group replaces its links.
    pub async fn update(&self, id: Id, fields: &TypeFields) -> Result<CrmType> {
        self.write("crm.type.update", Some(id), fields).await
    }

    /// Delete an empty smart process by settings ID with `crm.type.delete`.
    pub async fn delete(&self, id: Id) -> Result<()> {
        const METHOD: &str = "crm.type.delete";
        let response = self.v1(METHOD)?.call(METHOD, &json!({"id": id})).await?;
        // A missing ID can yield HTTP 200 with null and no deletion.
        if response.result.get().trim_start().starts_with('[') && crate::is_empty(&response.result)
        {
            Ok(())
        } else {
            Err(Error::Protocol(
                "expected an empty crm.type.delete result array",
            ))
        }
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/typed-crm-types.md")]
struct TypesGuide;

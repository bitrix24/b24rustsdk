//! Universal CRM methods for REST v1. Use [`Client::items`] with a `/rest/` endpoint.

use std::collections::BTreeMap;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub use crate::typed::restv3::{Direction, Order, Sort};
use crate::{CallOptions, CallResult, Client, Error, Id, Result};

/// CRM object type, distinct from the ID of an individual item.
/// For a smart process, use the `entityTypeId` returned by `crm.type.list`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EntityTypeId(Id);

impl EntityTypeId {
    /// Leads.
    pub const LEAD: Self = Self::new(1);
    /// Deals.
    pub const DEAL: Self = Self::new(2);
    /// Contacts.
    pub const CONTACT: Self = Self::new(3);
    /// Companies.
    pub const COMPANY: Self = Self::new(4);
    /// Quotes.
    pub const QUOTE: Self = Self::new(7);
    /// Smart invoices.
    pub const SMART_INVOICE: Self = Self::new(31);
    /// CRM documents.
    pub const CRM_DOCUMENT: Self = Self::new(36);
    /// HR documents.
    pub const HR_DOCUMENT: Self = Self::new(39);

    /// A system or portal-specific type ID.
    pub const fn new(value: u64) -> Self {
        Self(Id(value))
    }

    /// Numeric value sent as `entityTypeId`.
    pub fn get(self) -> u64 {
        self.0.get()
    }
}

/// A REST v1 flag encoded as a single character. Any other value in a response
/// is an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum YesNo {
    /// `"Y"`.
    #[serde(rename = "Y")]
    Yes,
    /// `"N"`.
    #[serde(rename = "N")]
    No,
}

// Derived enum decoding also accepts externally tagged objects like {"Y":null}.
impl<'de> Deserialize<'de> for YesNo {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match char::deserialize(deserializer)? {
            'Y' => Ok(Self::Yes),
            'N' => Ok(Self::No),
            _ => Err(serde::de::Error::custom("expected Y or N")),
        }
    }
}

/// The two IDs required by `crm.item.get`.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GetParams {
    /// Type of the item.
    pub entity_type_id: EntityTypeId,
    /// ID within that type.
    pub id: Id,
}

impl GetParams {
    /// Request a single item. Only list requests have a `select` parameter.
    pub fn new(entity_type_id: EntityTypeId, id: Id) -> Self {
        Self { entity_type_id, id }
    }
}

/// Parameters of one `crm.item.list` page.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListParams {
    /// Type of items to retrieve.
    pub entity_type_id: EntityTypeId,
    /// Fields to select, or `None` for the server default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    /// REST v1 conditions with operator prefixes and optional nested groups.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Map<String, Value>>,
    /// Sort fields, highest priority first. Duplicate keys fail before HTTP.
    #[serde(skip_serializing_if = "empty_order")]
    pub order: Order,
    /// Offset from the previous page's `next`, or -1 to request a page without a count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

impl ListParams {
    /// Request the first page using portal defaults.
    pub fn new(entity_type_id: EntityTypeId) -> Self {
        Self {
            entity_type_id,
            select: None,
            filter: None,
            order: Order::default(),
            start: None,
        }
    }
}

record! {
    /// Common item fields. Projections can omit even the ID.
    Item, false, {
        id: Id => "id",
        entity_type_id: EntityTypeId => "entityTypeId",
        title: String => "title",
        name: String => "name",
        last_name: String => "lastName",
        category_id: Id => "categoryId",
        stage_id: String => "stageId",
        assigned_by_id: Id => "assignedById",
        company_id: Id => "companyId",
        contact_ids: Vec<Id> => "contactIds",
        opened: YesNo => "opened",
        opportunity: f64 => "opportunity",
        currency_id: String => "currencyId",
        created_time: String => "createdTime",
        updated_time: String => "updatedTime",
    }
}

impl Item {
    fn check_type(&self, expected: EntityTypeId) -> Result<()> {
        if self.entity_type_id.is_some_and(|actual| actual != expected) {
            return Err(Error::Protocol("unexpected CRM entityTypeId"));
        }
        Ok(())
    }
}

write_fields! {
    /// Fields for creation and partial updates. Use `extra` for custom fields
    /// and explicit nulls. The available fields depend on the entity type.
    ItemFields {
        title: String => "title",
        name: String => "name",
        last_name: String => "lastName",
        category_id: Id => "categoryId",
        stage_id: String => "stageId",
        assigned_by_id: Id => "assignedById",
        company_id: Id => "companyId",
        contact_ids: Vec<Id> => "contactIds",
        opened: YesNo => "opened",
        opportunity: f64 => "opportunity",
        currency_id: String => "currencyId",
    }
}

record! {
    /// A field description. Type-specific settings are available in `raw`.
    Field, false, {
        field_type: String => "type",
        title: String => "title",
        upper_name: String => "upperName",
        is_required: bool => "isRequired",
        is_read_only: bool => "isReadOnly",
        is_immutable: bool => "isImmutable",
        is_multiple: bool => "isMultiple",
        is_dynamic: bool => "isDynamic",
    }
}

/// Descriptions keyed by the REST field name.
pub type Fields = BTreeMap<String, Field>;

/// One page of items with metadata from the top-level REST v1 envelope.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Items in server order.
    pub items: Vec<Item>,
    /// Offset to send as `start` when there is another page.
    pub next: Option<u64>,
    /// Number of matches when counted.
    pub total: Option<u64>,
}

// Serde also accepts positional arrays for structs. Require an actual
// object before decoding wrappers, keeping RawValue rows intact.
fn decode_object<T: DeserializeOwned>(response: &CallResult, invalid: &'static str) -> Result<T> {
    if !response.result.get().trim_start().starts_with('{') {
        return Err(Error::Protocol(invalid));
    }
    response.decode().map_err(|_| Error::Protocol(invalid))
}

fn decode_item(
    response: &CallResult,
    entity_type_id: EntityTypeId,
    id: Option<Id>,
) -> Result<Item> {
    #[derive(Deserialize)]
    struct Single {
        item: Item,
    }

    let Single { item } = decode_object(response, "expected a valid result.item")?;
    // Unlike a list projection, a single item must identify the record.
    if item.id.is_none_or(|value| value.get() == 0) {
        return Err(Error::Protocol("expected a positive result.item.id"));
    }
    if id.is_some() && item.id != id {
        return Err(Error::Protocol("unexpected CRM item ID"));
    }
    item.check_type(entity_type_id)?;
    Ok(item)
}

/// Universal REST v1 CRM methods. Obtain with [`Client::items`].
pub struct Items<'a> {
    client: &'a Client,
    use_original_uf_names: Option<YesNo>,
}

impl Client {
    /// Borrow this client for the REST v1 `crm.item.*` methods.
    pub fn items(&self) -> Items<'_> {
        Items {
            client: self,
            use_original_uf_names: None,
        }
    }
}

impl Items<'_> {
    /// Request original `UF_…` names (`Yes`) or camelCase (`No`).
    /// Applies to all calls on this handle except `delete`.
    pub fn use_original_uf_names(mut self, value: YesNo) -> Self {
        self.use_original_uf_names = Some(value);
        self
    }

    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.client.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.client)
    }

    // Serialize directly into the request body so that order keeps its priority.
    fn params<P: Serialize>(&self, params: P) -> impl Serialize {
        #[derive(Serialize)]
        struct Request<P> {
            #[serde(flatten)]
            params: P,
            #[serde(rename = "useOriginalUfNames", skip_serializing_if = "Option::is_none")]
            names: Option<YesNo>,
        }

        Request {
            params,
            names: self.use_original_uf_names,
        }
    }

    async fn read(&self, method: &'static str, params: &impl Serialize) -> Result<CallResult> {
        self.v1(method)?
            .call_opts(method, &self.params(params), CallOptions::idempotent())
            .await
    }

    /// Retrieve one item using `crm.item.get`.
    pub async fn get(&self, params: &GetParams) -> Result<Item> {
        let response = self.read("crm.item.get", params).await?;
        decode_item(&response, params.entity_type_id, Some(params.id))
    }

    /// Retrieve one page using `crm.item.list`.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        #[derive(Deserialize)]
        struct Page {
            items: Vec<Item>,
        }

        let response = self.read("crm.item.list", params).await?;
        let Page { items } = decode_object(&response, "expected a valid result.items array")?;
        for item in &items {
            item.check_type(params.entity_type_id)?;
        }
        Ok(ListResult {
            items,
            next: response.next,
            total: response.total,
        })
    }

    /// Get the field descriptions for this type using `crm.item.fields`.
    pub async fn fields(&self, entity_type_id: EntityTypeId) -> Result<Fields> {
        #[derive(Deserialize)]
        struct Schema {
            fields: Fields,
        }

        let params = serde_json::json!({"entityTypeId": entity_type_id});
        let response = self.read("crm.item.fields", &params).await?;
        let Schema { fields } = decode_object(&response, "expected a valid result.fields object")?;
        Ok(fields)
    }

    async fn write(
        &self,
        method: &'static str,
        entity_type_id: EntityTypeId,
        id: Option<Id>,
        fields: &ItemFields,
    ) -> Result<Item> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Write<'a> {
            entity_type_id: EntityTypeId,
            #[serde(skip_serializing_if = "Option::is_none")]
            id: Option<Id>,
            fields: crate::typed::Values<'a, ItemFields>,
        }

        let client = self.v1(method)?;
        // serde_json would turn a non-finite amount into an explicit null.
        if fields.opportunity.is_some_and(|value| !value.is_finite()) {
            return Err(Error::Params("item opportunity must be finite".into()));
        }
        let params = self.params(Write {
            entity_type_id,
            id,
            fields: fields.view(),
        });
        let response = client.call(method, &params).await?;
        decode_item(&response, entity_type_id, id)
    }

    /// Create an item with `crm.item.add` and return the saved record.
    pub async fn add(&self, entity_type_id: EntityTypeId, fields: &ItemFields) -> Result<Item> {
        self.write("crm.item.add", entity_type_id, None, fields)
            .await
    }

    /// Apply `crm.item.update` and return the saved record.
    pub async fn update(
        &self,
        entity_type_id: EntityTypeId,
        id: Id,
        fields: &ItemFields,
    ) -> Result<Item> {
        self.write("crm.item.update", entity_type_id, Some(id), fields)
            .await
    }

    /// Delete an item with `crm.item.delete`. Success requires an empty result array.
    pub async fn delete(&self, entity_type_id: EntityTypeId, id: Id) -> Result<()> {
        const METHOD: &str = "crm.item.delete";
        let params = GetParams::new(entity_type_id, id);
        let response = self.v1(METHOD)?.call(METHOD, &params).await?;
        if response.result.get().trim_start().starts_with('[') && crate::is_empty(&response.result)
        {
            Ok(())
        } else {
            Err(Error::Protocol(
                "expected an empty crm.item.delete result array",
            ))
        }
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/typed-items.md")]
struct ItemsGuide;

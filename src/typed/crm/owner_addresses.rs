//! REST v3 addresses across the requisites of a company or contact.
//! These routes use a single address ID. For a specific requisite and type,
//! see [requisite addresses](super::requisites::addresses).

use std::{collections::HashSet, fmt};

use serde::{de::Error as _, Deserialize, Deserializer};
use serde_json::{json, value::RawValue, Map, Value};

use super::{address_response::Reply, requisites::Owner, Crm};
use crate::typed::restv3::{self, Direction, Order, Pagination};
use crate::{Client, Error, Id, Result};

/// Direct address operations for one kind of CRM owner.
pub struct OwnerAddresses<'a> {
    client: &'a Client,
    owner: Owner,
}

impl<'a> Crm<'a> {
    /// Select company or contact address methods.
    pub fn addresses(&self, owner: Owner) -> OwnerAddresses<'a> {
        OwnerAddresses {
            client: self.0,
            owner,
        }
    }
}

/// A full address. Both read methods return every text field, including empty strings.
#[derive(Clone)]
#[non_exhaustive]
pub struct Address {
    /// The address's own ID for get, update and delete.
    pub id: Id,
    /// Address type from the CRM dictionary.
    pub type_id: Id,
    /// Which of `companyId` and `contactId` supplied the owner ID.
    pub owner: Owner,
    /// ID of the company or contact.
    pub owner_id: Id,
    /// Requisite in which CRM stored the address.
    pub requisite_id: Id,
    /// Street and building.
    pub address1: String,
    /// Apartment or office.
    pub address2: String,
    /// City.
    pub city: String,
    /// Postal code, preserving leading zeros.
    pub postal_code: String,
    /// District.
    pub region: String,
    /// Province or state.
    pub province: String,
    /// Country name in the portal's language.
    pub country: String,
    /// Code from the portal's location directory.
    pub country_code: String,
    /// Additional properties returned by the server.
    pub extra: Map<String, Value>,
    /// Original address JSON, including extensions.
    pub raw: Box<RawValue>,
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Address").finish_non_exhaustive()
    }
}

impl<'de> Deserialize<'de> for Address {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // The opposite owner's field must be absent. Even an explicit null is invalid.
        fn present_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Id>, D::Error> {
            Id::deserialize(d).map(Some)
        }

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            id: Id,
            type_id: Id,
            requisite_id: Id,
            #[serde(default, deserialize_with = "present_id")]
            company_id: Option<Id>,
            #[serde(default, deserialize_with = "present_id")]
            contact_id: Option<Id>,
            address1: String,
            address2: String,
            city: String,
            postal_code: String,
            region: String,
            province: String,
            country: String,
            country_code: String,
            #[serde(flatten)]
            extra: Map<String, Value>,
        }

        let raw = Box::<RawValue>::deserialize(d)?;
        let data: Data = serde_json::from_str(raw.get())
            .map_err(|_| D::Error::custom("invalid or incomplete owner address"))?;
        let (owner, owner_id) = match (data.company_id, data.contact_id) {
            (Some(id), None) => (Owner::Company, id),
            (None, Some(id)) => (Owner::Contact, id),
            _ => return Err(D::Error::custom("expected exactly one address owner")),
        };
        if [data.id, data.type_id, data.requisite_id, owner_id].contains(&Id(0)) {
            return Err(D::Error::custom("expected positive address identifiers"));
        }
        Ok(Self {
            id: data.id,
            type_id: data.type_id,
            owner,
            owner_id,
            requisite_id: data.requisite_id,
            address1: data.address1,
            address2: data.address2,
            city: data.city,
            postal_code: data.postal_code,
            region: data.region,
            province: data.province,
            country: data.country,
            country_code: data.country_code,
            extra: data.extra,
            raw,
        })
    }
}

/// One page for a single owner. Only equality conditions are supported.
#[derive(Clone)]
pub struct ListParams {
    /// The company or contact ID required by the route.
    pub owner_id: Id,
    /// Optionally restrict the page to type 1, 4, 6, 9 or 11.
    pub type_id: Option<Id>,
    /// Sort by `id` and/or `typeId`, highest priority first.
    pub order: Order,
    /// A positive limit and a one-based page or zero-based offset. Page takes priority.
    pub pagination: Option<Pagination>,
}

fn check_type(type_id: Id) -> Result<()> {
    if !matches!(type_id.get(), 1 | 4 | 6 | 9 | 11) {
        return Err(Error::Params("unsupported address typeId".into()));
    }
    Ok(())
}

impl ListParams {
    /// Request the first page of all address types for this owner.
    pub fn new(owner_id: Id) -> Self {
        Self {
            owner_id,
            type_id: None,
            order: Order::default(),
            pagination: None,
        }
    }

    fn body(&self, owner_key: &str) -> Result<Value> {
        let mut filter = vec![json!([owner_key, "=", self.owner_id])];
        if let Some(type_id) = self.type_id {
            check_type(type_id)?;
            filter.push(json!(["typeId", "=", type_id]));
        }
        let mut body = json!({"filter": filter});
        let mut order = Map::new();
        for sort in &self.order.0 {
            if !matches!(sort.field.as_str(), "id" | "typeId") || order.contains_key(&sort.field) {
                return Err(Error::Params(
                    "invalid or duplicate address sort key".into(),
                ));
            }
            let direction = match sort.direction {
                Direction::Asc => "asc",
                Direction::Desc => "desc",
            };
            order.insert(sort.field.clone(), json!(direction));
        }
        if !order.is_empty() {
            body["order"] = Value::Object(order);
        }
        if let Some(pagination) = self.pagination {
            if pagination.limit == Some(0) || pagination.page == Some(0) {
                return Err(Error::Params("expected positive limit and page".into()));
            }
            body["pagination"] = json!(pagination);
        }
        Ok(body)
    }
}

write_fields! {
    /// Mutable address fields. An empty string clears a field on update.
    AddressFields {
        address1: String => "address1",
        address2: String => "address2",
        city: String => "city",
        postal_code: String => "postalCode",
        region: String => "region",
        province: String => "province",
        country: String => "country",
        country_code: String => "countryCode",
    }
}

impl AddressFields {
    fn checked_values(&self, creating: bool) -> Result<Map<String, Value>> {
        const TEXT: &[&str] = &[
            "address1",
            "address2",
            "city",
            "postalCode",
            "region",
            "province",
            "country",
            "countryCode",
        ];
        const IDS: &[&str] = &[
            "id",
            "typeId",
            "requisiteId",
            "companyId",
            "contactId",
            "ownerId",
            "ownerTypeId",
            "addressId",
        ];
        let fields = self.values();
        let mut has_text = false;
        for (key, value) in &fields {
            if TEXT.contains(&key.as_str()) {
                let text = value
                    .as_str()
                    .ok_or_else(|| Error::Params("expected a string address field".into()))?;
                has_text |= key != "countryCode" && !text.trim().is_empty();
            } else {
                let name = key.trim().replace('_', "");
                if name.is_empty()
                    || IDS
                        .iter()
                        .chain(TEXT)
                        .any(|k| k.eq_ignore_ascii_case(&name))
                {
                    return Err(Error::Params("reserved or misspelled address field".into()));
                }
            }
        }
        if creating && !has_text {
            return Err(Error::Params(
                "expected a nonblank address field besides countryCode".into(),
            ));
        }
        if fields
            .get("countryCode")
            .and_then(Value::as_str)
            .is_some_and(|code| !code.is_empty())
            && (creating || fields.contains_key("country"))
            && fields
                .get("country")
                .and_then(Value::as_str)
                .is_none_or(|name| name.trim().is_empty())
        {
            return Err(Error::Params("countryCode requires a country name".into()));
        }
        Ok(fields)
    }
}

impl OwnerAddresses<'_> {
    fn method(&self, company: &'static str, contact: &'static str) -> &'static str {
        match self.owner {
            Owner::Company => company,
            Owner::Contact => contact,
        }
    }

    fn owner_key(&self) -> &'static str {
        match self.owner {
            Owner::Company => "companyId",
            Owner::Contact => "contactId",
        }
    }

    /// Fetch the full address by its own ID.
    pub async fn get(&self, id: Id) -> Result<Address> {
        let method = self.method("crm.company.address.get", "crm.contact.address.get");
        restv3::check_request(self.client, method, Some(id))?;
        let item: Address = Reply::Item(id)
            .request(self.client, method, &json!({"id": id}))
            .await?;
        if item.id != id || item.owner != self.owner {
            return Err(Error::Protocol("unexpected address ID or owner kind"));
        }
        Ok(item)
    }

    /// Read one page across all requisites of the requested company or contact.
    pub async fn list(&self, params: &ListParams) -> Result<Vec<Address>> {
        let method = self.method("crm.company.address.list", "crm.contact.address.list");
        restv3::check_request(self.client, method, Some(params.owner_id))?;
        let body = params.body(self.owner_key())?;
        let rows: Vec<Address> = Reply::Items.request(self.client, method, &body).await?;
        let mut ids = HashSet::new();
        let mut types = HashSet::new();
        for row in &rows {
            if row.owner != self.owner
                || row.owner_id != params.owner_id
                || params.type_id.is_some_and(|id| row.type_id != id)
            {
                return Err(Error::Protocol(
                    "address does not match the owner or type filter",
                ));
            }
            if !ids.insert(row.id) || !types.insert(row.type_id) {
                return Err(Error::Protocol("duplicate address ID or type for owner"));
            }
        }
        Ok(rows)
    }

    /// Create one address of type 1, 4, 6, 9 or 11 with at least one nonblank
    /// text field other than the country code. CRM chooses the requisite.
    /// Returns the new address ID.
    pub async fn add(&self, owner_id: Id, type_id: Id, fields: &AddressFields) -> Result<Id> {
        let method = self.method("crm.company.address.add", "crm.contact.address.add");
        restv3::check_request(self.client, method, Some(owner_id))?;
        check_type(type_id)?;
        let mut fields = fields.checked_values(true)?;
        fields.insert(self.owner_key().into(), json!(owner_id));
        fields.insert("typeId".into(), json!(type_id));
        Reply::Created
            .request(self.client, method, &json!({"fields":fields}))
            .await
    }

    /// Patch only supplied fields. An empty object is a valid no-op.
    pub async fn update(&self, id: Id, fields: &AddressFields) -> Result<bool> {
        let method = self.method("crm.company.address.update", "crm.contact.address.update");
        restv3::check_request(self.client, method, Some(id))?;
        let fields = fields.checked_values(false)?;
        Reply::Status(id)
            .request(self.client, method, &json!({"id":id,"fields":fields}))
            .await
    }

    /// Delete the address by its own ID, keeping the requisite.
    pub async fn delete(&self, id: Id) -> Result<bool> {
        let method = self.method("crm.company.address.delete", "crm.contact.address.delete");
        restv3::check_request(self.client, method, Some(id))?;
        Reply::Status(id)
            .request(self.client, method, &json!({"id":id}))
            .await
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/typed-owner-addresses.md")]
struct OwnerAddressesGuide;

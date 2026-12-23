//! REST v1 CRM addresses of requisites and leads. Use [`Client::addresses`].
//! These legacy methods identify an address by its type and owner.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

pub use super::crm::items::{Direction, EntityTypeId, Field, Fields, Order, Sort};
use crate::{response::object, CallOptions, Client, Error, Id, Result};

/// The CRM owner type for a company or contact requisite.
pub const REQUISITE: EntityTypeId = EntityTypeId::new(8);

/// All three fields identify one address. They go inside `fields` even on deletion.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AddressKey {
    /// Address type from [`Addresses::types`].
    pub type_id: Id,
    /// [`REQUISITE`] or [`EntityTypeId::LEAD`]. Creation also accepts a contact or company.
    pub entity_type_id: EntityTypeId,
    /// ID of the owner, typically the requisite ID.
    pub entity_id: Id,
}

impl AddressKey {
    /// Identify an address by type, owner type and owner ID.
    pub fn new(type_id: Id, entity_type_id: EntityTypeId, entity_id: Id) -> Self {
        Self {
            type_id,
            entity_type_id,
            entity_id,
        }
    }

    fn fields(self) -> Map<String, Value> {
        [
            ("TYPE_ID".into(), json!(self.type_id)),
            ("ENTITY_TYPE_ID".into(), json!(self.entity_type_id)),
            ("ENTITY_ID".into(), json!(self.entity_id)),
        ]
        .into_iter()
        .collect()
    }

    fn check(self, creating: bool) -> Result<()> {
        if self.type_id == Id(0) || self.entity_id == Id(0) {
            return Err(Error::Params(
                "expected positive TYPE_ID and ENTITY_ID".into(),
            ));
        }
        match self.entity_type_id {
            REQUISITE | EntityTypeId::LEAD => Ok(()),
            EntityTypeId::CONTACT | EntityTypeId::COMPANY if creating => Ok(()),
            _ => Err(Error::Params("invalid address owner type".into())),
        }
    }
}

record! {
    /// A row from `crm.enum.addresstype`. Symbol codes may be null.
    AddressType, false, {
        id: Id => "ID",
        name: String => "NAME",
        symbol_code: String => "SYMBOL_CODE",
        symbol_code_short: String => "SYMBOL_CODE_SHORT",
    }
}

// Keep each text field's wire name and character limit together.
macro_rules! address_fields {
    ($($field:ident => ($name:literal, $limit:literal)),+ $(,)?) => {
        fn text_limit(name: &str) -> Option<usize> {
            match name {
                $($name => Some($limit),)+
                _ => None,
            }
        }

        record! {
            /// A projected address. The anchor is the company, contact or lead behind the address.
            Address, false, {
                type_id: Id => "TYPE_ID",
                entity_type_id: EntityTypeId => "ENTITY_TYPE_ID",
                entity_id: Id => "ENTITY_ID",
                $($field: String => $name,)+
                loc_addr_id: Id => "LOC_ADDR_ID",
                anchor_type_id: EntityTypeId => "ANCHOR_TYPE_ID",
                anchor_id: Id => "ANCHOR_ID",
            }
        }

        write_fields! {
            /// On update, send every text field to keep. Omitted text can be cleared.
            /// Only documented strings and a positive location ID are accepted, even in `extra`.
            AddressFields {
                $($field: String => $name,)+
                loc_addr_id: Id => "LOC_ADDR_ID",
            }
        }
    };
}

address_fields! {
    address1 => ("ADDRESS_1", 1024),
    address2 => ("ADDRESS_2", 1024),
    city => ("CITY", 128),
    postal_code => ("POSTAL_CODE", 16),
    region => ("REGION", 128),
    province => ("PROVINCE", 128),
    country => ("COUNTRY", 128),
    country_code => ("COUNTRY_CODE", 100),
}

impl Address {
    /// Return the full key when the selection includes all three components.
    pub fn key(&self) -> Option<AddressKey> {
        Some(AddressKey::new(
            self.type_id?,
            self.entity_type_id?,
            self.entity_id?,
        ))
    }

    fn check_key(&self, select: Option<&[String]>) -> Result<()> {
        let selected = |field: &str| {
            select.is_none_or(|keys| keys.is_empty() || keys.iter().any(|k| k == field || k == "*"))
        };
        if (selected("TYPE_ID") && self.type_id.is_none())
            || (selected("ENTITY_TYPE_ID") && self.entity_type_id.is_none())
            || (selected("ENTITY_ID") && self.entity_id.is_none())
            || self.type_id == Some(Id(0))
            || self.entity_id == Some(Id(0))
            || !matches!(
                self.entity_type_id,
                None | Some(REQUISITE | EntityTypeId::LEAD)
            )
        {
            return Err(Error::Protocol("missing or invalid address key"));
        }
        Ok(())
    }
}

impl AddressFields {
    fn checked_values(&self, creating: bool) -> Result<Map<String, Value>> {
        let fields = self.values();
        let mut has_text = false;
        let mut nonblank = false;
        for (key, value) in &fields {
            if key == "LOC_ADDR_ID" {
                if Id::deserialize(value).ok().is_none_or(|id| id == Id(0)) {
                    return Err(Error::Params("expected a positive LOC_ADDR_ID".into()));
                }
                continue;
            }
            let limit = text_limit(key)
                .ok_or_else(|| Error::Params("invalid or read-only address field".into()))?;
            let text = value
                .as_str()
                .ok_or_else(|| Error::Params("expected a string address field".into()))?;
            if text.chars().count() > limit {
                return Err(Error::Params(format!("{key} exceeds {limit} characters")));
            }
            if key != "COUNTRY_CODE" {
                has_text = true;
                nonblank |= !text.trim().is_empty();
            }
        }
        // Supplying even an empty text field disables the location fallback.
        // COUNTRY_CODE is not one of the seven fields that trigger this rule.
        let from_location = !has_text && fields.contains_key("LOC_ADDR_ID");
        if fields.is_empty() || (creating && !nonblank && !from_location) {
            return Err(Error::Params(
                "expected address data or a linked location".into(),
            ));
        }
        Ok(fields)
    }
}

/// One page of `crm.address.list`.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// Uppercase field names. Omit or use an empty selection for all fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    /// REST v1 conditions with optional operator prefixes, e.g. `@TYPE_ID`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Map<String, Value>>,
    /// Highest priority first. Duplicate sort keys fail before HTTP.
    #[serde(skip_serializing_if = "empty_order")]
    pub order: Order,
    /// Offset from the previous page or -1 to skip counting.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

impl ListParams {
    /// Filter by the full stored key, using a requisite or lead as the owner.
    pub fn for_key(key: AddressKey) -> Result<Self> {
        key.check(false)?;
        Ok(Self {
            filter: Some(key.fields()),
            ..Default::default()
        })
    }

    fn check(&self) -> Result<()> {
        if self.start.is_some_and(|n| n < -1) {
            return Err(Error::Params("invalid address offset".into()));
        }
        // The server silently ignores unknown filter fields, widening the result.
        if let Some(filter) = &self.filter {
            for (key, value) in filter {
                check_filter(key, value)?;
            }
        }
        Ok(())
    }
}

fn check_filter(key: &str, value: &Value) -> Result<()> {
    // Match the longest prefixes first so that e.g. !=% is not parsed as !=.
    let field = [
        "!=%", "!%=", ">=", "<=", "!@", "=%", "%=", "!%", "!=", ">", "<", "@", "%", "=", "!",
    ]
    .iter()
    .find_map(|op| key.strip_prefix(op))
    .unwrap_or(key);
    if text_limit(field).is_none()
        && !matches!(
            field,
            "TYPE_ID"
                | "ENTITY_TYPE_ID"
                | "ENTITY_ID"
                | "LOC_ADDR_ID"
                | "ANCHOR_TYPE_ID"
                | "ANCHOR_ID"
        )
    {
        return Err(Error::Params("invalid address filter field".into()));
    }
    if (key.starts_with('@') || key.starts_with("!@")) && !value.is_array() {
        return Err(Error::Params(
            "expected an array for address IN filter".into(),
        ));
    }
    Ok(())
}

/// Addresses and metadata from one REST v1 page.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Rows in server order, directly from `result`.
    pub addresses: Vec<Address>,
    /// Next offset when present.
    pub next: Option<u64>,
    /// Total matches when counted.
    pub total: Option<u64>,
}

/// REST v1 `crm.address.*` methods and the address type dictionary.
pub struct Addresses<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 CRM addresses.
    pub fn addresses(&self) -> Addresses<'_> {
        Addresses(self)
    }
}

impl Addresses<'_> {
    const ADD: &'static str = "crm.address.add";

    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.0)
    }

    /// Read the direct field map from `crm.address.fields`.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.address.fields";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let entries = object(&response.result, &mut None)
            .ok_or(Error::Protocol("expected a crm.address.fields object"))?;
        entries
            .into_iter()
            .map(|(name, raw)| {
                if name.trim().is_empty() || matches!(&*name, "fields" | "result") {
                    return Err(Error::Protocol("unexpected address field key"));
                }
                let raw = raw.ok_or(Error::Protocol("duplicate address field key"))?;
                let field: Field = serde_json::from_str(raw.get())
                    .map_err(|_| Error::Protocol("invalid address field description"))?;
                if field
                    .field_type
                    .as_deref()
                    .is_none_or(|kind| kind.trim().is_empty())
                {
                    return Err(Error::Protocol("missing address field type"));
                }
                Ok((name.into_owned(), field))
            })
            .collect()
    }

    /// Read the address types from `crm.enum.addresstype`.
    pub async fn types(&self) -> Result<Vec<AddressType>> {
        const METHOD: &str = "crm.enum.addresstype";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let types: Vec<AddressType> = response
            .decode()
            .map_err(|_| Error::Protocol("expected a crm.enum.addresstype array"))?;
        if types.iter().any(|row| row.id.is_none_or(|id| id == Id(0))) {
            return Err(Error::Protocol("missing or invalid address type ID"));
        }
        Ok(types)
    }

    /// Read one page from `crm.address.list`. Only selected key components are required.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.address.list";
        let client = self.v1(METHOD)?;
        params.check()?;
        let response = client
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let addresses: Vec<Address> = response
            .decode()
            .map_err(|_| Error::Protocol("expected a crm.address.list array"))?;
        for row in &addresses {
            row.check_key(params.select.as_deref())?;
        }
        Ok(ListResult {
            addresses,
            next: response.next,
            total: response.total,
        })
    }

    async fn write(
        &self,
        method: &'static str,
        key: AddressKey,
        fields: Option<&AddressFields>,
    ) -> Result<bool> {
        #[derive(Serialize)]
        struct Write {
            fields: Map<String, Value>,
        }

        let client = self.v1(method)?;
        let creating = method == Self::ADD;
        key.check(creating)?;
        let mut fields = match fields {
            Some(fields) => fields.checked_values(creating)?,
            None => Map::new(),
        };
        fields.extend(key.fields());
        let response = client.call(method, &Write { fields }).await?;
        response
            .decode()
            .map_err(|_| Error::Protocol("expected a boolean address result"))
    }

    /// Create with `crm.address.add`. Verify persistence with [`Self::list`].
    pub async fn add(&self, key: AddressKey, fields: &AddressFields) -> Result<bool> {
        self.write(Self::ADD, key, Some(fields)).await
    }

    /// Replace with `crm.address.update`. Omitted text fields can be cleared.
    pub async fn update(&self, key: AddressKey, fields: &AddressFields) -> Result<bool> {
        self.write("crm.address.update", key, Some(fields)).await
    }

    /// Delete with `crm.address.delete` using only the three key fields.
    pub async fn delete(&self, key: AddressKey) -> Result<bool> {
        self.write("crm.address.delete", key, None).await
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-addresses.md")]
struct AddressesGuide;

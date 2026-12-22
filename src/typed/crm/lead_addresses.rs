//! REST v3 lead addresses and the administrator's cross-owner address export.

use serde_json::{json, Map, Value};

use super::{
    address_response::{check_lead, Reply},
    Crm,
};
use crate::response::{object, Section};
use crate::typed::restv3::{self, ListParams};
use crate::{Client, Error, Id, Result};

const TEXT: [&str; 8] = [
    "address1",
    "address2",
    "city",
    "postalCode",
    "region",
    "province",
    "country",
    "countryCode",
];
const FILTERABLE: [&str; 4] = ["id", "typeId", "ownerTypeId", "ownerId"];

/// Operations on the single address stored directly on each lead.
pub struct LeadAddresses<'a>(&'a Client);

impl<'a> Crm<'a> {
    /// Access lead addresses by lead ID.
    pub fn lead_addresses(&self) -> LeadAddresses<'a> {
        LeadAddresses(self.0)
    }

    /// Export one page of addresses as a Bitrix24 administrator. The default
    /// projection contains only the address ID. Only `id` is sortable.
    pub async fn address_list(&self, params: &ListParams) -> Result<Vec<DirectoryAddress>> {
        const METHOD: &str = "crm.address.list";
        restv3::check_request(self.0, METHOD, None)?;
        let (body, filter) = list_request(params)?;
        let rows: Vec<DirectoryAddress> = Reply::Items.request(self.0, METHOD, &body).await?;
        for row in &rows {
            row.check(params.select.as_deref(), &filter)?;
        }
        Ok(rows)
    }
}

write_fields! {
    /// Partial update. Omit a field to keep it or send an empty string to clear it.
    LeadAddressFields {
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

impl LeadAddressFields {
    fn checked(&self) -> Result<Map<String, Value>> {
        let fields = self.values();
        let mut supplied = false;
        for (key, value) in &fields {
            if key.trim().is_empty()
                || [
                    "id",
                    "typeId",
                    "leadId",
                    "requisiteId",
                    "ownerTypeId",
                    "ownerId",
                    "contactId",
                    "companyId",
                    "fields",
                    "auth",
                ]
                .iter()
                .any(|name| key.trim().eq_ignore_ascii_case(name))
            {
                return Err(Error::Params("invalid lead address field".into()));
            }
            if TEXT.contains(&key.as_str()) {
                if !value.is_string() {
                    return Err(Error::Params("expected a string address field".into()));
                }
                supplied = true;
            }
        }
        if !supplied {
            return Err(Error::Params("expected at least one address field".into()));
        }
        Ok(fields)
    }
}

record! {
    /// A complete lead address. An unset address has eight empty strings.
    LeadAddress, false, {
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

record! {
    /// Selected address fields across leads, contacts and companies.
    /// The address ID is independent of the owner ID. Leads have requisite ID zero.
    DirectoryAddress, false, {
        id: Id => "id",
        type_id: Id => "typeId",
        owner_type_id: Id => "ownerTypeId",
        owner_id: Id => "ownerId",
        requisite_id: Id => "requisiteId",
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

impl LeadAddresses<'_> {
    /// Create or patch the lead's address. Return the exact boolean in `result.result`.
    pub async fn set(&self, lead_id: Id, fields: &LeadAddressFields) -> Result<bool> {
        const METHOD: &str = "crm.lead.address.set";
        restv3::check_request(self.0, METHOD, Some(lead_id))?;
        let body = json!({"id":lead_id, "fields":fields.checked()?});
        Reply::LeadStatus(lead_id)
            .request(self.0, METHOD, &body)
            .await
    }

    /// Read all eight address fields using the lead ID, even for an unset address.
    pub async fn get(&self, lead_id: Id) -> Result<LeadAddress> {
        const METHOD: &str = "crm.lead.address.get";
        restv3::check_request(self.0, METHOD, Some(lead_id))?;
        let item: LeadAddress = Reply::LeadItem(lead_id)
            .request(self.0, METHOD, &json!({"id":lead_id}))
            .await?;
        let fields = object(&item.raw, &mut None).ok_or(Error::Protocol("invalid lead address"))?;
        check_lead(&fields, lead_id)?;
        if ["id", "typeId", "requisiteId", "contactId", "companyId"]
            .iter()
            .any(|k| fields.contains_key(*k))
            || TEXT.iter().any(|k| !present(&fields, k))
        {
            return Err(Error::Protocol(
                "expected a complete lead address without an address key",
            ));
        }
        Ok(item)
    }

    /// Remove the address, keeping the lead. Return the server's boolean unchanged.
    pub async fn delete(&self, lead_id: Id) -> Result<bool> {
        const METHOD: &str = "crm.lead.address.delete";
        restv3::check_request(self.0, METHOD, Some(lead_id))?;
        Reply::LeadStatus(lead_id)
            .request(self.0, METHOD, &json!({"id":lead_id}))
            .await
    }
}

fn present(fields: &Section<'_>, key: &str) -> bool {
    fields
        .get(key)
        .is_some_and(|raw| raw.is_some_and(|v| v.get() != "null"))
}

impl DirectoryAddress {
    fn check(&self, select: Option<&[String]>, filter: &AddressFilter<'_>) -> Result<()> {
        let fields = object(&self.raw, &mut None).ok_or(Error::Protocol("invalid address row"))?;
        let selected = |key: &str| {
            select.map_or(key == "id", |keys| {
                keys.iter().any(|k| k == key || k == "*")
            })
        };
        for key in FILTERABLE.into_iter().chain(["requisiteId"]).chain(TEXT) {
            if (selected(key) || fields.contains_key(key)) && !present(&fields, key) {
                return Err(Error::Protocol("missing or null address field"));
            }
        }
        if [self.id, self.type_id, self.owner_id].contains(&Some(Id(0))) {
            return Err(Error::Protocol("expected positive address IDs"));
        }

        // Leads have no requisite. The documented contact example also returns zero.
        // Keep the same possible owner through all AND/OR branches.
        let consistent = [Id(1), Id(3), Id(4)].into_iter().any(|owner| {
            self.owner_type_id.is_none_or(|id| id == owner)
                && (owner != Id(1) || self.requisite_id.is_none_or(|id| id == Id(0)))
                && filter.matches(|key| match key {
                    "id" => self.id,
                    "typeId" => self.type_id,
                    "ownerId" => self.owner_id,
                    "ownerTypeId" => Some(owner),
                    _ => None,
                })
        });
        if !consistent {
            return Err(Error::Protocol(
                "conflicting address owner, requisite or filter",
            ));
        }
        Ok(())
    }
}

// An AND constraint also applies inside OR branches. A hidden field must
// have at least one possible value across the complete filter. Check each
// finite set separately, without a Cartesian product or filling in row data.
struct AddressFilter<'a> {
    conditions: Vec<Condition<'a>>,
    domains: Vec<(&'static str, Vec<Id>)>,
}

impl AddressFilter<'_> {
    fn matches(&self, projected: impl Fn(&str) -> Option<Id>) -> bool {
        let known = |key: &str| {
            projected(key).or_else(|| {
                self.domains
                    .iter()
                    .find_map(|(field, ids)| (*field == key && ids.len() == 1).then(|| ids[0]))
            })
        };
        self.conditions.iter().all(|c| c.matches(&known))
            && self.domains.iter().all(|(field, ids)| {
                known(field).is_some()
                    || ids.iter().any(|&id| {
                        let candidate =
                            |key: &str| if key == *field { Some(id) } else { known(key) };
                        self.conditions.iter().all(|c| c.matches(&candidate))
                    })
            })
    }
}

enum Condition<'a> {
    Group {
        any: bool,
        children: Vec<Self>,
    },
    Test {
        field: &'a str,
        op: &'a str,
        ids: Vec<Id>,
    },
}

impl<'a> Condition<'a> {
    fn parse(value: &'a Value) -> Result<Self> {
        let invalid = || Error::Params("invalid address filter".into());
        if let Some(group) = value.as_object() {
            let children = group
                .get("conditions")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            if children.is_empty()
                || group.get("type").is_some_and(|v| v != "filter")
                || group
                    .keys()
                    .any(|k| !matches!(k.as_str(), "conditions" | "logic" | "type"))
            {
                return Err(invalid());
            }
            let any = match group.get("logic") {
                None => false,
                Some(v) if v == "and" => false,
                Some(v) if v == "or" => true,
                _ => return Err(invalid()),
            };
            return Ok(Self::Group {
                any,
                children: children.iter().map(Self::parse).collect::<Result<_>>()?,
            });
        }
        let (field, op, operand) = match value.as_array().ok_or_else(invalid)?.as_slice() {
            [Value::String(key), v] => (key.as_str(), if v.is_array() { "in" } else { "=" }, v),
            [Value::String(key), Value::String(op), v] => (key.as_str(), op.as_str(), v),
            _ => return Err(invalid()),
        };
        if !FILTERABLE.contains(&field) {
            return Err(invalid());
        }
        let values = match (op, operand) {
            ("in", Value::Array(values)) if !values.is_empty() => values.as_slice(),
            ("between", Value::Array(values)) if values.len() == 2 => values.as_slice(),
            ("=" | "!=" | ">" | ">=" | "<" | "<=", v) => std::slice::from_ref(v),
            _ => return Err(invalid()),
        };
        let mut ids = Vec::with_capacity(values.len());
        for v in values {
            let id = v.as_u64().ok_or_else(invalid)?;
            if (field == "ownerTypeId" && !matches!(id, 1 | 3 | 4))
                || (id == 0 && matches!(op, "=" | "in"))
            {
                return Err(invalid());
            }
            ids.push(Id(id));
        }
        // Keep the request intact. Sort only the internal membership table.
        if op == "in" {
            ids.sort_unstable();
            ids.dedup();
        }
        Ok(Self::Test { field, op, ids })
    }

    fn domain(&self, key: &str) -> Option<&[Id]> {
        match self {
            Self::Group {
                any: false,
                children,
            } => children
                .iter()
                .filter_map(|c| c.domain(key))
                .min_by_key(|ids| ids.len()),
            Self::Test {
                field,
                op: "=" | "in",
                ids,
            } if *field == key => Some(ids),
            _ => None,
        }
    }

    fn matches(&self, lookup: &impl Fn(&str) -> Option<Id>) -> bool {
        match self {
            Self::Group {
                any: true,
                children,
            } => children.iter().any(|c| c.matches(lookup)),
            Self::Group {
                any: false,
                children,
            } => children.iter().all(|c| c.matches(lookup)),
            Self::Test { field, op, ids } => lookup(field).is_none_or(|id| match *op {
                ">" => id > ids[0],
                ">=" => id >= ids[0],
                "<" => id < ids[0],
                "<=" => id <= ids[0],
                "!=" => id != ids[0],
                "between" => (ids[0]..=ids[1]).contains(&id),
                _ => ids.binary_search(&id).is_ok(),
            }),
        }
    }
}

fn list_request(params: &ListParams) -> Result<(Value, AddressFilter<'_>)> {
    if params
        .pagination
        .is_some_and(|p| p.page == Some(0) || p.limit == Some(0))
    {
        return Err(Error::Params(
            "expected a positive address page and limit".into(),
        ));
    }
    if params.order.0.iter().any(|key| key.field != "id")
        || params.select.iter().flatten().any(|key| {
            !FILTERABLE.contains(&key.as_str())
                && !TEXT.contains(&key.as_str())
                && !matches!(key.as_str(), "requisiteId" | "*")
        })
    {
        return Err(Error::Params("invalid address selection or order".into()));
    }
    let conditions = params
        .filter
        .iter()
        .flatten()
        .map(Condition::parse)
        .collect::<Result<Vec<_>>>()?;
    let domains = FILTERABLE
        .into_iter()
        .filter_map(|key| {
            conditions
                .iter()
                .filter_map(|c| c.domain(key))
                .min_by_key(|ids| ids.len())
                .map(|ids| (key, ids.to_vec()))
        })
        .collect();
    let filter = AddressFilter {
        conditions,
        domains,
    };
    if !filter.matches(|_| None) {
        return Err(Error::Params("conflicting address ID filters".into()));
    }
    // The shared serializer checks duplicate sort keys and retains explicit zero offsets.
    let mut body = serde_json::to_value(params)
        .map_err(|_| Error::Params("invalid address list parameters".into()))?;
    if let Some(Value::String(direction)) = body.get_mut("order").and_then(|o| o.get_mut("id")) {
        direction.make_ascii_lowercase();
    }
    Ok((body, filter))
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/typed-lead-addresses.md")]
struct LeadAddressesGuide;

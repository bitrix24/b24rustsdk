//! Legacy REST v1 links between CRM items and the two parties' requisites.
//! Use [Client::requisite_links] with the CRM scope.

use std::collections::HashSet;

use serde::Serialize;
use serde_json::{json, Map, Value};

pub use super::crm::items::{Direction, EntityTypeId, Field, Fields, Order, Sort};
use crate::{response::object, CallOptions, Client, Error, Id, Result};

/// Old-style invoices. New invoices use [EntityTypeId::SMART_INVOICE].
pub const LEGACY_INVOICE: EntityTypeId = EntityTypeId::new(5);

/// One link per CRM item. The two components travel as top-level parameters
/// for reads and removal, and inside uppercase `fields` for registration.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkKey {
    /// Deal, invoice, quote or smart process type.
    pub entity_type_id: EntityTypeId,
    /// Positive ID of the item within its type.
    pub entity_id: Id,
}

impl LinkKey {
    /// Identify a link by the CRM item, not by the selected requisite.
    pub fn new(entity_type_id: EntityTypeId, entity_id: Id) -> Self {
        Self {
            entity_type_id,
            entity_id,
        }
    }

    fn check(self) -> Result<()> {
        if !supported(self.entity_type_id.get()) || self.entity_id == Id(0) {
            return Err(Error::Params("invalid requisite link key".into()));
        }
        Ok(())
    }

    fn fields(self) -> Map<String, Value> {
        [
            ("ENTITY_TYPE_ID".into(), json!(self.entity_type_id)),
            ("ENTITY_ID".into(), json!(self.entity_id)),
        ]
        .into_iter()
        .collect()
    }
}

fn supported(kind: u64) -> bool {
    matches!(kind, 2 | 5 | 7 | 31 | 128..=191) || (kind >= 1030 && kind.is_multiple_of(2))
}

/// Full replacement. The default explicitly clears both parties' selections.
#[derive(Clone, Copy, Default)]
pub struct LinkFields {
    /// Client requisite, or zero for none.
    pub requisite_id: Id,
    /// Client bank detail, or zero for none.
    pub bank_detail_id: Id,
    /// Selling company's requisite, or zero for none.
    pub mc_requisite_id: Id,
    /// Selling company's bank detail, or zero for none.
    pub mc_bank_detail_id: Id,
}

fn valid_pair(requisite: Id, bank: Id) -> bool {
    requisite != Id(0) || bank == Id(0)
}

record! {
    /// One link or a list projection. Zero is a real selection value.
    RequisiteLink, false, {
        entity_type_id: EntityTypeId => "ENTITY_TYPE_ID",
        entity_id: Id => "ENTITY_ID",
        requisite_id: Id => "REQUISITE_ID",
        bank_detail_id: Id => "BANK_DETAIL_ID",
        mc_requisite_id: Id => "MC_REQUISITE_ID",
        mc_bank_detail_id: Id => "MC_BANK_DETAIL_ID",
    }
}

const COLUMNS: [&str; 6] = [
    "ENTITY_TYPE_ID",
    "ENTITY_ID",
    "REQUISITE_ID",
    "BANK_DETAIL_ID",
    "MC_REQUISITE_ID",
    "MC_BANK_DETAIL_ID",
];

impl RequisiteLink {
    /// The complete key, if both parts were returned.
    pub fn key(&self) -> Option<LinkKey> {
        Some(LinkKey::new(self.entity_type_id?, self.entity_id?))
    }

    fn id(&self, field: &str) -> Option<Id> {
        match field {
            "ENTITY_TYPE_ID" => self.entity_type_id.map(|kind| Id(kind.get())),
            "ENTITY_ID" => self.entity_id,
            "REQUISITE_ID" => self.requisite_id,
            "BANK_DETAIL_ID" => self.bank_detail_id,
            "MC_REQUISITE_ID" => self.mc_requisite_id,
            "MC_BANK_DETAIL_ID" => self.mc_bank_detail_id,
            _ => None,
        }
    }

    // Only use filter values for consistency checks. Never fill omitted fields
    // in the returned projection or change the original JSON.
    fn check(
        &self,
        select: Option<&[String]>,
        filter: &[Condition<'_>],
    ) -> Result<Option<LinkKey>> {
        let all = select.is_none_or(|s| s.is_empty() || s.iter().any(|k| k == "*"));
        // record! decodes null and absent fields alike. Only omission is legal.
        let projected = if all {
            None
        } else {
            object(&self.raw, &mut None)
        };
        for field in COLUMNS {
            if let Some(id) = self.id(field) {
                if !valid_id(field, id) || filter.iter().any(|c| c.field == field && !c.matches(id))
                {
                    return Err(Error::Protocol("unexpected requisite link ID"));
                }
            } else if all
                || select.is_some_and(|s| s.iter().any(|k| k == field))
                || projected
                    .as_ref()
                    .is_some_and(|keys| keys.contains_key(field))
            {
                return Err(Error::Protocol("missing or null requisite link field"));
            }
        }
        let known = |field: &str| self.id(field).or_else(|| exact(filter, field));
        if !pairs_match(filter, known) {
            return Err(Error::Protocol("bank detail without its requisite"));
        }
        Ok(known("ENTITY_TYPE_ID")
            .zip(known("ENTITY_ID"))
            .map(|(kind, id)| LinkKey::new(EntityTypeId::new(kind.get()), id)))
    }
}

/// The two documented successful HTTP response shapes for [RequisiteLinks::get].
#[derive(Clone, Debug)]
pub enum GetResult {
    /// The link for the requested item, including an all-zero selection.
    Link(RequisiteLink),
    /// The portal returned literal `false` for an unsupported or invalid key.
    False,
}

/// One page of links. Field names are uppercase REST v1 codes.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// An omitted or empty projection requests all six fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    /// Numeric conditions, including operator prefixes such as `@ENTITY_TYPE_ID`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Map<String, Value>>,
    /// Highest priority first. Duplicate keys fail serialization.
    #[serde(skip_serializing_if = "empty_order")]
    pub order: Order,
    /// Offset or a negative value for the first page without a count.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

/// Links in server order and the outer REST v1 pagination metadata.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Projected links from the direct result array.
    pub links: Vec<RequisiteLink>,
    /// Next offset if provided.
    pub next: Option<u64>,
    /// Number of matches if counted.
    pub total: Option<u64>,
}

fn valid_id(field: &str, id: Id) -> bool {
    match field {
        "ENTITY_TYPE_ID" => supported(id.get()),
        "ENTITY_ID" => id != Id(0),
        _ => true,
    }
}

// Unknown filters can be ignored silently by the portal. Parse them once
// before HTTP and compare only fields actually present in each returned row.
struct Condition<'a> {
    field: &'a str,
    op: &'a str,
    ids: Vec<Id>,
}

impl<'a> Condition<'a> {
    fn parse(key: &'a str, value: &Value) -> Result<Self> {
        let field = key.trim_start_matches(['!', '=', '>', '<', '@']);
        let op = &key[..key.len() - field.len()];
        let invalid = || Error::Params("invalid requisite link filter".into());
        if !COLUMNS.contains(&field) {
            return Err(invalid());
        }
        let values = match op {
            "@" | "!@" => value
                .as_array()
                .filter(|v| !v.is_empty())
                .ok_or_else(invalid)?
                .as_slice(),
            "" | "=" | "!" | "!=" | ">" | ">=" | "<" | "<=" => std::slice::from_ref(value),
            _ => return Err(invalid()),
        };
        let mut ids = Vec::with_capacity(values.len());
        for v in values {
            let id = match v {
                Value::String(s) if s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
                _ => v.as_u64().map(Id),
            }
            .ok_or_else(invalid)?;
            // Bounds such as >ENTITY_ID: 0 are not themselves item IDs.
            if !matches!(op, ">" | ">=" | "<" | "<=") && !valid_id(field, id) {
                return Err(invalid());
            }
            ids.push(id);
        }
        Ok(Self { field, op, ids })
    }

    fn matches(&self, id: Id) -> bool {
        match self.op {
            ">" => id > self.ids[0],
            ">=" => id >= self.ids[0],
            "<" => id < self.ids[0],
            "<=" => id <= self.ids[0],
            "!" | "!=" | "!@" => !self.ids.contains(&id),
            _ => self.ids.contains(&id),
        }
    }
}

fn exact(filter: &[Condition<'_>], field: &str) -> Option<Id> {
    filter
        .iter()
        .find(|c| c.field == field && matches!(c.op, "" | "=" | "@") && c.ids.len() == 1)
        .map(|c| c.ids[0])
}

fn pairs_match(filter: &[Condition<'_>], id: impl Fn(&str) -> Option<Id>) -> bool {
    [
        ("REQUISITE_ID", "BANK_DETAIL_ID"),
        ("MC_REQUISITE_ID", "MC_BANK_DETAIL_ID"),
    ]
    .into_iter()
    .all(|(parent, bank)| {
        // A zero requisite forces the bank ID to zero. Test that one possible
        // value against every condition without inferring an exact ID from a range.
        id(parent) != Some(Id(0))
            || (id(bank).is_none_or(|b| b == Id(0))
                && filter.iter().all(|c| c.field != bank || c.matches(Id(0))))
    })
}

impl ListParams {
    /// Filter by both exact components of a CRM link key.
    pub fn for_key(key: LinkKey) -> Result<Self> {
        key.check()?;
        Ok(Self {
            filter: Some(key.fields()),
            ..Self::default()
        })
    }

    fn check(&self) -> Result<Vec<Condition<'_>>> {
        if self
            .select
            .iter()
            .flatten()
            .any(|s| s != "*" && !COLUMNS.contains(&s.as_str()))
            || self
                .order
                .0
                .iter()
                .any(|s| !COLUMNS.contains(&s.field.as_str()))
        {
            return Err(Error::Params(
                "invalid requisite link selection or order".into(),
            ));
        }
        let filter = self
            .filter
            .iter()
            .flatten()
            .map(|(k, v)| Condition::parse(k, v))
            .collect::<Result<Vec<_>>>()?;
        if filter
            .iter()
            .any(|c| exact(&filter, c.field).is_some_and(|id| !c.matches(id)))
            || !pairs_match(&filter, |name| exact(&filter, name))
        {
            return Err(Error::Params("conflicting requisite link filters".into()));
        }
        Ok(filter)
    }
}

/// REST v1 compatibility methods for CRM requisite links.
pub struct RequisiteLinks<'a>(&'a Client);

impl Client {
    /// Borrow this client for legacy CRM requisite links.
    pub fn requisite_links(&self) -> RequisiteLinks<'_> {
        RequisiteLinks(self)
    }
}

impl RequisiteLinks<'_> {
    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.0)
    }

    /// Read the direct field description map.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.requisite.link.fields";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let invalid = Error::Protocol("invalid requisite link field map");
        let entries = object(&response.result, &mut None)
            .filter(|m| !m.is_empty())
            .ok_or(invalid)?;
        entries
            .into_iter()
            .map(|(name, raw)| {
                if name.trim().is_empty() || matches!(&*name, "fields" | "result") {
                    return Err(Error::Protocol("unexpected requisite link field key"));
                }
                let raw = raw.ok_or(Error::Protocol("duplicate requisite link field"))?;
                let field: Field = serde_json::from_str(raw.get())
                    .map_err(|_| Error::Protocol("invalid requisite link field"))?;
                if field
                    .field_type
                    .as_deref()
                    .is_none_or(|t| t.trim().is_empty())
                {
                    return Err(Error::Protocol("missing requisite link field type"));
                }
                Ok((name.into_owned(), field))
            })
            .collect()
    }

    /// Read one complete link and check both key components. A REST error stays an error.
    pub async fn get(&self, key: LinkKey) -> Result<GetResult> {
        const METHOD: &str = "crm.requisite.link.get";
        let client = self.v1(METHOD)?;
        key.check()?;
        let response = client
            .call_opts(METHOD, &key, CallOptions::idempotent())
            .await?;
        if response.result.get() == "false" {
            return Ok(GetResult::False);
        }
        let link: RequisiteLink = response
            .decode()
            .map_err(|_| Error::Protocol("expected a requisite link or false"))?;
        if link.check(None, &[])? != Some(key) {
            return Err(Error::Protocol("unexpected requisite link key"));
        }
        Ok(GetResult::Link(link))
    }

    /// Read one page and check the selected fields and filter against each row.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.requisite.link.list";
        let client = self.v1(METHOD)?;
        let filter = params.check()?;
        let response = client
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let links: Vec<RequisiteLink> = response
            .decode()
            .map_err(|_| Error::Protocol("expected a requisite link array"))?;
        let mut keys = HashSet::new();
        for row in &links {
            let known_key = row.check(params.select.as_deref(), &filter)?;
            if known_key.is_some_and(|key| !keys.insert(key)) {
                return Err(Error::Protocol("duplicate requisite link key"));
            }
        }
        Ok(ListResult {
            links,
            next: response.next,
            total: response.total,
        })
    }

    /// Replace both parties' selections in one request, including explicit zeros.
    pub async fn register(&self, key: LinkKey, fields: &LinkFields) -> Result<bool> {
        const METHOD: &str = "crm.requisite.link.register";
        let client = self.v1(METHOD)?;
        key.check()?;
        if !valid_pair(fields.requisite_id, fields.bank_detail_id)
            || !valid_pair(fields.mc_requisite_id, fields.mc_bank_detail_id)
        {
            return Err(Error::Params(
                "bank detail requires its own requisite".into(),
            ));
        }
        let mut body = key.fields();
        body.insert("REQUISITE_ID".into(), json!(fields.requisite_id));
        body.insert("BANK_DETAIL_ID".into(), json!(fields.bank_detail_id));
        body.insert("MC_REQUISITE_ID".into(), json!(fields.mc_requisite_id));
        body.insert("MC_BANK_DETAIL_ID".into(), json!(fields.mc_bank_detail_id));
        client
            .call(METHOD, &json!({"fields":body}))
            .await?
            .decode()
            .map_err(|_| Error::Protocol("expected a boolean link registration result"))
    }

    /// Remove the link, preserving the portal's boolean result.
    pub async fn unregister(&self, key: LinkKey) -> Result<bool> {
        const METHOD: &str = "crm.requisite.link.unregister";
        let client = self.v1(METHOD)?;
        key.check()?;
        client
            .call(METHOD, &key)
            .await?
            .decode()
            .map_err(|_| Error::Protocol("expected a boolean link removal result"))
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-requisite-links.md")]
struct RequisiteLinksGuide;

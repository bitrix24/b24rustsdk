//! REST v3 requisite records for a company or contact.

use serde_json::{json, Map, Value};

use super::{Owner, Requisites};
use crate::typed::restv3::{self, Direction, GetParams, Pagination};
use crate::{Error, Id, Result};

record! {
    /// Selected requisite fields. The original object, including any additional
    /// preset fields, is available in `raw`.
    Requisite, false, {
        id: Id => "id",
        company_id: Id => "companyId",
        contact_id: Id => "contactId",
        preset_id: Id => "presetId",
        name: String => "name",
        active: bool => "active",
        sort: i64 => "sort",
        xml_id: String => "xmlId",
        originator_id: String => "originatorId",
        company_title: String => "companyTitle",
        company_full_name: String => "companyFullName",
        first_name: String => "firstName",
        last_name: String => "lastName",
        second_name: String => "secondName",
        inn: String => "inn",
        kpp: String => "kpp",
        ogrn: String => "ogrn",
        addresses: Vec<Map<String, Value>> => "addresses",
        bank_requisites: Vec<Map<String, Value>> => "bankRequisites",
    }
}

/// One page for a single owner. The client builds the required equality filter.
#[derive(Clone, Debug)]
pub struct ListParams {
    /// Company or contact ID, depending on the selected [Owner].
    pub owner_id: Id,
    /// Fields to return, including nested paths. Defaults to the ID alone.
    pub select: Option<Vec<String>>,
    /// Direction of the only supported sort key, `id`.
    pub order: Option<Direction>,
    /// Use a positive limit and/or a zero-based offset. Leave `page` unset.
    pub pagination: Option<Pagination>,
}

impl ListParams {
    /// Request the first page with the default projection and ordering.
    pub fn new(owner_id: Id) -> Self {
        Self {
            owner_id,
            select: None,
            order: None,
            pagination: None,
        }
    }
}

write_fields! {
    /// Writable fields. Use `extra` for other fields allowed by the preset.
    /// Omitted values are left unchanged on update.
    RequisiteFields {
        preset_id: Id => "presetId",
        name: String => "name",
        active: bool => "active",
        sort: i64 => "sort",
        xml_id: String => "xmlId",
        originator_id: String => "originatorId",
        company_title: String => "companyTitle",
        company_full_name: String => "companyFullName",
        first_name: String => "firstName",
        last_name: String => "lastName",
        second_name: String => "secondName",
        inn: String => "inn",
        kpp: String => "kpp",
        ogrn: String => "ogrn",
    }
}

impl RequisiteFields {
    /// Supply the required preset and name for creation.
    pub fn new(preset_id: Id, name: impl Into<String>) -> Self {
        Self {
            preset_id: Some(preset_id),
            name: Some(name.into()),
            ..Self::default()
        }
    }

    fn checked_values(&self, creating: bool) -> Result<Map<String, Value>> {
        for key in self.extra.keys() {
            match key.to_ascii_lowercase().as_str() {
                "id" | "companyid" | "contactid" | "ownerid" | "ownertypeid" | "addresses"
                | "bankrequisites" | "createdtime" | "updatedtime" | "createdbyid"
                | "updatedbyid" => {
                    return Err(Error::Params("reserved requisite field".into()));
                }
                "presetid" if key != "presetId" => {
                    return Err(Error::Params("expected presetId in camelCase".into()));
                }
                "name" if key != "name" => {
                    return Err(Error::Params("expected lowercase name".into()));
                }
                _ => {}
            }
        }
        let fields = self.values();
        if (creating || fields.contains_key("presetId"))
            && fields.get("presetId").and_then(Value::as_u64).unwrap_or(0) == 0
        {
            return Err(Error::Params("expected a positive preset ID".into()));
        }
        if (creating || fields.contains_key("name"))
            && fields
                .get("name")
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::Params("expected a nonempty requisite name".into()));
        }
        Ok(fields)
    }
}

fn owner_key(owner: Owner) -> &'static str {
    match owner {
        Owner::Company => "companyId",
        Owner::Contact => "contactId",
    }
}

fn selects_id(select: Option<&[String]>) -> bool {
    select.is_none_or(|fields| fields.iter().any(|field| field == "id"))
}

impl Requisite {
    fn check_identity(
        &self,
        owner: Owner,
        needs_id: bool,
        expected_id: Option<Id>,
        expected_owner_id: Option<Id>,
    ) -> Result<()> {
        let invalid = |value: Option<Id>, expected: Option<Id>| {
            value == Some(Id(0))
                || value
                    .zip(expected)
                    .is_some_and(|(actual, wanted)| actual != wanted)
        };
        if (needs_id && self.id.is_none()) || invalid(self.id, expected_id) {
            return Err(Error::Protocol("missing or unexpected requisite ID"));
        }
        let (actual, other) = match owner {
            Owner::Company => (self.company_id, self.contact_id),
            Owner::Contact => (self.contact_id, self.company_id),
        };
        if other.is_some() || invalid(actual, expected_owner_id) {
            return Err(Error::Protocol("unexpected requisite owner"));
        }
        if self.preset_id == Some(Id(0)) {
            return Err(Error::Protocol("expected a positive requisite preset ID"));
        }
        Ok(())
    }
}

impl Requisites<'_> {
    /// Get a requisite by its own ID. Select `addresses` or `bankRequisites`
    /// to include related records. An explicit selection may omit `id`.
    pub async fn get(&self, params: &GetParams) -> Result<Requisite> {
        let method = self.method("crm.company.requisite.get", "crm.contact.requisite.get");
        restv3::check_request(self.client, method, Some(params.id))?;
        let item: Requisite = restv3::get(self.client, method, params).await?;
        let needs_id = selects_id(params.select.as_deref());
        item.check_identity(self.owner, needs_id, Some(params.id), None)?;
        Ok(item)
    }

    /// List one page of requisites for the given company or contact ID.
    pub async fn list(&self, params: &ListParams) -> Result<Vec<Requisite>> {
        let method = self.method("crm.company.requisite.list", "crm.contact.requisite.list");
        restv3::check_request(self.client, method, Some(params.owner_id))?;
        let mut query = json!({"filter": [[owner_key(self.owner), "=", params.owner_id]]});
        if let Some(select) = &params.select {
            query["select"] = json!(select);
        }
        if let Some(order) = params.order {
            let direction = match order {
                Direction::Asc => "asc",
                Direction::Desc => "desc",
            };
            query["order"] = json!({"id": direction});
        }
        if let Some(pagination) = params.pagination {
            if pagination.page.is_some() || pagination.limit == Some(0) {
                return Err(Error::Params(
                    "expected offset pagination with a positive limit".into(),
                ));
            }
            query["pagination"] = json!(pagination);
        }
        let rows: Vec<Requisite> = restv3::list(self.client, method, &query).await?;
        let needs_id = selects_id(params.select.as_deref());
        for item in &rows {
            item.check_identity(self.owner, needs_id, None, Some(params.owner_id))?;
        }
        Ok(rows)
    }

    /// Create a requisite for the given company or contact. Returns the
    /// positive `result.id`. Both preset and nonempty name are required.
    pub async fn add(&self, owner_id: Id, fields: &RequisiteFields) -> Result<Id> {
        let method = self.method("crm.company.requisite.add", "crm.contact.requisite.add");
        restv3::check_request(self.client, method, Some(owner_id))?;
        let mut values = fields.checked_values(true)?;
        values.insert(owner_key(self.owner).into(), json!(owner_id));
        restv3::add_id(self.client, method, values).await
    }

    /// Update a requisite by its own ID and return the server's boolean flag.
    /// The preset may change, but the owner is immutable.
    pub async fn update(&self, id: Id, fields: &RequisiteFields) -> Result<bool> {
        let method = self.method(
            "crm.company.requisite.update",
            "crm.contact.requisite.update",
        );
        restv3::check_request(self.client, method, Some(id))?;
        restv3::update(self.client, method, id, fields.checked_values(false)?).await
    }

    /// Delete the requisite and its addresses and bank details by requisite ID.
    /// Returns the boolean in `result.result`.
    pub async fn delete(&self, id: Id) -> Result<bool> {
        let method = self.method(
            "crm.company.requisite.delete",
            "crm.contact.requisite.delete",
        );
        restv3::delete(self.client, method, id).await
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../../docs/typed-owner-requisites.md")]
struct OwnerRequisitesGuide;

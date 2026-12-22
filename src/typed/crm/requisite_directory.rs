//! REST v3 cross-owner requisite search and bank accounts of a single owner.

use super::{requisites::banks::BankRequisite, Crm};
use crate::typed::restv3::{self, ListParams};
use crate::{Client, Error, Id, Result};
use serde_json::{json, Value};

/// Read one page at a time using the client's timeout and read retry policy.
pub struct RequisiteDirectory<'a>(&'a Client);

impl<'a> Crm<'a> {
    /// Search requisites across owners or list all bank details of one owner.
    pub fn requisite_directory(&self) -> RequisiteDirectory<'a> {
        RequisiteDirectory(self.0)
    }
}

record! {
    /// Requisite projection with an owner type (3 for contacts, 4 for companies)
    /// and owner ID. Other country-specific fields remain available in `raw`.
    DirectoryRequisite, false, {
        id: Id => "id",
        owner_type_id: Id => "ownerTypeId",
        owner_id: Id => "ownerId",
        preset_id: Id => "presetId",
        name: String => "name",
        active: bool => "active",
        sort: i64 => "sort",
        xml_id: String => "xmlId",
        originator_id: String => "originatorId",
        created_time: String => "createdTime",
        updated_time: String => "updatedTime",
        created_by_id: Id => "createdById",
        updated_by_id: Id => "updatedById",
        company_title: String => "companyTitle",
        company_full_name: String => "companyFullName",
        full_name: String => "fullName",
        first_name: String => "firstName",
        last_name: String => "lastName",
        second_name: String => "secondName",
        inn: String => "inn",
        kpp: String => "kpp",
        ogrn: String => "ogrn",
        ogrnip: String => "ogrnip",
        vat_number: String => "vatNumber",
    }
}

// Keep ListParams' omission rules, sort priority and duplicate-key check.
fn list_body(params: &ListParams) -> Result<Value> {
    if params
        .pagination
        .is_some_and(|p| p.page.is_some() || p.limit == Some(0))
    {
        return Err(Error::Params(
            "expected a positive limit and optional offset".into(),
        ));
    }
    let mut body = serde_json::to_value(params)
        .map_err(|_| Error::Params("invalid directory list parameters".into()))?;
    if let Some(Value::Object(order)) = body.get_mut("order") {
        for value in order.values_mut() {
            if let Value::String(direction) = value {
                direction.make_ascii_lowercase();
            }
        }
    }
    Ok(body)
}

fn selected(params: &ListParams, key: &str, default: bool) -> bool {
    params.select.as_ref().map_or(default, |fields| {
        fields.iter().any(|field| field == key || field == "*")
    })
}

fn directory_field(field: &str) -> bool {
    !matches!(
        field.split('.').next(),
        Some("" | "companyId" | "contactId" | "addresses" | "bankRequisites")
    )
}

// Accept both conditions and groups. The portal determines which preset
// fields and operators are available.
fn directory_condition(condition: &Value) -> bool {
    if let Some(group) = condition.get("conditions").and_then(Value::as_array) {
        return condition.get("type").is_none_or(|kind| kind == "filter")
            && group.iter().all(directory_condition);
    }
    let Some(parts) = condition.as_array() else {
        return false;
    };
    let (field, operator, value) = match parts.as_slice() {
        [Value::String(field), value] => (field, if value.is_array() { "in" } else { "=" }, value),
        [Value::String(field), Value::String(op), value] if !op.is_empty() => {
            (field, op.as_str(), value)
        }
        _ => return false,
    };
    if field == "ownerTypeId" {
        let valid = |v: &Value| matches!(v.as_u64(), Some(3 | 4));
        return match (operator, value) {
            ("in", Value::Array(ids)) => !ids.is_empty() && ids.iter().all(valid),
            ("between", Value::Array(ids)) => ids.len() == 2 && ids.iter().all(valid),
            ("=" | "!=" | ">" | ">=" | "<" | "<=", id) => valid(id),
            _ => false,
        };
    }
    directory_field(field) && field != "name"
}

impl RequisiteDirectory<'_> {
    /// Search company and contact requisites. The default projection is just `id`.
    /// Filter groups may omit `type`. If present, it must be `"filter"` at every level.
    /// For `ownerTypeId`, comparisons take a single 3 or 4, `in` takes a
    /// nonempty list and `between` takes two bounds.
    /// Sort by `id` or `ownerId` and paginate with `limit` and `offset`.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-requisite-list-rest-v3.html)
    pub async fn list(&self, params: &ListParams) -> Result<Vec<DirectoryRequisite>> {
        let method = "crm.requisite.list";
        restv3::check_request(self.0, method, None)?;
        if !params.filter.iter().flatten().all(directory_condition)
            || !params
                .select
                .iter()
                .flatten()
                .all(|key| directory_field(key))
            || params
                .order
                .0
                .iter()
                .any(|sort| !matches!(sort.field.as_str(), "id" | "ownerId"))
        {
            return Err(Error::Params(
                "invalid requisite filter, selection or order".into(),
            ));
        }
        let body = list_body(params)?;
        let rows: Vec<DirectoryRequisite> = restv3::list(self.0, method, &body).await?;
        for row in &rows {
            for (key, value) in [
                ("id", row.id),
                ("ownerId", row.owner_id),
                ("ownerTypeId", row.owner_type_id),
                ("presetId", row.preset_id),
            ] {
                if value == Some(Id(0)) || (value.is_none() && selected(params, key, key == "id")) {
                    return Err(Error::Protocol("missing or invalid requisite identity"));
                }
            }
            if row
                .owner_type_id
                .is_some_and(|id| !matches!(id.get(), 3 | 4))
            {
                return Err(Error::Protocol("unexpected requisite owner type"));
            }
        }
        Ok(rows)
    }

    /// List bank accounts across all requisites of one company, including your own.
    /// A nonempty `name` is required unless excluded by `select`.
    /// Leave `filter` unset. Use `limit` and `offset` for pagination.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-bank-requisite-list-rest-v3.html)
    pub async fn company_banks(
        &self,
        company_id: Id,
        params: &ListParams,
    ) -> Result<Vec<BankRequisite>> {
        self.banks(
            "crm.company.bankrequisite.list",
            "companyId",
            company_id,
            params,
        )
        .await
    }

    /// List bank accounts across all requisites of one contact.
    /// A nonempty `name` is required unless excluded by `select`.
    /// Leave `filter` unset. Use `limit` and `offset` for pagination.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-bank-requisite-list-rest-v3.html)
    pub async fn contact_banks(
        &self,
        contact_id: Id,
        params: &ListParams,
    ) -> Result<Vec<BankRequisite>> {
        self.banks(
            "crm.contact.bankrequisite.list",
            "contactId",
            contact_id,
            params,
        )
        .await
    }

    async fn banks(
        &self,
        method: &'static str,
        owner_key: &str,
        owner_id: Id,
        params: &ListParams,
    ) -> Result<Vec<BankRequisite>> {
        restv3::check_request(self.0, method, Some(owner_id))?;
        if params.filter.is_some() {
            return Err(Error::Params("only the owner filter is supported".into()));
        }
        let owner_field =
            |key: &str| matches!(key, "companyId" | "contactId" | "ownerId" | "ownerTypeId");
        if params.select.iter().flatten().any(|key| owner_field(key))
            || params.order.0.iter().any(|sort| {
                owner_field(&sort.field) || matches!(sort.field.as_str(), "" | "requisiteId")
            })
        {
            return Err(Error::Params("unsupported bank selection or order".into()));
        }
        let mut body = list_body(params)?;
        // This endpoint takes one flat condition, even if the owner has many requisites.
        body["filter"] = json!([owner_key, "=", owner_id]);
        let rows: Vec<BankRequisite> = restv3::list(self.0, method, &body).await?;
        let needs_name = selected(params, "name", true);
        for row in &rows {
            if !row.raw.get().trim_start().starts_with('{') {
                return Err(Error::Protocol("invalid bank requisite object"));
            }
            if needs_name
                && row
                    .name
                    .as_deref()
                    .is_none_or(|name| name.trim().is_empty())
            {
                return Err(Error::Protocol("missing or empty bank requisite name"));
            }
            for (key, value) in [("id", row.id), ("requisiteId", row.requisite_id)] {
                if value == Some(Id(0)) || (value.is_none() && selected(params, key, true)) {
                    return Err(Error::Protocol(
                        "missing or invalid bank requisite identity",
                    ));
                }
            }
        }
        Ok(rows)
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/typed-requisite-directory.md")]
struct RequisiteDirectoryGuide;

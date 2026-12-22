//! REST v3 bank details for one company or contact requisite.

use super::Requisites;
use crate::typed::restv3::{self, GetParams, ListParams};
use crate::{Error, Id, Result};
use serde_json::{json, Map, Value};

record! {
    /// Selected bank details. Country-specific and unknown fields remain in `raw`.
    BankRequisite, true, {
        id: Id => "id",
        requisite_id: Id => "requisiteId",
        name: String => "name",
        comments: String => "comments",
        bank_name: String => "bankName",
        bank_address: String => "bankAddress",
        bik: String => "bik",
        bank_account_number: String => "bankAccountNumber",
        correspondent_account_number: String => "correspondentAccountNumber",
        bank_account_currency: String => "bankAccountCurrency",
        bank_account_holder_name: String => "bankAccountHolderName",
        bank_account_type: String => "bankAccountType",
        bank_code: String => "bankCode",
        bank_agency_name: String => "bankAgencyName",
        bank_routing_number: String => "bankRoutingNumber",
        iban: String => "iban",
        swift: String => "swift",
        bic: String => "bic",
        mfo: String => "mfo",
        iik: String => "iik",
        codeb: String => "codeb",
        codeg: String => "codeg",
        rib: String => "rib",
    }
}

impl BankRequisite {
    fn check_identity(
        &self,
        select: Option<&[String]>,
        id: Option<Id>,
        requisite_id: Option<Id>,
    ) -> Result<()> {
        // Name is available for every country, even if no bank-specific
        // fields in the same projection apply to this template.
        if select.is_some_and(|keys| keys.iter().any(|key| key == "name")) && self.name.is_none() {
            return Err(Error::Protocol("missing selected bank requisite name"));
        }
        for (field, actual, expected) in [
            ("id", self.id, id),
            ("requisiteId", self.requisite_id, requisite_id),
        ] {
            let invalid = match actual {
                Some(value) => value == Id(0) || expected.is_some_and(|id| id != value),
                None => select.is_none_or(|keys| keys.iter().any(|key| key == field)),
            };
            if invalid {
                return Err(Error::Protocol("invalid bank requisite identity"));
            }
        }
        Ok(())
    }
}

write_fields! {
    /// Bank fields supported by the requisite's country template.
    /// Use `extra` for additional fields or explicit nulls. Typed values take precedence.
    BankFields {
        name: String => "name",
        comments: String => "comments",
        bank_name: String => "bankName",
        bank_address: String => "bankAddress",
        bik: String => "bik",
        bank_account_number: String => "bankAccountNumber",
        correspondent_account_number: String => "correspondentAccountNumber",
        bank_account_currency: String => "bankAccountCurrency",
        bank_account_holder_name: String => "bankAccountHolderName",
        bank_account_type: String => "bankAccountType",
        bank_code: String => "bankCode",
        bank_agency_name: String => "bankAgencyName",
        bank_routing_number: String => "bankRoutingNumber",
        iban: String => "iban",
        swift: String => "swift",
        bic: String => "bic",
        mfo: String => "mfo",
        iik: String => "iik",
        codeb: String => "codeb",
        codeg: String => "codeg",
        rib: String => "rib",
    }
}

impl BankFields {
    /// Start a bank requisite with its required display name.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            ..Self::default()
        }
    }

    fn checked_values(&self, creating: bool) -> Result<Map<String, Value>> {
        let fields = self.values();
        if fields.is_empty() || fields.contains_key("id") || fields.contains_key("requisiteId") {
            return Err(Error::Params(
                "supply writable bank fields without IDs".into(),
            ));
        }
        if creating || fields.contains_key("name") {
            let name = fields
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name.trim().is_empty() || name.chars().count() > 255 {
                return Err(Error::Params("invalid bank requisite name".into()));
            }
        }
        Ok(fields)
    }
}

impl Requisites<'_> {
    /// Fetch one bank requisite by its own ID, optionally selecting fields.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-get-rest-v3.html)
    pub async fn bank_get(&self, params: &GetParams) -> Result<BankRequisite> {
        let method = self.method(
            "crm.company.requisite.bankrequisite.get",
            "crm.contact.requisite.bankrequisite.get",
        );
        restv3::check_request(self.client, method, Some(params.id))?;
        let item: BankRequisite = restv3::get(self.client, method, params).await?;
        item.check_identity(params.select.as_deref(), Some(params.id), None)?;
        Ok(item)
    }

    /// Fetch one page for a parent requisite. Leave `filter` unset and use limit/offset.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-list-rest-v3.html)
    pub async fn bank_list(
        &self,
        requisite_id: Id,
        params: &ListParams,
    ) -> Result<Vec<BankRequisite>> {
        let method = self.method(
            "crm.company.requisite.bankrequisite.list",
            "crm.contact.requisite.bankrequisite.list",
        );
        restv3::check_request(self.client, method, Some(requisite_id))?;
        if params.filter.is_some() {
            return Err(Error::Params(
                "bank_list only accepts the requisiteId filter".into(),
            ));
        }
        if params
            .pagination
            .is_some_and(|p| p.page.is_some() || p.limit == Some(0))
        {
            return Err(Error::Params(
                "expected a positive limit and optional offset".into(),
            ));
        }
        if params
            .select
            .iter()
            .flatten()
            .any(|key| matches!(key.as_str(), "companyId" | "contactId"))
            || params
                .order
                .0
                .iter()
                .any(|sort| sort.field == "requisiteId")
        {
            return Err(Error::Params(
                "unsupported bank selection or sort field".into(),
            ));
        }

        let mut body = super::list_body(params)?;
        body["filter"] = json!(["requisiteId", "=", requisite_id]);
        let rows: Vec<BankRequisite> = restv3::list(self.client, method, &body).await?;
        for item in &rows {
            if !item.raw.get().trim_start().starts_with('{') {
                return Err(Error::Protocol("expected a bank requisite object"));
            }
            item.check_identity(params.select.as_deref(), None, Some(requisite_id))?;
        }
        Ok(rows)
    }

    /// Add bank details to a parent requisite and return the created `result.item`.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-add-rest-v3.html)
    pub async fn bank_add(&self, requisite_id: Id, fields: &BankFields) -> Result<BankRequisite> {
        let method = self.method(
            "crm.company.requisite.bankrequisite.add",
            "crm.contact.requisite.bankrequisite.add",
        );
        restv3::check_request(self.client, method, Some(requisite_id))?;
        let mut values = fields.checked_values(true)?;
        values.insert("requisiteId".into(), json!(requisite_id));
        let item: BankRequisite = restv3::add_item(self.client, method, values).await?;
        item.check_identity(None, None, Some(requisite_id))?;
        Ok(item)
    }

    /// Change only supplied fields and return the updated `result.item`.
    /// The parent requisite cannot be changed.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-update-rest-v3.html)
    pub async fn bank_update(&self, id: Id, fields: &BankFields) -> Result<BankRequisite> {
        let method = self.method(
            "crm.company.requisite.bankrequisite.update",
            "crm.contact.requisite.bankrequisite.update",
        );
        restv3::check_request(self.client, method, Some(id))?;
        let params = json!({"id": id, "fields": fields.checked_values(false)?});
        let item: BankRequisite = restv3::write_item(self.client, method, &params).await?;
        item.check_identity(None, Some(id), None)?;
        Ok(item)
    }

    /// Delete bank details by their own ID and return the server's boolean.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-requisite-bank-requisite-delete-rest-v3.html)
    pub async fn bank_delete(&self, id: Id) -> Result<bool> {
        let method = self.method(
            "crm.company.requisite.bankrequisite.delete",
            "crm.contact.requisite.bankrequisite.delete",
        );
        restv3::delete(self.client, method, id).await
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../../docs/typed-bank-requisites.md")]
struct BankRequisitesGuide;

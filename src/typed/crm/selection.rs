//! REST v3 requisite and bank selections for the two parties to a deal.

use std::collections::HashMap;

use serde::{de::IgnoredAny, Serialize};
use serde_json::json;

use super::Crm;
use crate::typed::restv3::{self, GetParams};
use crate::{Client, Error, Id, Result};

/// Read and replace the requisites used in a deal's documents.
pub struct Selection<'a>(&'a Client);

impl<'a> Crm<'a> {
    /// Access the selections for a deal's client and selling company.
    pub fn selection(&self) -> Selection<'a> {
        Selection(self.0)
    }
}

record! {
    /// The selected pair from `result.item`. An unselected or unrequested
    /// field is `None`. The original object in `raw` distinguishes the two.
    SelectedRequisites, false, {
        requisite_id: Id => "requisiteId",
        bank_requisite_id: Id => "bankRequisiteId",
    }
}

impl SelectedRequisites {
    fn check(&self, select: Option<&[String]>) -> Result<()> {
        if self.requisite_id == Some(Id(0)) || self.bank_requisite_id == Some(Id(0)) {
            return Err(Error::Protocol("expected positive selection IDs or null"));
        }
        if self.requisite_id.is_some() && self.bank_requisite_id.is_some() {
            return Ok(());
        }

        // A selected key must be present even when its value is null.
        let keys: HashMap<String, IgnoredAny> = serde_json::from_str(self.raw.get())
            .map_err(|_| Error::Protocol("expected a selection object"))?;
        for key in ["requisiteId", "bankRequisiteId"] {
            if select.is_none_or(|fields| fields.iter().any(|field| field == key))
                && !keys.contains_key(key)
            {
                return Err(Error::Protocol("missing selected requisite field"));
            }
        }
        // A bank-only projection may omit the parent, but it cannot be null.
        if self.bank_requisite_id.is_some()
            && self.requisite_id.is_none()
            && keys.contains_key("requisiteId")
        {
            return Err(Error::Protocol("bank selection without a requisite"));
        }
        Ok(())
    }
}

/// A full replacement of one party's selection. Supplied IDs are sent as numbers.
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectionFields {
    /// Required requisite ID. Use zero to clear both selections.
    pub requisite_id: Id,
    /// Bank requisite belonging to the selected requisite. Omission or zero clears it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bank_requisite_id: Option<Id>,
}

impl SelectionFields {
    /// Select a requisite without a bank account, clearing any previous bank choice.
    pub fn new(requisite_id: Id) -> Self {
        Self {
            requisite_id,
            bank_requisite_id: None,
        }
    }
}

impl Selection<'_> {
    /// Read the client's selection by deal ID. Both IDs are requested by default.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-client-requisite-get-rest-v3.html)
    pub async fn deal_client_get(&self, params: &GetParams) -> Result<SelectedRequisites> {
        self.get("crm.deal.clientrequisite.get", params).await
    }

    /// Replace the selection with a requisite of the deal's client, or clear it.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-client-requisite-set-rest-v3.html)
    pub async fn deal_client_set(
        &self,
        id: Id,
        fields: &SelectionFields,
    ) -> Result<SelectedRequisites> {
        self.set("crm.deal.clientrequisite.set", id, fields).await
    }

    /// Read the selling company's selection by deal ID. Both IDs are requested by default.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-my-company-requisite-get-rest-v3.html)
    pub async fn deal_company_get(&self, params: &GetParams) -> Result<SelectedRequisites> {
        self.get("crm.deal.mycompanyrequisite.get", params).await
    }

    /// Replace the selection for the deal's `myCompanyId`, or clear it.
    /// [REST v3 contract](https://apidocs.bitrix24.ru/api-reference/crm/rest-v3/requisites/crm-entity-my-company-requisite-set-rest-v3.html)
    pub async fn deal_company_set(
        &self,
        id: Id,
        fields: &SelectionFields,
    ) -> Result<SelectedRequisites> {
        self.set("crm.deal.mycompanyrequisite.set", id, fields)
            .await
    }

    async fn get(&self, method: &'static str, params: &GetParams) -> Result<SelectedRequisites> {
        restv3::check_request(self.0, method, Some(params.id))?;
        if params
            .select
            .iter()
            .flatten()
            .any(|field| !matches!(field.as_str(), "requisiteId" | "bankRequisiteId"))
        {
            return Err(Error::Params(
                "select only requisiteId or bankRequisiteId".into(),
            ));
        }
        let item: SelectedRequisites = restv3::get(self.0, method, params).await?;
        item.check(params.select.as_deref())?;
        Ok(item)
    }

    async fn set(
        &self,
        method: &'static str,
        id: Id,
        fields: &SelectionFields,
    ) -> Result<SelectedRequisites> {
        restv3::check_request(self.0, method, Some(id))?;
        let bank_id = fields.bank_requisite_id.unwrap_or_default();
        if fields.requisite_id == Id(0) && bank_id != Id(0) {
            return Err(Error::Params(
                "a bank selection requires a requisite".into(),
            ));
        }
        let body = json!({"id": id, "fields": fields});
        let item: SelectedRequisites = restv3::write_item(self.0, method, &body).await?;
        item.check(None)?;
        if item.requisite_id.unwrap_or_default() != fields.requisite_id
            || item.bank_requisite_id.unwrap_or_default() != bank_id
        {
            return Err(Error::Protocol("unexpected requisite selection after set"));
        }
        Ok(item)
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/typed-requisite-selection.md")]
struct RequisiteSelectionGuide;

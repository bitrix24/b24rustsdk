//! REST v3 leads. Use [`crate::Client::crm`] with a REST v3 endpoint.

use serde::Serialize;
use serde_json::{Map, Value};

use super::{items::EntityTypeId, FieldValue, FieldValueInput};
use crate::typed::restv3::{self, GetParams, ListParams};
use crate::{Error, Id, Result};

record! {
    /// Selected campaign tags on a lead.
    Utm, false, {
        source: String => "source",
        medium: String => "medium",
        campaign: String => "campaign",
        content: String => "content",
        term: String => "term",
    }
}

/// Campaign tags to send in the lead's `utm` object.
#[derive(Clone, Default, Serialize)]
pub struct UtmInput {
    /// Advertising source.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    /// Traffic medium.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub medium: Option<String>,
    /// Campaign name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub campaign: Option<String>,
    /// Ad content.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    /// Search term.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub term: Option<String>,
}

record! {
    /// A lead projection. Related objects and custom fields remain in `raw`.
    Lead, true, {
        id: Id => "id",
        entity_type_id: EntityTypeId => "entityTypeId",
        title: String => "title",
        honorific_id: String => "honorificId",
        name: String => "name",
        second_name: String => "secondName",
        last_name: String => "lastName",
        post: String => "post",
        birthday_time: String => "birthdayTime",
        company_title: String => "companyTitle",
        company_id: Id => "companyId",
        contact_id: Id => "contactId",
        contacts_id: Vec<Id> => "contactsId",
        assigned_by_id: Id => "assignedById",
        observers_id: Vec<Id> => "observersId",
        opened: bool => "opened",
        stage_id: String => "stageId",
        stage_semantic_id: String => "stageSemanticId",
        status_description: String => "statusDescription",
        is_return_customer: bool => "isReturnCustomer",
        source_id: String => "sourceId",
        source_description: String => "sourceDescription",
        opportunity: f64 => "opportunity",
        is_manual_opportunity: bool => "isManualOpportunity",
        currency_id: String => "currencyId",
        phone: Vec<FieldValue> => "phone",
        email: Vec<FieldValue> => "email",
        web: Vec<FieldValue> => "web",
        im: Vec<FieldValue> => "im",
        has_phone: bool => "hasPhone",
        has_email: bool => "hasEmail",
        has_web: bool => "hasWeb",
        has_im: bool => "hasIm",
        comments: String => "comments",
        originator_id: String => "originatorId",
        origin_id: String => "originId",
        tracking_source_id: Id => "trackingSourceId",
        utm: Utm => "utm",
        webform_id: Id => "webformId",
        created_time: String => "createdTime",
        created_by_id: Id => "createdById",
        updated_time: String => "updatedTime",
        updated_by_id: Id => "updatedById",
        moved_time: String => "movedTime",
        moved_by_id: Id => "movedById",
        last_activity_time: String => "lastActivityTime",
        last_activity_by_id: Id => "lastActivityById",
        can_read: bool => "canRead",
        url: String => "url",
    }
}

// By default the server returns just the ID. Explicit projections may omit it.
fn selects_id(select: Option<&[String]>) -> bool {
    select.is_none_or(|fields| fields.iter().any(|field| field == "id"))
}

impl Lead {
    fn check_identity(&self, needs_id: bool, expected: Option<Id>) -> Result<()> {
        match self.id {
            None if needs_id => return Err(Error::Protocol("missing lead ID")),
            Some(id) if id.get() == 0 || expected.is_some_and(|value| value != id) => {
                return Err(Error::Protocol("unexpected lead ID"));
            }
            _ => {}
        }
        if self
            .entity_type_id
            .is_some_and(|kind| kind != EntityTypeId::LEAD)
        {
            return Err(Error::Protocol("unexpected lead entityTypeId"));
        }
        Ok(())
    }
}

write_fields! {
    /// Writable REST v3 lead fields. A title is required on creation.
    /// Supplied lists replace current values, including when empty.
    /// Use `extra` for custom fields and explicit nulls on nullable fields.
    LeadFields {
        title: String => "title",
        honorific_id: String => "honorificId",
        name: String => "name",
        second_name: String => "secondName",
        last_name: String => "lastName",
        post: String => "post",
        birthday_time: String => "birthdayTime",
        company_title: String => "companyTitle",
        company_id: Id => "companyId",
        contacts_id: Vec<Id> => "contactsId",
        assigned_by_id: Id => "assignedById",
        observers_id: Vec<Id> => "observersId",
        opened: bool => "opened",
        stage_id: String => "stageId",
        status_description: String => "statusDescription",
        source_id: String => "sourceId",
        source_description: String => "sourceDescription",
        opportunity: f64 => "opportunity",
        is_manual_opportunity: bool => "isManualOpportunity",
        currency_id: String => "currencyId",
        phone: Vec<FieldValueInput> => "phone",
        email: Vec<FieldValueInput> => "email",
        web: Vec<FieldValueInput> => "web",
        im: Vec<FieldValueInput> => "im",
        comments: String => "comments",
        originator_id: String => "originatorId",
        origin_id: String => "originId",
        tracking_source_id: Id => "trackingSourceId",
        utm: UtmInput => "utm",
    }
}

impl LeadFields {
    /// Start a new lead with the required title.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: Some(title.into()),
            ..Self::default()
        }
    }

    fn checked_values(&self, creating: bool) -> Result<Map<String, Value>> {
        let fields = self.values();
        if creating || fields.contains_key("title") {
            let title = fields
                .get("title")
                .and_then(Value::as_str)
                .ok_or_else(|| Error::Params("expected a lead title".into()))?;
            if (creating && title.trim().is_empty()) || title.chars().count() > 255 {
                return Err(Error::Params("invalid lead title".into()));
            }
        }
        // Check the merged fields: serde_json turns non-finite floats into null.
        if fields.get("opportunity").is_some_and(|amount| {
            amount
                .as_f64()
                .is_none_or(|value| !value.is_finite() || value < 0.0)
        }) {
            return Err(Error::Params(
                "lead opportunity must be finite and nonnegative".into(),
            ));
        }
        Ok(fields)
    }
}

impl super::Crm<'_> {
    /// Retrieve a lead using `crm.lead.get`. Include `id` in an explicit selection if needed.
    pub async fn lead_get(&self, params: &GetParams) -> Result<Lead> {
        const METHOD: &str = "crm.lead.get";
        restv3::check_request(self.0, METHOD, Some(params.id))?;
        let lead: Lead = restv3::get(self.0, METHOD, params).await?;
        lead.check_identity(selects_id(params.select.as_deref()), Some(params.id))?;
        Ok(lead)
    }

    /// Retrieve one page of leads using `crm.lead.list`.
    pub async fn lead_list(&self, params: &ListParams) -> Result<Vec<Lead>> {
        let leads: Vec<Lead> = restv3::list(self.0, "crm.lead.list", params).await?;
        let needs_id = selects_id(params.select.as_deref());
        for lead in &leads {
            lead.check_identity(needs_id, None)?;
        }
        Ok(leads)
    }

    /// Create a lead using `crm.lead.add` and return its positive ID.
    pub async fn lead_add(&self, fields: &LeadFields) -> Result<Id> {
        const METHOD: &str = "crm.lead.add";
        restv3::check_request(self.0, METHOD, None)?;
        restv3::add_id(self.0, METHOD, fields.checked_values(true)?).await
    }

    /// Apply the supplied fields with `crm.lead.update` and return the server's boolean.
    pub async fn lead_update(&self, id: Id, fields: &LeadFields) -> Result<bool> {
        const METHOD: &str = "crm.lead.update";
        restv3::check_request(self.0, METHOD, Some(id))?;
        restv3::update(self.0, METHOD, id, fields.checked_values(false)?).await
    }

    /// Delete a lead using `crm.lead.delete` and return the server's boolean.
    pub async fn lead_delete(&self, id: Id) -> Result<bool> {
        restv3::delete(self.0, "crm.lead.delete", id).await
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/typed-leads.md")]
struct LeadsGuide;

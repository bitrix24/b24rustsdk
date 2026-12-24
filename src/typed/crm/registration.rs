//! REST v3 company registration using the Russian organization directory.

use std::fmt;

use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, value::RawValue, Map, Value};

use super::{requisites::addresses::Address, Crm};
use crate::response::{object, Section};
use crate::typed::restv3;
use crate::{Client, Error, Id, Result};

const LOOKUP: &str = "crm.requisite.lookup";
const COMPANY_ADD: &str = "crm.company.addbyinn";
const REQUISITE_ADD: &str = "crm.company.requisite.addbyinn";

/// Company registration and requisite lookup on a REST v3 client.
pub struct Registration<'a>(&'a Client);

impl<'a> Crm<'a> {
    /// Access the Russian organization directory and register companies by INN.
    pub fn registration(&self) -> Registration<'a> {
        Registration(self.0)
    }
}

/// Input shared by the three directory methods. Keep leading zeros in the INN.
#[derive(Clone)]
pub struct InnParams {
    /// Ten ASCII digits for a company or twelve for an individual entrepreneur.
    pub inn: String,
    /// An enabled Russian company requisite preset. The directory can select another one.
    pub preset_id: Option<Id>,
    /// Additional top-level parameters, including explicit nulls. Reserved keys are rejected.
    pub extra: Map<String, Value>,
}

impl InnParams {
    /// Use the portal's default company preset.
    pub fn new(inn: impl Into<String>) -> Self {
        Self {
            inn: inn.into(),
            preset_id: None,
            extra: Map::new(),
        }
    }

    fn body(&self, company_id: Option<Id>) -> Result<Map<String, Value>> {
        let inn = self.inn.trim();
        if !matches!(inn.len(), 10 | 12) || !inn.bytes().all(|b| b.is_ascii_digit()) {
            return Err(Error::Params("expected an INN of 10 or 12 digits".into()));
        }
        if self.preset_id == Some(Id(0)) {
            return Err(Error::Params("expected a positive presetId".into()));
        }
        if self.extra.keys().any(|key| {
            ["inn", "presetId", "companyId", "fields", "auth"]
                .iter()
                .any(|reserved| key.trim().eq_ignore_ascii_case(reserved))
        }) {
            return Err(Error::Params(
                "reserved registration parameter in extra".into(),
            ));
        }
        let mut body = self.extra.clone();
        body.insert("inn".into(), json!(inn));
        if let Some(id) = self.preset_id {
            body.insert("presetId".into(), json!(id));
        }
        if let Some(id) = company_id {
            body.insert("companyId".into(), json!(id));
        }
        Ok(body)
    }
}

/// Directory fields supplied for the selected preset. A missing field is
/// `None`. If present, each known field must have a non-null value.
#[derive(Clone)]
#[non_exhaustive]
pub struct LookupRequisite {
    /// Preset selected by the directory.
    pub preset_id: Option<Id>,
    /// Requisite name.
    pub name: Option<String>,
    /// Taxpayer identification number, including leading zeros.
    pub inn: Option<String>,
    /// Tax registration reason code.
    pub kpp: Option<String>,
    /// State registration number.
    pub ogrn: Option<String>,
    /// Short organization name.
    pub company_title: Option<String>,
    /// Full organization name.
    pub company_full_name: Option<String>,
    /// Registration date as supplied by the directory.
    pub company_registration_date: Option<String>,
    /// Organization director's name.
    pub director_name: Option<String>,
    /// Original requisite object, including additional preset fields.
    pub raw: Box<RawValue>,
}

impl fmt::Debug for LookupRequisite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LookupRequisite").finish_non_exhaustive()
    }
}

impl LookupRequisite {
    fn decode(raw: Box<RawValue>) -> Result<Self> {
        // Decode a present field as T. Option<T> would also accept JSON null.
        fn optional<T: DeserializeOwned>(fields: &Section<'_>, key: &str) -> Result<Option<T>> {
            fields
                .contains_key(key)
                .then(|| field(fields, key))
                .transpose()
        }

        let fields =
            object(&raw, &mut None).ok_or(Error::Protocol("expected a lookup requisite object"))?;
        Ok(Self {
            preset_id: optional(&fields, "presetId")?,
            name: optional(&fields, "name")?,
            inn: optional(&fields, "inn")?,
            kpp: optional(&fields, "kpp")?,
            ogrn: optional(&fields, "ogrn")?,
            company_title: optional(&fields, "companyTitle")?,
            company_full_name: optional(&fields, "companyFullName")?,
            company_registration_date: optional(&fields, "companyRegistrationDate")?,
            director_name: optional(&fields, "directorName")?,
            raw,
        })
    }
}

impl<'de> Deserialize<'de> for LookupRequisite {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        Self::decode(Box::<RawValue>::deserialize(d)?).map_err(serde::de::Error::custom)
    }
}

/// Directory preview, including the companies the caller is allowed to see.
#[derive(Clone)]
#[non_exhaustive]
pub struct LookupItem {
    /// Short organization name.
    pub title: String,
    /// Actual preset selected by the directory.
    pub preset_id: Id,
    /// Only fields supplied by the directory and supported by the preset.
    pub requisite: LookupRequisite,
    /// Legal address (type 6), or an explicit JSON null.
    pub address: Option<Address>,
    /// Visible matches in ascending ID order, possibly empty.
    pub existing_companies_id: Vec<Id>,
    /// Original `result.item`, including any additional fields.
    pub raw: Box<RawValue>,
}

impl fmt::Debug for LookupItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LookupItem").finish_non_exhaustive()
    }
}

/// Outcome of a company or requisite write, decoded directly from `result`.
#[derive(Clone)]
#[non_exhaustive]
pub struct RegistrationResult {
    /// Company ID for a company write, requisite ID for a requisite write.
    pub id: Id,
    /// Always present for a company write. A requisite write must return JSON null.
    pub requisite_id: Option<Id>,
    /// Whether the entity identified by `id` was created.
    pub created: bool,
    /// Whether a legal address was added, including to an existing requisite.
    pub address_created: bool,
    /// Original `result` object, including additional fields.
    pub raw: Box<RawValue>,
}

impl fmt::Debug for RegistrationResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegistrationResult").finish_non_exhaustive()
    }
}

// Require the key even for nullable fields. A repeated key has no unique value.
fn field<T: DeserializeOwned>(fields: &Section<'_>, key: &str) -> Result<T> {
    fields
        .get(key)
        .copied()
        .flatten()
        .and_then(|raw| serde_json::from_str(raw.get()).ok())
        .ok_or(Error::Protocol("invalid or missing registration field"))
}

impl Registration<'_> {
    /// Preview directory data without saving anything. This read allows retries.
    pub async fn lookup(&self, params: &InnParams) -> Result<LookupItem> {
        restv3::check_request(self.0, LOOKUP, None)?;
        let raw: Box<RawValue> = restv3::get(self.0, LOOKUP, &params.body(None)?).await?;
        let fields =
            object(&raw, &mut None).ok_or(Error::Protocol("expected a lookup item object"))?;
        let preset_id = field(&fields, "presetId")?;
        let requisite: LookupRequisite = field(&fields, "requisite")?;
        let address: Option<Address> = field(&fields, "address")?;
        let existing_companies_id: Vec<Id> = field(&fields, "existingCompaniesId")?;
        if preset_id == Id(0)
            || requisite.preset_id.is_some_and(|id| id != preset_id)
            || requisite
                .inn
                .as_deref()
                .is_some_and(|inn| inn != params.inn.trim())
            || existing_companies_id.contains(&Id(0))
            || !existing_companies_id.is_sorted()
        {
            return Err(Error::Protocol("inconsistent directory lookup identifiers"));
        }
        // The directory uses empty strings for unpopulated address fields.
        if let Some(a) = &address {
            if a.type_id != Some(Id(6))
                || a.address1.is_none()
                || a.address2.is_none()
                || a.city.is_none()
                || a.postal_code.is_none()
                || a.region.is_none()
                || a.province.is_none()
                || a.country.is_none()
                || a.country_code.as_deref() != Some("")
            {
                return Err(Error::Protocol("invalid directory legal address"));
            }
        }
        Ok(LookupItem {
            title: field(&fields, "title")?,
            preset_id,
            requisite,
            address,
            existing_companies_id,
            raw,
        })
    }

    /// Create a company with its requisite, or return the first visible match unchanged.
    /// An ambiguous failure is not retried. See [partial_company_id] for partial writes.
    pub async fn company_add_by_inn(&self, params: &InnParams) -> Result<RegistrationResult> {
        let result = self.write(COMPANY_ADD, None, params).await?;
        if result.requisite_id.is_none() || (!result.created && result.address_created) {
            return Err(Error::Protocol("inconsistent company registration result"));
        }
        Ok(result)
    }

    /// Add a requisite to one company, or complete its existing requisite's legal address.
    /// An ambiguous failure is not retried. See [partial_company_id] for partial writes.
    pub async fn requisite_add_by_inn(
        &self,
        company_id: Id,
        params: &InnParams,
    ) -> Result<RegistrationResult> {
        let result = self.write(REQUISITE_ADD, Some(company_id), params).await?;
        if result.requisite_id.is_some() {
            return Err(Error::Protocol("expected null requisiteId"));
        }
        Ok(result)
    }

    async fn write(
        &self,
        method: &'static str,
        company_id: Option<Id>,
        params: &InnParams,
    ) -> Result<RegistrationResult> {
        restv3::check_request(self.0, method, company_id)?;
        let raw = self.0.call(method, &params.body(company_id)?).await?.result;
        let fields = object(&raw, &mut None)
            .ok_or(Error::Protocol("expected a registration result object"))?;
        let id = field(&fields, "id")?;
        let requisite_id = field(&fields, "requisiteId")?;
        if id == Id(0) || requisite_id == Some(Id(0)) {
            return Err(Error::Protocol("expected positive registration IDs"));
        }
        Ok(RegistrationResult {
            id,
            requisite_id,
            created: field(&fields, "created")?,
            address_created: field(&fields, "addressCreated")?,
            raw,
        })
    }
}

/// Read the positive company ID from a `PARTIALLY_APPLIED` error on either write.
/// Check the saved state before explicitly calling [Registration::requisite_add_by_inn].
pub fn partial_company_id(error: &Error) -> Option<Id> {
    if !error.is_code("PARTIALLY_APPLIED") {
        return None;
    }
    let mut raw: &RawValue = serde_json::from_str(&error.api()?.raw_body).ok()?;
    for key in ["error", "details", "companyId"] {
        raw = object(raw, &mut None)?.get(key).copied().flatten()?;
    }
    serde_json::from_str::<Id>(raw.get())
        .ok()
        .filter(|id| *id != Id(0))
}

#[cfg(doctest)]
#[doc = include_str!("../../../docs/typed-registration.md")]
struct RegistrationGuide;

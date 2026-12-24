//! REST v1 bank details of CRM requisites. Use [`Client::bank_details`].

use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Map, Value};

pub use super::crm::items::{Direction, EntityTypeId, Field, Fields, Order, Sort, YesNo};
/// Bank details use the same REST v1 selection, filtering, sorting and offsets as requisites.
pub use super::requisites::ListParams;
pub use super::SortIndex;
use crate::{response::object, CallOptions, CallResult, Client, Error, Id, Result};

// Keep the REST codes and character limits together. Bank identifiers are
// strings even when they contain only digits.
macro_rules! bank_strings {
    ($($field:ident => $key:literal, $limit:literal);+ $(;)?) => {
        record! {
            /// A bank detail or a list projection. Unselected fields may be absent.
            BankDetail, false, {
                id: Id => "ID",
                entity_type_id: EntityTypeId => "ENTITY_TYPE_ID",
                entity_id: Id => "ENTITY_ID",
                country_id: Id => "COUNTRY_ID",
                date_create: String => "DATE_CREATE",
                date_modify: String => "DATE_MODIFY",
                created_by_id: Id => "CREATED_BY_ID",
                modify_by_id: Id => "MODIFY_BY_ID",
                active: YesNo => "ACTIVE",
                sort: SortIndex => "SORT",
                $($field: String => $key,)+
            }
        }

        write_fields! {
            /// Creation or partial update. Set the parent and country only on creation.
            /// Use `extra` for additional fields and explicit nulls.
            BankDetailFields {
                entity_id: Id => "ENTITY_ID",
                country_id: Id => "COUNTRY_ID",
                active: YesNo => "ACTIVE",
                sort: i64 => "SORT",
                $($field: String => $key,)+
            }
        }

        fn string_limit(key: &str) -> Option<usize> {
            match key {
                $($key => Some($limit),)+
                _ => None,
            }
        }
    };
}

// https://apidocs.bitrix24.ru/api-reference/crm/field-length-limits.html
bank_strings! {
    name => "NAME", 255;
    code => "CODE", 45;
    xml_id => "XML_ID", 45;
    originator_id => "ORIGINATOR_ID", 255;
    rq_bank_name => "RQ_BANK_NAME", 255;
    rq_bank_addr => "RQ_BANK_ADDR", 255;
    rq_bank_code => "RQ_BANK_CODE", 50;
    rq_bank_route_num => "RQ_BANK_ROUTE_NUM", 9;
    rq_bik => "RQ_BIK", 11;
    rq_codeb => "RQ_CODEB", 5;
    rq_codeg => "RQ_CODEG", 5;
    rq_rib => "RQ_RIB", 2;
    rq_mfo => "RQ_MFO", 6;
    rq_acc_name => "RQ_ACC_NAME", 150;
    rq_acc_num => "RQ_ACC_NUM", 34;
    rq_acc_type => "RQ_ACC_TYPE", 50;
    rq_agency_name => "RQ_AGENCY_NAME", 50;
    rq_iik => "RQ_IIK", 20;
    rq_acc_currency => "RQ_ACC_CURRENCY", 100;
    rq_cor_acc_num => "RQ_COR_ACC_NUM", 34;
    rq_iban => "RQ_IBAN", 34;
    rq_swift => "RQ_SWIFT", 11;
    rq_bic => "RQ_BIC", 11;
    comments => "COMMENTS", 500;
}

impl BankDetailFields {
    /// Start a new bank detail with its parent requisite ID and display name.
    pub fn new(entity_id: Id, name: impl Into<String>) -> Self {
        Self {
            entity_id: Some(entity_id),
            name: Some(name.into()),
            ..Default::default()
        }
    }

    fn checked_values(&self, creating: bool) -> Result<Map<String, Value>> {
        let fields = self.values();
        if fields.is_empty() || (creating && !fields.contains_key("ENTITY_ID")) {
            return Err(Error::Params("missing bank detail fields or parent".into()));
        }
        if (creating || fields.contains_key("NAME"))
            && fields
                .get("NAME")
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::Params("expected a nonblank bank detail NAME".into()));
        }

        // Check the merged map so extra cannot override typed values or bypass
        // read-only, creation-only, type or length checks.
        for (key, value) in &fields {
            let canonical = key.trim().to_ascii_uppercase();
            let valid = match canonical.as_str() {
                "" | "ID" | "ENTITY_TYPE_ID" | "DATE_CREATE" | "DATE_MODIFY" | "CREATED_BY_ID"
                | "MODIFY_BY_ID" => false,
                "ENTITY_ID" | "COUNTRY_ID" => {
                    creating && Id::deserialize(value).is_ok_and(|id| id.get() > 0)
                }
                "SORT" => value.is_null() || value.is_i64(),
                "ACTIVE" => value.is_null() || YesNo::deserialize(value).is_ok(),
                other => match string_limit(other) {
                    Some(limit) => {
                        value.is_null()
                            || value.as_str().is_some_and(|s| s.chars().count() <= limit)
                    }
                    None => continue,
                },
            };
            if !valid || key != &canonical {
                return Err(Error::Params(
                    "invalid or read-only bank detail field".into(),
                ));
            }
        }
        Ok(fields)
    }
}

/// One page from `crm.requisite.bankdetail.list`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Bank details in server order, directly from the `result` array.
    pub bank_details: Vec<BankDetail>,
    /// Offset for the next page, when supplied.
    pub next: Option<u64>,
    /// Total matches, when counted.
    pub total: Option<u64>,
}

impl BankDetail {
    fn check_ids(&self, needs_id: bool) -> Result<()> {
        // get documents an optional ENTITY_TYPE_ID. The parent is always a requisite (8).
        if (needs_id && self.id.is_none())
            || self.id == Some(Id(0))
            || self.entity_id == Some(Id(0))
            || self.country_id == Some(Id(0))
            || self
                .entity_type_id
                .is_some_and(|kind| kind != EntityTypeId::new(8))
        {
            return Err(Error::Protocol("invalid bank detail identity"));
        }
        Ok(())
    }
}

/// REST v1 `crm.requisite.bankdetail.*` methods.
pub struct BankDetails<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 bank details of CRM requisites.
    pub fn bank_details(&self) -> BankDetails<'_> {
        BankDetails(self)
    }
}

fn decode<T: DeserializeOwned>(response: &CallResult, message: &'static str) -> Result<T> {
    response.decode().map_err(|_| Error::Protocol(message))
}

impl BankDetails<'_> {
    fn v1(&self, method: &'static str, id: Option<Id>) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        if id == Some(Id(0)) {
            return Err(Error::Params("expected a positive bank detail ID".into()));
        }
        Ok(self.0)
    }

    /// Read the field map directly from `crm.requisite.bankdetail.fields`.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.requisite.bankdetail.fields";
        let response = self
            .v1(METHOD, None)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let mut issue = None;
        let entries = object(&response.result, &mut issue).ok_or(Error::Protocol(
            "expected a crm.requisite.bankdetail.fields object",
        ))?;
        entries
            .into_iter()
            .map(|(name, raw)| {
                if name.trim().is_empty() || name == "fields" {
                    return Err(Error::Protocol("unexpected bank detail field key"));
                }
                let raw = raw.ok_or(Error::Protocol("duplicate bank detail field key"))?;
                let field: Field = serde_json::from_str(raw.get())
                    .map_err(|_| Error::Protocol("invalid bank detail field description"))?;
                if field
                    .field_type
                    .as_deref()
                    .is_none_or(|kind| kind.trim().is_empty())
                {
                    return Err(Error::Protocol("missing bank detail field type"));
                }
                Ok((name.into_owned(), field))
            })
            .collect()
    }

    /// Read a bank detail by its own ID and check the returned identity.
    pub async fn get(&self, id: Id) -> Result<BankDetail> {
        const METHOD: &str = "crm.requisite.bankdetail.get";
        let response = self
            .v1(METHOD, Some(id))?
            .call_opts(METHOD, &json!({"id": id}), CallOptions::idempotent())
            .await?;
        let row: BankDetail = decode(&response, "expected a crm.requisite.bankdetail.get object")?;
        row.check_ids(true)?;
        if row.id != Some(id) {
            return Err(Error::Protocol("unexpected bank detail ID"));
        }
        Ok(row)
    }

    /// Read a single page. An explicit projection can omit `ID`.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.requisite.bankdetail.list";
        let response = self
            .v1(METHOD, None)?
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let bank_details: Vec<BankDetail> =
            decode(&response, "expected a crm.requisite.bankdetail.list array")?;
        let needs_id = params
            .select
            .as_ref()
            .is_none_or(|keys| keys.is_empty() || keys.iter().any(|key| key == "ID" || key == "*"));
        for row in &bank_details {
            row.check_ids(needs_id)?;
        }
        Ok(ListResult {
            bank_details,
            next: response.next,
            total: response.total,
        })
    }

    /// Add a bank detail to a requisite and return the new bank detail ID.
    pub async fn add(&self, fields: &BankDetailFields) -> Result<Id> {
        const METHOD: &str = "crm.requisite.bankdetail.add";
        let client = self.v1(METHOD, None)?;
        let fields = fields.checked_values(true)?;
        let response = client.call(METHOD, &json!({"fields": fields})).await?;
        let id: Id = decode(&response, "expected a crm.requisite.bankdetail.add ID")?;
        if id.get() == 0 {
            return Err(Error::Protocol(
                "expected a positive crm.requisite.bankdetail.add ID",
            ));
        }
        Ok(id)
    }

    /// Patch mutable fields and return the server's boolean result.
    pub async fn update(&self, id: Id, fields: &BankDetailFields) -> Result<bool> {
        const METHOD: &str = "crm.requisite.bankdetail.update";
        let client = self.v1(METHOD, Some(id))?;
        let fields = fields.checked_values(false)?;
        let response = client
            .call(METHOD, &json!({"id": id, "fields": fields}))
            .await?;
        decode(
            &response,
            "expected a crm.requisite.bankdetail.update boolean",
        )
    }

    /// Delete a bank detail by its own ID.
    pub async fn delete(&self, id: Id) -> Result<bool> {
        const METHOD: &str = "crm.requisite.bankdetail.delete";
        let response = self
            .v1(METHOD, Some(id))?
            .call(METHOD, &json!({"id": id}))
            .await?;
        decode(
            &response,
            "expected a crm.requisite.bankdetail.delete boolean",
        )
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-bank-details.md")]
struct BankDetailsGuide;

//! REST v1 CRM requisites for contacts and companies. Use [`Client::requisites`].
//! The deprecated v1 routes support custom fields and use uppercase field codes.

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Map, Value};

pub use super::crm::items::{Direction, EntityTypeId, Field, Fields, Order, Sort, YesNo};
pub use super::SortIndex;
use crate::{response::object, CallOptions, CallResult, Client, Error, Id, Result};

// Keep country-specific fields in sync across reads and writes. Only reads
// include audit fields and accept a decimal string for the sort index.
macro_rules! requisite_fields {
    ($($field:ident: $ty:ty => $key:literal),+ $(,)?) => {
        record! {
            /// A requisite or a list projection. Custom fields remain in `raw`.
            Requisite, false, {
                id: Id => "ID",
                date_create: String => "DATE_CREATE",
                date_modify: String => "DATE_MODIFY",
                created_by_id: Id => "CREATED_BY_ID",
                modify_by_id: Id => "MODIFY_BY_ID",
                sort: SortIndex => "SORT",
                $($field: $ty => $key,)+
            }
        }

        write_fields! {
            /// Create or patch a requisite. The owner and preset are creation-only.
            /// Use `extra` for custom fields and explicit nulls.
            RequisiteFields {
                sort: i64 => "SORT",
                $($field: $ty => $key,)+
            }
        }

        // Extra values for known fields follow the same types as typed inputs.
        // Leave portal-specific keys and explicit nulls intact.
        fn check_extra(key: &str, value: &Value) -> Result<()> {
            let canonical = key.trim().to_ascii_uppercase();
            let valid = match canonical.as_str() {
                "" | "ID" | "DATE_CREATE" | "DATE_MODIFY" | "CREATED_BY_ID" | "MODIFY_BY_ID" => false,
                "SORT" => value.is_null() || value.is_i64(),
                $($key => value.is_null() || <$ty>::deserialize(value).is_ok(),)+
                _ => return Ok(()),
            };
            if !valid || key != canonical {
                return Err(Error::Params("invalid or read-only requisite field".into()));
            }
            Ok(())
        }
    };
}

requisite_fields! {
    entity_type_id: EntityTypeId => "ENTITY_TYPE_ID",
    entity_id: Id => "ENTITY_ID",
    preset_id: Id => "PRESET_ID",
    name: String => "NAME",
    code: String => "CODE",
    xml_id: String => "XML_ID",
    originator_id: String => "ORIGINATOR_ID",
    active: YesNo => "ACTIVE",
    address_only: YesNo => "ADDRESS_ONLY",
    rq_name: String => "RQ_NAME",
    rq_first_name: String => "RQ_FIRST_NAME",
    rq_last_name: String => "RQ_LAST_NAME",
    rq_second_name: String => "RQ_SECOND_NAME",
    rq_company_id: String => "RQ_COMPANY_ID",
    rq_company_name: String => "RQ_COMPANY_NAME",
    rq_company_full_name: String => "RQ_COMPANY_FULL_NAME",
    rq_company_reg_date: String => "RQ_COMPANY_REG_DATE",
    rq_director: String => "RQ_DIRECTOR",
    rq_accountant: String => "RQ_ACCOUNTANT",
    rq_ceo_name: String => "RQ_CEO_NAME",
    rq_ceo_work_pos: String => "RQ_CEO_WORK_POS",
    rq_contact: String => "RQ_CONTACT",
    rq_email: String => "RQ_EMAIL",
    rq_phone: String => "RQ_PHONE",
    rq_fax: String => "RQ_FAX",
    rq_ident_type: String => "RQ_IDENT_TYPE",
    rq_ident_doc: String => "RQ_IDENT_DOC",
    rq_ident_doc_ser: String => "RQ_IDENT_DOC_SER",
    rq_ident_doc_num: String => "RQ_IDENT_DOC_NUM",
    rq_ident_doc_pers_num: String => "RQ_IDENT_DOC_PERS_NUM",
    rq_ident_doc_date: String => "RQ_IDENT_DOC_DATE",
    rq_ident_doc_issued_by: String => "RQ_IDENT_DOC_ISSUED_BY",
    rq_ident_doc_dep_code: String => "RQ_IDENT_DOC_DEP_CODE",
    rq_inn: String => "RQ_INN",
    rq_kpp: String => "RQ_KPP",
    rq_usrle: String => "RQ_USRLE",
    rq_ifns: String => "RQ_IFNS",
    rq_ogrn: String => "RQ_OGRN",
    rq_ogrnip: String => "RQ_OGRNIP",
    rq_okpo: String => "RQ_OKPO",
    rq_oktmo: String => "RQ_OKTMO",
    rq_okved: String => "RQ_OKVED",
    rq_edrpou: String => "RQ_EDRPOU",
    rq_drfo: String => "RQ_DRFO",
    rq_kbe: String => "RQ_KBE",
    rq_iin: String => "RQ_IIN",
    rq_bin: String => "RQ_BIN",
    rq_st_cert_ser: String => "RQ_ST_CERT_SER",
    rq_st_cert_num: String => "RQ_ST_CERT_NUM",
    rq_st_cert_date: String => "RQ_ST_CERT_DATE",
    rq_vat_payer: YesNo => "RQ_VAT_PAYER",
    rq_vat_id: String => "RQ_VAT_ID",
    rq_vat_cert_ser: String => "RQ_VAT_CERT_SER",
    rq_vat_cert_num: String => "RQ_VAT_CERT_NUM",
    rq_vat_cert_date: String => "RQ_VAT_CERT_DATE",
    rq_residence_country: String => "RQ_RESIDENCE_COUNTRY",
    rq_base_doc: String => "RQ_BASE_DOC",
    rq_regon: String => "RQ_REGON",
    rq_krs: String => "RQ_KRS",
    rq_pesel: String => "RQ_PESEL",
    rq_legal_form: String => "RQ_LEGAL_FORM",
    rq_siret: String => "RQ_SIRET",
    rq_siren: String => "RQ_SIREN",
    rq_capital: String => "RQ_CAPITAL",
    rq_rcs: String => "RQ_RCS",
    rq_cnpj: String => "RQ_CNPJ",
    rq_state_reg: String => "RQ_STATE_REG",
    rq_mnpl_reg: String => "RQ_MNPL_REG",
    rq_cpf: String => "RQ_CPF",
    rq_tax_regime: String => "RQ_TAX_REGIME",
}

impl RequisiteFields {
    /// Set the contact or company, preset and name required by `crm.requisite.add`.
    pub fn new(
        entity_type_id: EntityTypeId,
        entity_id: Id,
        preset_id: Id,
        name: impl Into<String>,
    ) -> Self {
        Self {
            entity_type_id: Some(entity_type_id),
            entity_id: Some(entity_id),
            preset_id: Some(preset_id),
            name: Some(name.into()),
            ..Default::default()
        }
    }

    // Validate after merging so extra cannot bypass the rules or override typed fields.
    fn checked_values(&self, creating: bool) -> Result<Map<String, Value>> {
        let fields = self.values();
        if fields.is_empty() {
            return Err(Error::Params("expected nonempty requisite fields".into()));
        }
        for key in self.extra.keys() {
            check_extra(key, &fields[key])?;
        }
        if !creating
            && ["ENTITY_TYPE_ID", "ENTITY_ID", "PRESET_ID"]
                .iter()
                .any(|key| fields.contains_key(*key))
        {
            return Err(Error::Params(
                "requisite owner and preset are immutable".into(),
            ));
        }
        if creating {
            let id = |key: &str| fields.get(key).and_then(|v| Id::deserialize(v).ok());
            if !matches!(id("ENTITY_TYPE_ID"), Some(Id(3 | 4))) {
                return Err(Error::Params("expected a contact or company owner".into()));
            }
            for key in ["ENTITY_ID", "PRESET_ID"] {
                if id(key).is_none_or(|v| v.get() == 0) {
                    return Err(Error::Params(format!("expected a positive {key}")));
                }
            }
        }
        if (creating || fields.contains_key("NAME"))
            && fields
                .get("NAME")
                .and_then(Value::as_str)
                .is_none_or(|s| s.trim().is_empty())
        {
            return Err(Error::Params("expected a nonblank requisite NAME".into()));
        }
        Ok(fields)
    }
}

/// One page of `crm.requisite.list`.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// Uppercase field codes. An empty selection requests all available fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
    /// REST v1 conditions, including operator prefixes such as `@ID`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub filter: Option<Map<String, Value>>,
    /// Highest priority first. Duplicate keys fail before HTTP.
    #[serde(skip_serializing_if = "empty_order")]
    pub order: Order,
    /// Offset from the previous page's `next`. Omit for the first page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

/// Requisites and pagination metadata for one REST v1 response.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Rows in server order, directly from the `result` array.
    pub requisites: Vec<Requisite>,
    /// Offset for the next page, when supplied.
    pub next: Option<u64>,
    /// Total matches, when counted.
    pub total: Option<u64>,
}

impl Requisite {
    fn check_ids(&self, needs_id: bool) -> Result<()> {
        if (needs_id && self.id.is_none())
            || self.id == Some(Id(0))
            || self.entity_id == Some(Id(0))
            || self.preset_id == Some(Id(0))
            || !matches!(
                self.entity_type_id,
                None | Some(EntityTypeId::CONTACT | EntityTypeId::COMPANY)
            )
        {
            return Err(Error::Protocol("invalid requisite identity"));
        }
        Ok(())
    }
}

/// REST v1 `crm.requisite.*` methods.
pub struct Requisites<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 contact and company requisites.
    pub fn requisites(&self) -> Requisites<'_> {
        Requisites(self)
    }
}

fn decode<T: DeserializeOwned>(response: &CallResult, message: &'static str) -> Result<T> {
    response.decode().map_err(|_| Error::Protocol(message))
}

impl Requisites<'_> {
    fn v1(&self, method: &'static str, id: Option<Id>) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        if id == Some(Id(0)) {
            return Err(Error::Params("expected a positive requisite ID".into()));
        }
        Ok(self.0)
    }

    /// Read the field map directly from `crm.requisite.fields`.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.requisite.fields";
        let response = self
            .v1(METHOD, None)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let mut issue = None;
        let entries = object(&response.result, &mut issue)
            .ok_or(Error::Protocol("expected a crm.requisite.fields object"))?;
        entries
            .into_iter()
            .map(|(name, raw)| {
                if name.trim().is_empty() || name == "fields" {
                    return Err(Error::Protocol("unexpected requisite field key"));
                }
                let raw = raw.ok_or(Error::Protocol("duplicate requisite field key"))?;
                let field: Field = serde_json::from_str(raw.get())
                    .map_err(|_| Error::Protocol("invalid requisite field description"))?;
                if field
                    .field_type
                    .as_deref()
                    .is_none_or(|kind| kind.trim().is_empty())
                {
                    return Err(Error::Protocol("missing requisite field type"));
                }
                Ok((name.into_owned(), field))
            })
            .collect()
    }

    /// Read one requisite with `crm.requisite.get` and verify its ID.
    pub async fn get(&self, id: Id) -> Result<Requisite> {
        const METHOD: &str = "crm.requisite.get";
        let response = self
            .v1(METHOD, Some(id))?
            .call_opts(METHOD, &json!({"id": id}), CallOptions::idempotent())
            .await?;
        let row: Requisite = decode(&response, "expected a crm.requisite.get object")?;
        row.check_ids(true)?;
        if row.id != Some(id) {
            return Err(Error::Protocol("unexpected requisite ID"));
        }
        Ok(row)
    }

    /// Read one page with `crm.requisite.list`. An explicit projection can omit `ID`.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.requisite.list";
        let response = self
            .v1(METHOD, None)?
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let requisites: Vec<Requisite> = decode(&response, "expected a crm.requisite.list array")?;
        let needs_id = params
            .select
            .as_ref()
            .is_none_or(|keys| keys.is_empty() || keys.iter().any(|key| key == "ID" || key == "*"));
        for row in &requisites {
            row.check_ids(needs_id)?;
        }
        Ok(ListResult {
            requisites,
            next: response.next,
            total: response.total,
        })
    }

    /// Create a requisite with `crm.requisite.add` and return its positive ID.
    pub async fn add(&self, fields: &RequisiteFields) -> Result<Id> {
        const METHOD: &str = "crm.requisite.add";
        let client = self.v1(METHOD, None)?;
        let fields = fields.checked_values(true)?;
        let response = client.call(METHOD, &json!({"fields": fields})).await?;
        let id: Id = decode(&response, "expected a crm.requisite.add ID")?;
        if id.get() == 0 {
            return Err(Error::Protocol("expected a positive crm.requisite.add ID"));
        }
        Ok(id)
    }

    /// Patch mutable fields with `crm.requisite.update` and return the boolean result.
    pub async fn update(&self, id: Id, fields: &RequisiteFields) -> Result<bool> {
        const METHOD: &str = "crm.requisite.update";
        let client = self.v1(METHOD, Some(id))?;
        let fields = fields.checked_values(false)?;
        let response = client
            .call(METHOD, &json!({"id": id, "fields": fields}))
            .await?;
        decode(&response, "expected a crm.requisite.update boolean")
    }

    /// Delete the requisite, related links, addresses and bank details with `crm.requisite.delete`.
    pub async fn delete(&self, id: Id) -> Result<bool> {
        const METHOD: &str = "crm.requisite.delete";
        let response = self
            .v1(METHOD, Some(id))?
            .call(METHOD, &json!({"id": id}))
            .await?;
        decode(&response, "expected a crm.requisite.delete boolean")
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-requisites.md")]
struct RequisitesGuide;

//! REST v3 leads, deals, contacts, companies and [`requisites`], and universal REST v1 [`items`].

mod address_response;
pub mod items;
pub mod lead_addresses;
pub mod leads;
pub mod owner_addresses;
pub mod registration;
pub mod requisite_directory;
pub mod requisites;
pub mod selection;
pub mod types;

use serde::{Deserialize, Serialize};

use super::restv3::{self, GetParams, ListParams};
use crate::{Client, Error, Id, Result};

/// A selected phone, email, website or messenger entry.
#[derive(Clone)]
#[non_exhaustive]
pub struct FieldValue {
    /// Identifier of this entry.
    pub id: Option<Id>,
    /// Value type such as `WORK`.
    pub value_type_id: Option<String>,
    /// The address, number or handle.
    pub value: Option<String>,
}

impl<'de> Deserialize<'de> for FieldValue {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Entry {
            id: Option<Id>,
            value_type_id: Option<String>,
            value: Option<String>,
        }
        let raw = Box::<serde_json::value::RawValue>::deserialize(d)?;
        if !raw.get().trim_start().starts_with('{') {
            return Err(serde::de::Error::custom(
                "expected a CRM field value object",
            ));
        }
        let entry: Entry = serde_json::from_str(raw.get())
            .map_err(|_| serde::de::Error::custom("invalid CRM field value"))?;
        Ok(Self {
            id: entry.id,
            value_type_id: entry.value_type_id,
            value: entry.value,
        })
    }
}

/// One entry to write. The portal chooses a default type when omitted.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldValueInput {
    /// Value type such as `WORK`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value_type_id: Option<String>,
    /// The address, number or handle.
    pub value: String,
}

impl FieldValueInput {
    /// Write a value with the default type.
    pub fn new(value: impl Into<String>) -> Self {
        Self {
            value_type_id: None,
            value: value.into(),
        }
    }
}

record! {
    /// Selected deal fields.
    Deal, true, {
        id: Id => "id",
        title: String => "title",
        category_id: Id => "categoryId",
        stage_id: String => "stageId",
        assigned_by_id: Id => "assignedById",
        company_id: Id => "companyId",
        contacts_id: Vec<Id> => "contactsId",
        opened: bool => "opened",
        closed: bool => "closed",
        opportunity: f64 => "opportunity",
        currency_id: String => "currencyId",
        created_time: String => "createdTime",
        updated_time: String => "updatedTime",
    }
}

write_fields! {
    /// Fields for `crm.deal.add` and `crm.deal.update`. Omitted fields use portal
    /// defaults on creation and keep their current values on update.
    DealFields {
        title: String => "title",
        category_id: Id => "categoryId",
        stage_id: String => "stageId",
        assigned_by_id: Id => "assignedById",
        opened: bool => "opened",
    }
}

record! {
    /// Selected contact fields.
    Contact, true, {
        id: Id => "id",
        name: String => "name",
        second_name: String => "secondName",
        last_name: String => "lastName",
        title: String => "title",
        post: String => "post",
        birthday_time: String => "birthdayTime",
        company_id: Id => "companyId",
        companies_id: Vec<Id> => "companiesId",
        assigned_by_id: Id => "assignedById",
        opened: bool => "opened",
        export: bool => "export",
        phone: Vec<FieldValue> => "phone",
        email: Vec<FieldValue> => "email",
        web: Vec<FieldValue> => "web",
        im: Vec<FieldValue> => "im",
        created_time: String => "createdTime",
        updated_time: String => "updatedTime",
    }
}

write_fields! {
    /// Contact fields for creation or update. Birthdays use `YYYY-MM-DD`.
    /// Supplied lists replace existing values, including empty lists.
    ContactFields {
        name: String => "name",
        second_name: String => "secondName",
        last_name: String => "lastName",
        post: String => "post",
        birthday_time: String => "birthdayTime",
        companies_id: Vec<Id> => "companiesId",
        assigned_by_id: Id => "assignedById",
        opened: bool => "opened",
        export: bool => "export",
        phone: Vec<FieldValueInput> => "phone",
        email: Vec<FieldValueInput> => "email",
        web: Vec<FieldValueInput> => "web",
        im: Vec<FieldValueInput> => "im",
    }
}

record! {
    /// Selected company fields.
    Company, true, {
        id: Id => "id",
        title: String => "title",
        type_id: String => "typeId",
        industry_id: String => "industryId",
        employees_id: String => "employeesId",
        revenue: f64 => "revenue",
        currency_id: String => "currencyId",
        assigned_by_id: Id => "assignedById",
        contacts_id: Vec<Id> => "contactsId",
        phone: Vec<FieldValue> => "phone",
        email: Vec<FieldValue> => "email",
        web: Vec<FieldValue> => "web",
        im: Vec<FieldValue> => "im",
        opened: bool => "opened",
        has_phone: bool => "hasPhone",
        has_email: bool => "hasEmail",
        comments: String => "comments",
        created_time: String => "createdTime",
        updated_time: String => "updatedTime",
    }
}

write_fields! {
    /// Company fields for creation or update.
    /// Supplied lists replace existing values, including empty lists.
    CompanyFields {
        title: String => "title",
        type_id: String => "typeId",
        industry_id: String => "industryId",
        employees_id: String => "employeesId",
        revenue: f64 => "revenue",
        currency_id: String => "currencyId",
        assigned_by_id: Id => "assignedById",
        contacts_id: Vec<Id> => "contactsId",
        phone: Vec<FieldValueInput> => "phone",
        email: Vec<FieldValueInput> => "email",
        web: Vec<FieldValueInput> => "web",
        im: Vec<FieldValueInput> => "im",
        opened: bool => "opened",
        comments: String => "comments",
    }
}

impl CompanyFields {
    fn checked_values(&self) -> Result<super::Values<'_, Self>> {
        // serde_json encodes non-finite floats as null, which would clear revenue.
        if self.revenue.is_some_and(|value| !value.is_finite()) {
            return Err(Error::Params("company revenue must be finite".into()));
        }
        Ok(self.view())
    }
}

/// REST v3 CRM methods. Obtain with [`Client::crm`].
pub struct Crm<'a>(pub(super) &'a Client);

impl Crm<'_> {
    /// Retrieve a deal using `crm.deal.get`.
    pub async fn deal_get(&self, params: &GetParams) -> Result<Deal> {
        restv3::get_by_id(self.0, "crm.deal.get", params, |row: &Deal| row.id).await
    }

    /// Retrieve one page using `crm.deal.list`.
    pub async fn deal_list(&self, params: &ListParams) -> Result<Vec<Deal>> {
        restv3::list(self.0, "crm.deal.list", params).await
    }

    /// Create a deal using `crm.deal.add` and return its ID.
    pub async fn deal_add(&self, fields: &DealFields) -> Result<Id> {
        restv3::add_id(self.0, "crm.deal.add", fields.view()).await
    }

    /// Apply `crm.deal.update` and return the server's boolean flag.
    /// A successful call may leave the deal unchanged.
    pub async fn deal_update(&self, id: Id, fields: &DealFields) -> Result<bool> {
        const METHOD: &str = "crm.deal.update";
        restv3::check_request(self.0, METHOD, Some(id))?;
        restv3::update(self.0, METHOD, id, fields.view()).await
    }

    /// Delete a deal using `crm.deal.delete` and return `result.result`.
    pub async fn deal_delete(&self, id: Id) -> Result<bool> {
        restv3::delete(self.0, "crm.deal.delete", id).await
    }

    /// Retrieve a contact using `crm.contact.get`.
    pub async fn contact_get(&self, params: &GetParams) -> Result<Contact> {
        restv3::get_by_id(self.0, "crm.contact.get", params, |row: &Contact| row.id).await
    }

    /// Retrieve one page using `crm.contact.list`.
    pub async fn contact_list(&self, params: &ListParams) -> Result<Vec<Contact>> {
        restv3::list(self.0, "crm.contact.list", params).await
    }

    /// Create a contact using `crm.contact.add` and return its ID.
    pub async fn contact_add(&self, fields: &ContactFields) -> Result<Id> {
        restv3::add_id(self.0, "crm.contact.add", fields.view()).await
    }

    /// Apply `crm.contact.update` and return the server's boolean flag.
    pub async fn contact_update(&self, id: Id, fields: &ContactFields) -> Result<bool> {
        restv3::update(self.0, "crm.contact.update", id, fields.view()).await
    }

    /// Delete a contact using `crm.contact.delete` and return `result.result`.
    pub async fn contact_delete(&self, id: Id) -> Result<bool> {
        restv3::delete(self.0, "crm.contact.delete", id).await
    }

    /// Retrieve a company using `crm.company.get`.
    pub async fn company_get(&self, params: &GetParams) -> Result<Company> {
        restv3::get_by_id(self.0, "crm.company.get", params, |row: &Company| row.id).await
    }

    /// Retrieve one page using `crm.company.list`.
    pub async fn company_list(&self, params: &ListParams) -> Result<Vec<Company>> {
        restv3::list(self.0, "crm.company.list", params).await
    }

    /// Create a company using `crm.company.add` and return its ID.
    pub async fn company_add(&self, fields: &CompanyFields) -> Result<Id> {
        restv3::add_id(self.0, "crm.company.add", fields.checked_values()?).await
    }

    /// Apply `crm.company.update` and return the server's boolean flag.
    pub async fn company_update(&self, id: Id, fields: &CompanyFields) -> Result<bool> {
        restv3::update(self.0, "crm.company.update", id, fields.checked_values()?).await
    }

    /// Delete a company using `crm.company.delete` and return `result.result`.
    pub async fn company_delete(&self, id: Id) -> Result<bool> {
        restv3::delete(self.0, "crm.company.delete", id).await
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-crm-writes.md")]
struct CrmWritesGuide;

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Map, Value};
    use std::time::{Duration, Instant};

    fn contact(extra: Value) -> ContactFields {
        ContactFields {
            name: Some("Ann \"Q\"".into()),
            last_name: Some("Lee".into()),
            companies_id: Some(vec![Id(1), Id(2)]),
            opened: Some(true),
            phone: Some(vec![FieldValueInput {
                value_type_id: Some("WORK".into()),
                value: "+1".into(),
            }]),
            extra: extra.as_object().unwrap().clone(),
            ..ContactFields::default()
        }
    }

    #[test]
    fn view_serializes_the_same_bytes_as_values() {
        let cases = [
            json!({}),
            json!({"UF_CRM_1": [1, {"b": 2, "a": null}], "z": "z"}),
            // Typed keys inside extra keep extra's position; extra-only keys stay.
            json!({"opened": "N", "UF_X": 1, "name": null, "lastName": 5, "post": "p"}),
            json!({"companiesId": [], "phone": "x", "email": [1]}),
        ];
        for extra in cases {
            let fields = contact(extra.clone());
            let expected = serde_json::to_vec(&fields.values()).unwrap();
            assert_eq!(
                serde_json::to_vec(&fields.view()).unwrap(),
                expected,
                "{extra}"
            );
            let empty = ContactFields {
                extra: extra.as_object().unwrap().clone(),
                ..ContactFields::default()
            };
            let expected = serde_json::to_vec(&empty.values()).unwrap();
            assert_eq!(
                serde_json::to_vec(&empty.view()).unwrap(),
                expected,
                "{extra}"
            );
            assert_eq!(
                serde_json::to_value(fields.view()).unwrap(),
                Value::Object(fields.values())
            );
        }
        let company = CompanyFields {
            revenue: Some(1.5e300),
            title: Some("t".into()),
            ..CompanyFields::default()
        };
        assert_eq!(
            serde_json::to_vec(&company.view()).unwrap(),
            serde_json::to_vec(&company.values()).unwrap()
        );
    }

    /// Timing probe, ignored by default. Run with
    /// `cargo test --release --all-features --lib typed::crm::tests -- --ignored --nocapture`.
    #[test]
    #[ignore = "timing probe"]
    fn perf_write_fields() {
        let mut extra = Map::new();
        for i in 0..50 {
            extra.insert(format!("UF_CRM_{i}"), json!(format!("value {i}")));
        }
        extra.insert("UF_CRM_FILE".into(), json!(["a.pdf", "x".repeat(4 << 20)]));
        let fields = contact(Value::Object(extra));
        let time = |f: &dyn Fn() -> Vec<u8>| {
            let mut v: Vec<Duration> = (0..41)
                .map(|_| {
                    let start = Instant::now();
                    std::hint::black_box(f());
                    start.elapsed()
                })
                .collect();
            v.sort();
            v[v.len() / 2]
        };
        #[derive(Serialize)]
        struct Write<F> {
            fields: F,
        }
        let values = time(&|| {
            serde_json::to_vec(&Write {
                fields: fields.values(),
            })
            .unwrap()
        });
        let view = time(&|| {
            serde_json::to_vec(&Write {
                fields: fields.view(),
            })
            .unwrap()
        });
        println!("PERF write_fields 4MB values={values:?} view={view:?}");
        let small = contact(json!({"UF_CRM_1": "a", "UF_CRM_2": [1, 2], "UF_CRM_3": {"x": "y"}}));
        let time = |f: &dyn Fn() -> Vec<u8>| {
            let start = Instant::now();
            for _ in 0..100_000 {
                std::hint::black_box(f());
            }
            start.elapsed() / 100_000
        };
        let values = time(&|| {
            serde_json::to_vec(&Write {
                fields: small.values(),
            })
            .unwrap()
        });
        let view = time(&|| {
            serde_json::to_vec(&Write {
                fields: small.view(),
            })
            .unwrap()
        });
        println!("PERF write_fields small values={values:?} view={view:?}");
    }
}

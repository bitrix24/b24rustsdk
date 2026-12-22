//! REST v3 addresses of an individual company or contact requisite.

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::Requisites;
use crate::typed::restv3::{self, ListParams};
use crate::{CallOptions, Client, Error, Id, Result};

/// An address is unique within a requisite by its type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddressId {
    /// Requisite that holds the address.
    pub requisite_id: Id,
    /// Address type, for example 6 for a legal address.
    pub type_id: Id,
}

impl AddressId {
    /// Identify one address by the two IDs returned by [`Requisites::address_add`].
    pub fn new(requisite_id: Id, type_id: Id) -> Self {
        Self {
            requisite_id,
            type_id,
        }
    }

    fn check(self, client: &Client, method: &'static str) -> Result<()> {
        restv3::check_request(client, method, Some(self.requisite_id))?;
        if self.type_id == Id(0) {
            return Err(Error::Params("expected a positive address typeId".into()));
        }
        Ok(())
    }
}

/// Key and optional projection for [`Requisites::address_get`].
#[derive(Clone, Debug, Serialize)]
pub struct AddressGetParams {
    /// Both key fields are sent at the top level.
    #[serde(flatten)]
    pub id: AddressId,
    /// Field names to return. Omit to retrieve all fields.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub select: Option<Vec<String>>,
}

impl AddressGetParams {
    /// Request all address fields.
    pub fn new(id: AddressId) -> Self {
        Self { id, select: None }
    }
}

record! {
    /// An address projection. Empty strings are preserved, as are unknown fields in `raw`.
    Address, false, {
        requisite_id: Id => "requisiteId",
        type_id: Id => "typeId",
        address1: String => "address1",
        address2: String => "address2",
        city: String => "city",
        postal_code: String => "postalCode",
        region: String => "region",
        province: String => "province",
        country: String => "country",
        country_code: String => "countryCode",
    }
}

impl Address {
    fn check_key(
        &self,
        requisite_id: Id,
        type_id: Option<Id>,
        select: Option<&[String]>,
    ) -> Result<()> {
        let selected =
            |key: &str| select.is_none_or(|keys| keys.iter().any(|k| k == key || k == "*"));
        if (selected("requisiteId") && self.requisite_id.is_none())
            || (selected("typeId") && self.type_id.is_none())
            || self.requisite_id.is_some_and(|id| id != requisite_id)
            || self.type_id == Some(Id(0))
            || self
                .type_id
                .zip(type_id)
                .is_some_and(|(actual, expected)| actual != expected)
        {
            return Err(Error::Protocol(
                "missing or unexpected requisite address key",
            ));
        }
        Ok(())
    }
}

write_fields! {
    /// Mutable address fields. Use `extra` for additional fields and explicit nulls.
    AddressFields {
        address1: String => "address1",
        address2: String => "address2",
        city: String => "city",
        postal_code: String => "postalCode",
        region: String => "region",
        province: String => "province",
        country: String => "country",
        country_code: String => "countryCode",
    }
}

impl AddressFields {
    fn checked_values(&self, creating: bool) -> Result<Map<String, Value>> {
        let fields = self.values();
        let mut supplied = false;
        for (key, value) in &fields {
            match key.as_str() {
                "id" | "requisiteId" | "typeId" => {
                    return Err(Error::Params("supply the address key separately".into()));
                }
                "address1" | "address2" | "city" | "postalCode" | "region" | "province"
                | "country" | "countryCode" => {
                    if !value.is_null() && !value.is_string() {
                        return Err(Error::Params("expected a string address field".into()));
                    }
                    supplied |= !creating || value.as_str().is_some_and(|s| !s.trim().is_empty());
                }
                _ => {}
            }
        }
        if !supplied {
            return Err(Error::Params(
                "expected at least one address field, nonblank on creation".into(),
            ));
        }
        Ok(fields)
    }
}

fn filters_requisite_id(condition: &Value) -> bool {
    condition.get(0).and_then(Value::as_str) == Some("requisiteId")
        || condition
            .get("conditions")
            .and_then(Value::as_array)
            .is_some_and(|group| group.iter().any(filters_requisite_id))
}

impl Requisites<'_> {
    /// Retrieve a single address. Any returned key fields must match the request.
    pub async fn address_get(&self, params: &AddressGetParams) -> Result<Address> {
        let method = self.method(
            "crm.company.requisite.address.get",
            "crm.contact.requisite.address.get",
        );
        params.id.check(self.client, method)?;
        let item: Address = restv3::get(self.client, method, params).await?;
        item.check_key(
            params.id.requisite_id,
            Some(params.id.type_id),
            params.select.as_deref(),
        )?;
        Ok(item)
    }

    /// Read one page for the given requisite. Supply only additional conditions in
    /// `params.filter`. Pagination supports `offset` and a `limit` of 1 to 1000.
    pub async fn address_list(
        &self,
        requisite_id: Id,
        params: &ListParams,
    ) -> Result<Vec<Address>> {
        let method = self.method(
            "crm.company.requisite.address.list",
            "crm.contact.requisite.address.list",
        );
        restv3::check_request(self.client, method, Some(requisite_id))?;
        if params
            .pagination
            .is_some_and(|p| p.page.is_some() || p.limit.is_some_and(|n| !(1..=1000).contains(&n)))
        {
            return Err(Error::Params(
                "use offset instead of page and a limit between 1 and 1000".into(),
            ));
        }
        let mut body = super::list_body(params)?;
        let scope = json!(["requisiteId", "=", requisite_id]);
        if let Some(Value::Array(filter)) = body.get_mut("filter") {
            if filter.iter().any(filters_requisite_id) {
                return Err(Error::Params(
                    "requisiteId is already supplied by address_list".into(),
                ));
            }
            filter.insert(0, scope);
        } else {
            body["filter"] = json!([scope]);
        }
        let rows: Vec<Address> = restv3::list(self.client, method, &body).await?;
        for row in &rows {
            row.check_key(requisite_id, None, params.select.as_deref())?;
        }
        Ok(rows)
    }

    /// Create an address with at least one nonblank field. Require the full key in `result.id`.
    pub async fn address_add(&self, id: AddressId, fields: &AddressFields) -> Result<AddressId> {
        #[derive(Deserialize)]
        struct Created {
            id: Address,
            result: Option<bool>,
        }

        let method = self.method(
            "crm.company.requisite.address.add",
            "crm.contact.requisite.address.add",
        );
        id.check(self.client, method)?;
        let mut fields = fields.checked_values(true)?;
        fields.insert("requisiteId".into(), json!(id.requisite_id));
        fields.insert("typeId".into(), json!(id.type_id));
        let created: Created = restv3::call(
            self.client,
            method,
            &json!({"fields":fields}),
            CallOptions::default(),
            "expected an address key in result.id",
        )
        .await?;
        if created.result == Some(false) {
            return Err(Error::Protocol("conflicting address creation result"));
        }
        created
            .id
            .check_key(id.requisite_id, Some(id.type_id), None)?;
        Ok(id)
    }

    /// Update the supplied fields without changing the address key. Return `result.result`.
    pub async fn address_update(&self, id: AddressId, fields: &AddressFields) -> Result<bool> {
        let method = self.method(
            "crm.company.requisite.address.update",
            "crm.contact.requisite.address.update",
        );
        id.check(self.client, method)?;
        let fields = fields.checked_values(false)?;
        let params = json!({"requisiteId":id.requisite_id,"typeId":id.type_id,"fields":fields});
        restv3::write_status(self.client, method, &params).await
    }

    /// Delete only the address of this type and return the server's boolean flag.
    pub async fn address_delete(&self, id: AddressId) -> Result<bool> {
        let method = self.method(
            "crm.company.requisite.address.delete",
            "crm.contact.requisite.address.delete",
        );
        id.check(self.client, method)?;
        restv3::write_status(self.client, method, &id).await
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../../docs/typed-requisite-addresses.md")]
struct RequisiteAddressesGuide;

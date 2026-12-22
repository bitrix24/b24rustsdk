//! REST v3 requisites scoped to a company or a contact.

pub mod addresses;
pub mod banks;
pub mod presets;
pub mod records;

use super::Crm;
use crate::typed::restv3::ListParams;
use crate::Client;
use serde_json::Value;

/// CRM entity owning the requisite.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// Use company methods.
    Company,
    /// Use contact methods.
    Contact,
}

/// REST v3 operations for the selected kind of owner.
pub struct Requisites<'a> {
    client: &'a Client,
    owner: Owner,
}

impl<'a> Crm<'a> {
    /// Select the owner type for requisites, bank details and addresses.
    pub fn requisites(&self, owner: Owner) -> Requisites<'a> {
        Requisites {
            client: self.0,
            owner,
        }
    }
}

impl Requisites<'_> {
    fn method(&self, company: &'static str, contact: &'static str) -> &'static str {
        match self.owner {
            Owner::Company => company,
            Owner::Contact => contact,
        }
    }
}

// The requisite endpoints document lowercase directions. Use the common
// serializer first to preserve sort priority and catch duplicate keys.
fn list_body(params: &ListParams) -> crate::Result<Value> {
    let mut body = serde_json::to_value(params)
        .map_err(|_| crate::Error::Params("invalid requisite list parameters".into()))?;
    if let Some(Value::Object(order)) = body.get_mut("order") {
        for value in order.values_mut() {
            if let Value::String(direction) = value {
                direction.make_ascii_lowercase();
            }
        }
    }
    Ok(body)
}

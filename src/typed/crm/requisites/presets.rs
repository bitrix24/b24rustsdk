//! Active REST v3 requisite presets for companies and contacts.
//! The owner determines which preset is marked as the default.

use std::fmt;

use serde::{de::Error as _, Deserialize, Deserializer};
use serde_json::{json, value::RawValue, Map, Value};

use super::Requisites;
use crate::typed::restv3::{self, ListParams};
use crate::{Error, Id, Result};

/// The role of an entry in the preset's ordered field list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum FieldKind {
    /// A field that can be supplied when creating or updating a requisite.
    RequisiteField,
    /// A placeholder for the requisite's addresses, with an empty name.
    Address,
    /// A custom field.
    UserField,
    /// A kind this version does not know. Its name is in [`PresetField::raw`].
    Unknown,
}

impl<'de> Deserialize<'de> for FieldKind {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // A derived enum would also accept externally tagged objects.
        match String::deserialize(d)?.as_str() {
            "requisiteField" => Ok(Self::RequisiteField),
            "address" => Ok(Self::Address),
            "userField" => Ok(Self::UserField),
            _ => Ok(Self::Unknown),
        }
    }
}

// Unlike selected CRM rows, both preset objects are returned in full.
// Retain the exact JSON and expose extensions separately at both levels.
macro_rules! preset_record {
    ($(#[$meta:meta])* $name:ident { $($(#[$doc:meta])* $field:ident: $ty:ty),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone)]
        #[non_exhaustive]
        pub struct $name {
            $($(#[$doc])* pub $field: $ty,)+
            /// Additional properties returned by the server.
            pub extra: Map<String, Value>,
            /// Original JSON, including all known and additional properties.
            pub raw: Box<RawValue>,
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
                #[derive(Deserialize)]
                #[serde(rename_all = "camelCase")]
                struct Data {
                    $($field: $ty,)+
                    #[serde(flatten)]
                    extra: Map<String, Value>,
                }
                let raw = Box::<RawValue>::deserialize(d)?;
                let data: Data = serde_json::from_str(raw.get())
                    .map_err(|_| D::Error::custom(concat!("invalid ", stringify!($name))))?;
                Ok(Self { $($field: data.$field,)+ extra: data.extra, raw })
            }
        }
    };
}

preset_record! {
    /// An entry in a preset, in display order.
    PresetField {
        /// Field code, or the empty string for an address entry.
        name: String,
        /// How the entry is used on the requisite form.
        kind: FieldKind,
        /// Display label. An empty string requests the standard label.
        title: String,
        /// Whether the entry appears in the short form.
        in_short_list: bool,
        /// Position configured for this entry.
        sort: i64,
    }
}

preset_record! {
    /// A complete active requisite preset.
    Preset {
        /// Pass this ID as `presetId` when creating a requisite.
        id: Id,
        /// Display name.
        name: String,
        /// Whether this is the default for the selected owner type.
        is_default: bool,
        /// Preset sorting index.
        sort: i64,
        /// Returned by the list endpoint. The get endpoint may omit it.
        country_id: Option<Id>,
        /// Entries in the order supplied by the server.
        fields: Vec<PresetField>,
    }
}

impl Preset {
    fn check(&self, expected_id: Option<Id>) -> Result<()> {
        if self.id == Id(0) || expected_id.is_some_and(|id| self.id != id) {
            return Err(Error::Protocol("invalid or mismatched preset ID"));
        }
        if self.country_id == Some(Id(0)) || (expected_id.is_none() && self.country_id.is_none()) {
            return Err(Error::Protocol("invalid or missing preset countryId"));
        }
        for field in &self.fields {
            let valid = match field.kind {
                FieldKind::Address => field.name.is_empty(),
                FieldKind::RequisiteField | FieldKind::UserField => !field.name.trim().is_empty(),
                // Nothing is known about how such an entry is named.
                FieldKind::Unknown => true,
            };
            if !valid {
                return Err(Error::Protocol("invalid name for preset field kind"));
            }
        }
        Ok(())
    }
}

impl Requisites<'_> {
    /// Fetch one active preset by its positive ID, including the full field list.
    pub async fn preset_get(&self, id: Id) -> Result<Preset> {
        let method = self.method(
            "crm.company.requisite.preset.get",
            "crm.contact.requisite.preset.get",
        );
        restv3::check_request(self.client, method, Some(id))?;
        let preset: Preset = restv3::get(self.client, method, &json!({"id": id})).await?;
        preset.check(Some(id))?;
        Ok(preset)
    }

    /// Fetch all active presets. Only `order` by `sort` and/or `id` is supported.
    /// Omit it for ascending `sort`, then ascending `id`.
    pub async fn preset_list(&self, params: &ListParams) -> Result<Vec<Preset>> {
        let method = self.method(
            "crm.company.requisite.preset.list",
            "crm.contact.requisite.preset.list",
        );
        restv3::check_request(self.client, method, None)?;
        if params.filter.is_some() || params.select.is_some() || params.pagination.is_some() {
            return Err(Error::Params("preset_list only supports order".into()));
        }
        if params
            .order
            .0
            .iter()
            .any(|key| !matches!(key.field.as_str(), "sort" | "id"))
        {
            return Err(Error::Params(
                "presets can only be sorted by sort and id".into(),
            ));
        }
        let body = super::list_body(params)?;
        let presets: Vec<Preset> = restv3::list(self.client, method, &body).await?;
        for preset in &presets {
            preset.check(None)?;
        }
        Ok(presets)
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../../../docs/typed-requisite-presets.md")]
struct RequisitePresetsGuide;

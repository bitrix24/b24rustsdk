//! Optional typed methods on the existing [`Client`].
//!
//! REST v1 exposes [`Client::user`], [`Client::department`], [`Client::items`],
//! [`Client::crm_types`], [`Client::categories`], [`Client::statuses`],
//! [`Client::currencies`], [`Client::currency_localizations`], [`Client::product_rows`],
//! [`Client::requisites`], [`Client::bank_details`], [`Client::addresses`],
//! [`Client::requisite_links`], [`Client::requisite_presets`], [`Client::preset_fields`],
//! [`Client::requisite_userfields`], [`Client::templates`], [`Client::numerators`] and
//! [`Client::application`]. With the `oauth` feature, an application session also
//! supports `Client::events`, `Client::options` and `Client::placements`.
//! Use [`Client::crm`] or [`Client::tasks`]
//! for REST v3. Each call checks the endpoint before sending. Reads opt in
//! to retries after ambiguous failures. Writes keep the default write policy.
//!
//! Selected fields are optional. Each record also exposes the original JSON
//! in `raw`, including custom fields and related objects.
//!
//! ```no_run
//! use bitrix24::{Client, Id, Result};
//! use bitrix24::typed::restv3::{GetParams, ListParams, Order, Sort};
//!
//! async fn read(client: &Client) -> Result<()> {
//!     let task = client.tasks().get(&GetParams::new(Id(42))).await?;
//!     let deals = client.crm().deal_list(&ListParams {
//!         order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
//!         ..Default::default()
//!     }).await?;
//!     Ok(())
//! }
//! ```

use crate::Client;

// A selected row may omit even its ID. Keep the original JSON (including
// unknown fields) alongside the projection without logging either of them.
macro_rules! record {
    ($(#[$meta:meta])* $name:ident, $empty:expr, { $($field:ident: $ty:ty => $key:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone)]
        #[non_exhaustive]
        pub struct $name {
            $(
                #[doc = concat!("Selected `", $key, "` field.")]
                pub $field: Option<$ty>,
            )+
            /// Original JSON including related objects and custom fields.
            pub raw: Box<serde_json::value::RawValue>,
        }

        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }

        impl<'de> serde::Deserialize<'de> for $name {
            fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
                #[derive(serde::Deserialize)]
                struct Projection {
                    $(#[serde(rename = $key)] $field: Option<$ty>,)+
                }
                let raw: Box<serde_json::value::RawValue> = serde::Deserialize::deserialize(d)?;
                let json = raw.get().trim();
                // Serde also accepts positional arrays for structs. Only an
                // empty CRM projection may be represented as an array.
                let object = if json.starts_with('{') {
                    json
                } else if $empty && json.starts_with('[') && crate::is_empty(&raw) {
                    "{}"
                } else {
                    return Err(serde::de::Error::custom("expected a record object"));
                };
                let row: Projection = serde_json::from_str(object)
                    .map_err(|_| serde::de::Error::custom(concat!("invalid ", stringify!($name), " field")))?;
                Ok(Self { $($field: row.$field,)+ raw })
            }
        }
    };
}

// Build only the fields object here. List parameters are serialized directly
// to retain the order supplied by the caller.
macro_rules! write_fields {
    ($(#[$meta:meta])* $name:ident { $($field:ident: $ty:ty => $key:literal),+ $(,)? }) => {
        $(#[$meta])*
        #[derive(Clone, Default)]
        pub struct $name {
            $(
                #[doc = concat!("Send `", $key, "` when set.")]
                pub $field: Option<$ty>,
            )+
            /// Additional fields follow each method’s validation rules, including for nulls.
            /// Typed values win.
            pub extra: serde_json::Map<String, serde_json::Value>,
        }

        impl $name {
            #[allow(dead_code)]
            fn values(&self) -> serde_json::Map<String, serde_json::Value> {
                let mut values = self.extra.clone();
                $(
                    if let Some(value) = &self.$field {
                        values.insert($key.into(), serde_json::json!(value));
                    }
                )+
                values
            }

            /// Serialize the same object as [Self::values] without copying `extra`.
            #[allow(dead_code)]
            fn view(&self) -> crate::typed::Values<'_, Self> {
                crate::typed::Values(self)
            }
        }

        impl crate::typed::FieldValues for $name {
            fn serialize_values<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
                use serde::ser::SerializeMap;
                // A typed value replaces an `extra` member in place, as
                // Map::insert does; the rest follow in declaration order.
                let added = 0 $(+ usize::from(self.$field.is_some() && !self.extra.contains_key($key)))+;
                let mut map = serializer.serialize_map(Some(self.extra.len() + added))?;
                for (key, value) in &self.extra {
                    match key.as_str() {
                        $($key if self.$field.is_some() => map.serialize_entry(key, &self.$field)?,)+
                        _ => map.serialize_entry(key, value)?,
                    }
                }
                $(
                    if let Some(value) = &self.$field {
                        if !self.extra.contains_key($key) {
                            map.serialize_entry($key, value)?;
                        }
                    }
                )+
                map.end()
            }
        }
    };
}

/// A `write_fields!` struct serialized as the object its `values()` builds.
pub(crate) trait FieldValues {
    fn serialize_values<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error>;
}

/// Borrowing serializer for a `write_fields!` struct; see [FieldValues].
pub(crate) struct Values<'a, T>(pub(crate) &'a T);

impl<T: FieldValues> serde::Serialize for Values<'_, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize_values(serializer)
    }
}

/// Sorting index. REST v1 returns both integers and decimal strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SortIndex(pub i64);

impl<'de> serde::Deserialize<'de> for SortIndex {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(serde::Deserialize)]
        #[serde(untagged)]
        enum Index {
            Number(i64),
            Text(String),
        }
        match Index::deserialize(d)? {
            Index::Number(value) => Ok(Self(value)),
            Index::Text(value) => value.parse().map(Self).map_err(serde::de::Error::custom),
        }
    }
}

pub mod addresses;
pub mod application;
pub mod bank_details;
pub mod categories;
pub mod crm;
pub mod currencies;
pub mod currency_localizations;
pub mod department;
pub mod events;
pub mod numerators;
pub mod options;
pub mod placements;
pub mod preset_fields;
pub mod product_rows;
pub mod requisite_links;
pub mod requisite_presets;
pub mod requisite_userfields;
pub mod requisites;
pub mod restv3;
pub mod statuses;
pub mod tasks;
pub mod templates;
pub mod user;

impl Client {
    /// Borrow this client for REST v1 user calls.
    pub fn user(&self) -> user::Users<'_> {
        user::Users(self)
    }

    /// Borrow this client for REST v3 CRM calls.
    pub fn crm(&self) -> crm::Crm<'_> {
        crm::Crm(self)
    }

    /// Borrow this client for REST v3 task calls.
    pub fn tasks(&self) -> tasks::Tasks<'_> {
        tasks::Tasks(self)
    }
}

// Compile the standalone guide with the crate's own feature and dependency set.
#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-0.1.md")]
struct TypedGuide;

//! Currency display rules per language, accessed through [Client::currency_localizations].
//! These REST v1 methods use the CRM scope.

use std::collections::{BTreeMap, HashSet};

use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, value::RawValue};

pub use super::crm::items::{Field, Fields, YesNo};
use crate::{response::object, CallOptions, CallResult, Client, Error, Result};

/// Number of fractional digits. REST v1 returns integers and decimal strings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecimalPlaces(pub u64);

impl<'de> Deserialize<'de> for DecimalPlaces {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Count {
            Number(u64),
            Text(String),
        }
        match Count::deserialize(d)? {
            Count::Number(n) => Ok(Self(n)),
            Count::Text(s) if s.bytes().all(|b| b.is_ascii_digit()) => {
                s.parse().map(Self).map_err(serde::de::Error::custom)
            }
            _ => Err(serde::de::Error::custom("invalid decimal place count")),
        }
    }
}

record! {
    /// Display rules for one language. The language ID is the enclosing map key.
    Localization, false, {
        full_name: String => "FULL_NAME",
        format_string: String => "FORMAT_STRING",
        dec_point: String => "DEC_POINT",
        thousands_variant: String => "THOUSANDS_VARIANT",
        thousands_sep: String => "THOUSANDS_SEP",
        decimals: DecimalPlaces => "DECIMALS",
        hide_zero: YesNo => "HIDE_ZERO",
    }
}

/// Localizations keyed by the language ID as returned by the portal.
pub type Localizations = BTreeMap<String, Localization>;

/// Grouping options for a localization write.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[non_exhaustive]
pub enum ThousandsVariant {
    /// Send an empty code to use a custom separator on creation.
    #[serde(rename = "")]
    Custom,
    /// Disable grouping.
    #[serde(rename = "N")]
    None,
    /// Separate groups with a comma.
    #[serde(rename = "C")]
    Comma,
    /// Separate groups with a period.
    #[serde(rename = "D")]
    Dot,
    /// Separate groups with a space.
    #[serde(rename = "S")]
    Space,
    /// Separate groups with a non-breaking space.
    #[serde(rename = "B")]
    NonBreakingSpace,
}

/// Settings for one language in [CurrencyLocalizations::set]. Unset fields are omitted.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct LocalizationFields {
    /// Localized currency name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full_name: Option<String>,
    /// Display pattern containing `#`. Supply it when adding a language.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub format_string: Option<String>,
    /// Decimal separator.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dec_point: Option<String>,
    /// A nonempty code takes precedence over the custom separator on the server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thousands_variant: Option<ThousandsVariant>,
    /// Custom grouping separator, for example `&#8239;`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thousands_sep: Option<String>,
    /// Number of fractional digits, including zero.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u64>,
    /// Whether to hide insignificant zeros.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide_zero: Option<YesNo>,
    /// Additional field values, kept verbatim. Typed field names are reserved.
    #[serde(flatten)]
    pub extra: BTreeMap<String, Box<RawValue>>,
}

impl LocalizationFields {
    /// Supply the template required when creating a localization.
    pub fn new(format: impl Into<String>) -> Self {
        Self {
            format_string: Some(format.into()),
            ..Self::default()
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.full_name.is_none()
            && self.format_string.is_none()
            && self.dec_point.is_none()
            && self.thousands_variant.is_none()
            && self.thousands_sep.is_none()
            && self.decimals.is_none()
            && self.hide_zero.is_none()
            && self.extra.is_empty()
    }

    pub(super) fn check(&self) -> Result<()> {
        if self
            .format_string
            .as_ref()
            .is_some_and(|s| !s.contains('#'))
        {
            return Err(Error::Params("expected # in FORMAT_STRING".into()));
        }
        if self.thousands_sep.as_deref() == Some("") {
            return Err(Error::Params("empty THOUSANDS_SEP".into()));
        }
        for key in self.extra.keys() {
            if key.trim().is_empty()
                || matches!(
                    key.trim().to_ascii_uppercase().as_str(),
                    "FULL_NAME"
                        | "FORMAT_STRING"
                        | "DEC_POINT"
                        | "THOUSANDS_VARIANT"
                        | "THOUSANDS_SEP"
                        | "DECIMALS"
                        | "HIDE_ZERO"
                )
            {
                return Err(Error::Params(
                    "invalid additional localization field".into(),
                ));
            }
        }
        Ok(())
    }
}

pub(super) fn check_currency(id: &str) -> Result<()> {
    if id.len() != 3 || !id.bytes().all(|c| c.is_ascii_alphabetic()) {
        return Err(Error::Params("expected a currency code".into()));
    }
    Ok(())
}

fn valid_language(lid: &str) -> bool {
    lid.len() == 2 && lid.bytes().all(|c| c.is_ascii_alphabetic())
}

pub(super) fn check_languages<'a>(lids: impl IntoIterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    for lid in lids {
        if !valid_language(lid) || !seen.insert(lid.to_ascii_lowercase()) {
            return Err(Error::Params("invalid or repeated language ID".into()));
        }
    }
    Ok(())
}

// Decode from raw members so duplicate keys cannot silently overwrite a row.
fn decode_map<T: DeserializeOwned>(
    raw: &RawValue,
    valid: impl Fn(&str, &T) -> bool,
) -> Result<BTreeMap<String, T>> {
    let entries =
        object(raw, &mut None).ok_or(Error::Protocol("expected a currency localization map"))?;
    entries
        .into_iter()
        .map(|(name, raw)| {
            let raw = raw.ok_or(Error::Protocol("duplicate currency localization key"))?;
            let row = serde_json::from_str(raw.get())
                .map_err(|_| Error::Protocol("invalid currency localization record"))?;
            if !valid(&name, &row) {
                return Err(Error::Protocol("invalid currency localization map entry"));
            }
            Ok((name.into_owned(), row))
        })
        .collect()
}

pub(super) fn decode_fields(response: &CallResult) -> Result<Fields> {
    decode_map(&response.result, |name, field: &Field| {
        !name.trim().is_empty()
            && !matches!(name, "fields" | "result")
            && field
                .field_type
                .as_deref()
                .is_some_and(|s| !s.trim().is_empty())
    })
}

pub(super) fn decode_languages(raw: &RawValue) -> Result<Localizations> {
    let rows = decode_map(raw, |lid, _| valid_language(lid))?;
    check_languages(rows.keys().map(String::as_str))
        .map_err(|_| Error::Protocol("duplicate currency language"))?;
    Ok(rows)
}

/// REST v1 localization methods for CRM currencies.
pub struct CurrencyLocalizations<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 currency localizations.
    pub fn currency_localizations(&self) -> CurrencyLocalizations<'_> {
        CurrencyLocalizations(self)
    }
}

impl CurrencyLocalizations<'_> {
    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.0)
    }

    /// Read field descriptions keyed directly by REST field name.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.currency.localizations.fields";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        decode_fields(&response)
    }

    /// Read the language map for one ISO 4217 currency code.
    pub async fn get(&self, id: &str) -> Result<Localizations> {
        const METHOD: &str = "crm.currency.localizations.get";
        let client = self.v1(METHOD)?;
        check_currency(id)?;
        let response = client
            .call_opts(METHOD, &json!({"id": id}), CallOptions::idempotent())
            .await?;
        decode_languages(&response.result)
    }

    /// Add or update the specified languages. Preserve a literal `false` result.
    pub async fn set(
        &self,
        id: &str,
        localizations: &BTreeMap<String, LocalizationFields>,
    ) -> Result<bool> {
        const METHOD: &str = "crm.currency.localizations.set";
        let client = self.v1(METHOD)?;
        check_currency(id)?;
        check_languages(localizations.keys().map(String::as_str))?;
        for fields in localizations.values() {
            fields.check()?;
        }

        // Serialize directly: passing RawValue through Value could round numbers.
        #[derive(Serialize)]
        struct Params<'a> {
            id: &'a str,
            localizations: &'a BTreeMap<String, LocalizationFields>,
        }
        client
            .call(METHOD, &Params { id, localizations })
            .await?
            .decode()
            .map_err(|_| Error::Protocol("expected a boolean localization update result"))
    }

    /// Delete only the listed languages. Preserve a literal `false` result.
    pub async fn delete(&self, id: &str, lids: &[&str]) -> Result<bool> {
        const METHOD: &str = "crm.currency.localizations.delete";
        let client = self.v1(METHOD)?;
        check_currency(id)?;
        check_languages(lids.iter().copied())?;
        client
            .call(METHOD, &json!({"id": id, "lids": lids}))
            .await?
            .decode()
            .map_err(|_| Error::Protocol("expected a boolean localization deletion result"))
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-currency-localizations.md")]
struct CurrencyLocalizationsGuide;

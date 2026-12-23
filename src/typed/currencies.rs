//! REST v1 CRM currencies. Use [Client::currencies] with a REST v1 endpoint.

use std::{
    collections::{BTreeMap, HashSet},
    fmt,
    str::FromStr,
};

use serde::{
    de::{DeserializeOwned, Error as _},
    ser::{Error as _, SerializeMap},
    Deserialize, Deserializer, Serialize, Serializer,
};
use serde_json::{json, value::RawValue};

pub use super::crm::items::{Direction, Field, Fields, Order, Sort, YesNo};
use super::currency_localizations::{
    check_currency as check_code, check_languages, decode_fields, decode_languages,
};
pub use super::currency_localizations::{
    DecimalPlaces, Localization, LocalizationFields, ThousandsVariant,
};
pub use super::SortIndex;
use crate::{CallOptions, CallResult, Client, Error, Result};

/// A positive decimal exchange rate parsed without floating-point conversion.
/// Both numeric and quoted rates are read exactly. Writes send a JSON number.
#[derive(Clone, Serialize)]
#[serde(transparent)]
pub struct Rate(Box<RawValue>);

impl Rate {
    /// Exact decimal spelling, including any trailing zeros.
    pub fn as_str(&self) -> &str {
        self.0.get()
    }
}

impl fmt::Debug for Rate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Rate").finish_non_exhaustive()
    }
}

impl FromStr for Rate {
    type Err = Error;

    fn from_str(text: &str) -> Result<Self> {
        // RawValue checks the full JSON grammar. Restrict it to positive numbers,
        // ignoring exponent digits when testing for zero.
        let invalid = || Error::Params("expected a positive decimal exchange rate".into());
        if !text.starts_with(|c: char| c.is_ascii_digit()) || text.trim() != text {
            return Err(invalid());
        }
        let raw = RawValue::from_string(text.to_owned()).map_err(|_| invalid())?;
        let mantissa = text.split(['e', 'E']).next().unwrap_or_default();
        if !mantissa.bytes().any(|b| matches!(b, b'1'..=b'9')) {
            return Err(invalid());
        }
        Ok(Self(raw))
    }
}

impl<'de> Deserialize<'de> for Rate {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(d)?;
        let text = raw.get();
        if text.starts_with('"') {
            let value: String = serde_json::from_str(text).map_err(D::Error::custom)?;
            value.parse().map_err(D::Error::custom)
        } else {
            text.parse().map_err(D::Error::custom)
        }
    }
}

/// A nonnegative integer returned as a JSON string or number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Count(pub u64);

impl<'de> Deserialize<'de> for Count {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        crate::Id::deserialize(d).map(|n| Self(n.get()))
    }
}

/// Localizations by language ID. A PHP empty array is an empty map.
#[derive(Clone)]
pub struct Localizations(pub BTreeMap<String, Localization>);

impl<'de> Deserialize<'de> for Localizations {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = <&RawValue>::deserialize(d)?;
        if raw.get().starts_with('[') && crate::is_empty(raw) {
            return Ok(Self(BTreeMap::new()));
        }
        decode_languages(raw).map(Self).map_err(D::Error::custom)
    }
}

record! {
    /// A currency with display settings for the current language.
    /// Only the single-record response normally includes all languages in `LANG`.
    Currency, false, {
        currency: String => "CURRENCY",
        amount_cnt: Count => "AMOUNT_CNT",
        amount: Rate => "AMOUNT",
        sort: SortIndex => "SORT",
        base: YesNo => "BASE",
        full_name: String => "FULL_NAME",
        lid: String => "LID",
        format_string: String => "FORMAT_STRING",
        dec_point: String => "DEC_POINT",
        thousands_sep: String => "THOUSANDS_SEP",
        decimals: DecimalPlaces => "DECIMALS",
        date_update: String => "DATE_UPDATE",
        lang: Localizations => "LANG",
    }
}

/// Parameters for the unpaginated currency list.
#[derive(Clone, Default, Serialize)]
pub struct ListParams {
    /// Sort by `sort`, `currency` or `name`. The server uses only the first key.
    #[serde(
        skip_serializing_if = "empty_order",
        serialize_with = "serialize_order"
    )]
    pub order: Order,
}

fn empty_order(order: &Order) -> bool {
    order.0.is_empty()
}

// This endpoint documents lowercase direction values.
fn serialize_order<S: Serializer>(order: &Order, s: S) -> Result<S::Ok, S::Error> {
    let mut seen = HashSet::new();
    let mut map = s.serialize_map(Some(order.0.len()))?;
    for key in &order.0 {
        if key.field.trim().is_empty() || !seen.insert(&key.field) {
            return Err(S::Error::custom("empty or duplicate currency sort key"));
        }
        let direction = match key.direction {
            Direction::Asc => "asc",
            Direction::Desc => "desc",
        };
        map.serialize_entry(&key.field, direction)?;
    }
    map.end()
}

/// All currencies and the portal's count, if present.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Rows in response order.
    pub currencies: Vec<Currency>,
    /// Top-level `total` preserved as supplied, including zero.
    pub total: Option<u64>,
}

/// Fields for adding a currency.
#[derive(Clone, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct AddFields {
    /// Three-letter currency code.
    pub currency: String,
    /// Number of currency units priced by the rate.
    pub amount_cnt: u64,
    /// Price of the specified units in the base currency.
    pub amount: Rate,
    /// Sorting index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// Legacy flag ignored by the server. Use [Currencies::base_set] to change the base.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<YesNo>,
    /// Localizations keyed by language ID.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub lang: BTreeMap<String, LocalizationFields>,
}

impl AddFields {
    /// Supply the currency code, nominal unit count and rate.
    pub fn new(currency: impl Into<String>, amount_cnt: u64, amount: Rate) -> Self {
        Self {
            currency: currency.into(),
            amount_cnt,
            amount,
            sort: None,
            base: None,
            lang: BTreeMap::new(),
        }
    }
}

/// Changes to an existing currency. Omitted settings are left unchanged.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct UpdateFields {
    /// New number of currency units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount_cnt: Option<u64>,
    /// New exchange rate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub amount: Option<Rate>,
    /// New sorting index.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sort: Option<i64>,
    /// Legacy flag ignored by the server. Use [Currencies::base_set] to change the base.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub base: Option<YesNo>,
    /// Only the listed languages are updated.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub lang: BTreeMap<String, LocalizationFields>,
}

// Serialize directly to bytes through Client::call. A json! wrapper would
// convert a decimal RawValue into a Value and could round the number.
#[derive(Serialize)]
struct Write<'a, T> {
    #[serde(rename = "ID", skip_serializing_if = "Option::is_none")]
    id: Option<&'a str>,
    fields: &'a T,
}

fn valid_code(code: &str) -> bool {
    code.len() == 3 && code.bytes().all(|b| b.is_ascii_alphabetic())
}

fn check_fields(
    count: Option<u64>,
    lang: &BTreeMap<String, LocalizationFields>,
    adding: bool,
) -> Result<()> {
    if count == Some(0) {
        return Err(Error::Params("expected positive AMOUNT_CNT".into()));
    }
    check_languages(lang.keys().map(String::as_str))?;
    for settings in lang.values() {
        settings.check()?;
        if adding && settings.format_string.is_none() {
            return Err(Error::Params("expected a new currency format".into()));
        }
        if settings.is_empty() {
            return Err(Error::Params(
                "expected currency localization settings".into(),
            ));
        }
    }
    Ok(())
}

fn decode<T: DeserializeOwned>(response: &CallResult, message: &'static str) -> Result<T> {
    response.decode().map_err(|_| Error::Protocol(message))
}

/// REST v1 CRM currency operations.
pub struct Currencies<'a>(&'a Client);

impl Client {
    /// Borrow this client for REST v1 CRM currency calls.
    pub fn currencies(&self) -> Currencies<'_> {
        Currencies(self)
    }
}

impl Currencies<'_> {
    fn v1(&self, method: &'static str) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(self.0)
    }

    /// Read the direct map of currency field descriptions.
    pub async fn fields(&self) -> Result<Fields> {
        const METHOD: &str = "crm.currency.fields";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        decode_fields(&response)
    }

    /// Get one currency, checking its code without regard to ASCII case.
    pub async fn get(&self, id: &str) -> Result<Currency> {
        const METHOD: &str = "crm.currency.get";
        let client = self.v1(METHOD)?;
        check_code(id)?;
        let response = client
            .call_opts(METHOD, &json!({"id":id}), CallOptions::idempotent())
            .await?;
        let row: Currency = decode(&response, "expected a currency object")?;
        if !row
            .currency
            .as_deref()
            .is_some_and(|code| code.eq_ignore_ascii_case(id))
        {
            return Err(Error::Protocol("missing or unexpected currency code"));
        }
        if row.amount_cnt == Some(Count(0)) {
            return Err(Error::Protocol("zero currency nominal amount"));
        }
        Ok(row)
    }

    /// Read all currencies in one request. Each row must include its currency code.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.currency.list";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let currencies: Vec<Currency> = decode(&response, "expected a currency array")?;
        let mut seen = HashSet::new();
        let mut has_base = false;
        for row in &currencies {
            if row.amount_cnt == Some(Count(0)) {
                return Err(Error::Protocol("zero currency nominal amount"));
            }
            if row.base == Some(YesNo::Yes) {
                if has_base {
                    return Err(Error::Protocol("multiple base currencies"));
                }
                has_base = true;
            }
            let Some(code) = row.currency.as_deref().filter(|code| valid_code(code)) else {
                return Err(Error::Protocol("missing or invalid currency code in list"));
            };
            if !seen.insert(code.to_ascii_uppercase()) {
                return Err(Error::Protocol("duplicate currency code in list"));
            }
        }
        Ok(ListResult {
            currencies,
            total: response.total,
        })
    }

    /// Create a currency and return the confirmed code.
    pub async fn add(&self, fields: &AddFields) -> Result<String> {
        const METHOD: &str = "crm.currency.add";
        let client = self.v1(METHOD)?;
        check_code(&fields.currency)?;
        check_fields(Some(fields.amount_cnt), &fields.lang, true)?;
        let response = client.call(METHOD, &Write { id: None, fields }).await?;
        let code: String = decode(&response, "expected the created currency code")?;
        if !code.eq_ignore_ascii_case(&fields.currency) {
            return Err(Error::Protocol("unexpected created currency code"));
        }
        Ok(code)
    }

    /// Update a currency using uppercase `ID`. Return the actual boolean result.
    pub async fn update(&self, id: &str, fields: &UpdateFields) -> Result<bool> {
        const METHOD: &str = "crm.currency.update";
        let client = self.v1(METHOD)?;
        check_code(id)?;
        if fields.amount_cnt.is_none()
            && fields.amount.is_none()
            && fields.sort.is_none()
            && fields.lang.is_empty()
        {
            return Err(Error::Params("expected currency changes".into()));
        }
        check_fields(fields.amount_cnt, &fields.lang, false)?;
        let response = client
            .call(
                METHOD,
                &Write {
                    id: Some(id),
                    fields,
                },
            )
            .await?;
        decode(&response, "expected a boolean currency update result")
    }

    /// Delete the specified currency and return the actual boolean result.
    pub async fn delete(&self, id: &str) -> Result<bool> {
        const METHOD: &str = "crm.currency.delete";
        let client = self.v1(METHOD)?;
        check_code(id)?;
        let response = client.call(METHOD, &json!({"id":id})).await?;
        decode(&response, "expected a boolean currency deletion result")
    }

    /// Read the code of the current base currency.
    pub async fn base_get(&self) -> Result<String> {
        const METHOD: &str = "crm.currency.base.get";
        let response = self
            .v1(METHOD)?
            .call_opts(METHOD, &(), CallOptions::idempotent())
            .await?;
        let code: String = decode(&response, "expected the base currency code")?;
        if !valid_code(&code) {
            return Err(Error::Protocol("invalid base currency code"));
        }
        Ok(code)
    }

    /// Change the base currency. The server does not recalculate other rates.
    pub async fn base_set(&self, id: &str) -> Result<bool> {
        const METHOD: &str = "crm.currency.base.set";
        let client = self.v1(METHOD)?;
        check_code(id)?;
        let response = client.call(METHOD, &json!({"id":id})).await?;
        decode(&response, "expected a boolean base currency result")
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-currencies.md")]
struct CurrenciesGuide;

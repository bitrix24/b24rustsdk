//! REST v1 CRM document numerators. Obtain a handle with [`Client::numerators`].

use serde::{de::DeserializeOwned, Deserialize, Deserializer, Serialize};
use serde_json::json;

use crate::{response::object, CallOptions, CallResult, Client, Error, Id, Result};

/// Counter reset interval. Use [`Self::Disabled`] to send an empty string.
/// The portal can report a disabled interval as JSON null.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum ResetPeriod {
    /// Keep counting without a periodic reset.
    #[serde(rename = "")]
    Disabled,
    /// Reset every day.
    Day,
    /// Reset every month.
    Month,
    /// Reset every year.
    Year,
    /// An interval this version does not know. Its name is in [`Sequence::raw`].
    /// Two unknown intervals compare equal. Writing one fails before any request
    /// is sent, and `serde_json::json!` panics on it as on any value that does
    /// not serialize.
    #[serde(skip_serializing)]
    Unknown,
}

// A derived enum would also accept externally tagged objects such as {"day":null}.
impl<'de> Deserialize<'de> for ResetPeriod {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        match String::deserialize(deserializer)?.as_str() {
            "" => Ok(Self::Disabled),
            "day" => Ok(Self::Day),
            "month" => Ok(Self::Month),
            "year" => Ok(Self::Year),
            _ => Ok(Self::Unknown),
        }
    }
}

record! {
    /// Stored settings of the sequential number generator.
    Sequence, false, {
        start: i64 => "start",
        step: i64 => "step",
        length: i64 => "length",
        pad_string: String => "padString",
        periodic_by: ResetPeriod => "periodicBy",
        timezone: String => "timezone",
        is_direct_numeration: bool => "isDirectNumeration",
    }
}

record! {
    /// Generator settings. Additional generators are retained in `raw`.
    /// PHP also serializes empty settings as `[]`; the original form remains in `raw`.
    Settings, true, {
        sequence: Sequence => "Bitrix_Main_Numerator_Generator_SequentNumberGenerator",
    }
}

record! {
    /// A CRM document numerator. List entries may omit the symbolic code.
    Numerator, false, {
        id: Id => "id",
        name: String => "name",
        template: String => "template",
        code: String => "code",
        settings: Settings => "settings",
    }
}

/// Sequential generator parameters. Only supplied values are sent.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SequenceInput {
    /// Initial counter value.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<i64>,
    /// Counter increment.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<i64>,
    /// Minimum number length, or zero for no padding.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub length: Option<i64>,
    /// Character used for left padding.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pad_string: Option<String>,
    /// Reset interval, including an explicit [`ResetPeriod::Disabled`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub periodic_by: Option<ResetPeriod>,
    /// Time zone used for periodic resets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub timezone: Option<String>,
    /// Enable or disable direct numbering.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_direct_numeration: Option<bool>,
}

/// The `fields.settings` object for creation and partial updates.
#[derive(Clone, Serialize)]
pub struct SettingsInput {
    /// Options under the REST key `Bitrix_Main_Numerator_Generator_SequentNumberGenerator`.
    #[serde(rename = "Bitrix_Main_Numerator_Generator_SequentNumberGenerator")]
    pub sequence: SequenceInput,
}

impl SettingsInput {
    /// Settings of the sequential number generator.
    pub fn new(sequence: SequenceInput) -> Self {
        Self { sequence }
    }
}

write_fields! {
    /// Values for [`Numerators::add`] and [`Numerators::update`].
    /// Creation requires both a name and a number template.
    NumeratorFields {
        name: String => "name",
        template: String => "template",
        settings: SettingsInput => "settings",
    }
}

impl NumeratorFields {
    /// Set the required creation fields, for example `("Invoices", "INV-{NUMBER}")`.
    pub fn new(name: impl Into<String>, template: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            template: Some(template.into()),
            ..Self::default()
        }
    }

    // Checked before serialization, which some paths treat as infallible.
    fn check(&self) -> Result<()> {
        let period = self.settings.as_ref().and_then(|s| s.sequence.periodic_by);
        if period == Some(ResetPeriod::Unknown) {
            return Err(Error::Params(
                "cannot write an unknown numerator reset period".into(),
            ));
        }
        Ok(())
    }
}

// Same bytes as `json!({"id": id, "fields": fields})` without copying the fields.
#[derive(Serialize)]
struct Write<F> {
    #[serde(skip_serializing_if = "Option::is_none")]
    id: Option<Id>,
    fields: F,
}

/// Request one page of up to 50 CRM numerators.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct ListParams {
    /// Zero-based offset. Omit for the first page.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<u64>,
}

/// A page returned by `crm.documentgenerator.numerator.list`.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct ListResult {
    /// Numerators in server order.
    pub numerators: Vec<Numerator>,
    /// Top-level count for this page only, if supplied.
    pub total: Option<u64>,
    /// Offset to request after a full page. A short or empty page ends the scan.
    pub next_start: Option<u64>,
}

// get/add wrap a record, update returns it directly and list wraps an array.
// Inspect the original keys so duplicate or mixed identities cannot be lost.
enum Shape {
    Wrapped,
    Direct,
    Page,
}

fn decode_result<T: DeserializeOwned>(response: &CallResult, shape: Shape) -> Result<T> {
    let mut issue = None;
    let mut fields = object(&response.result, &mut issue)
        .ok_or(Error::Protocol("expected a CRM numerator result object"))?;
    if let Some(reason) = issue {
        return Err(Error::Protocol(reason));
    }
    let single = fields.remove("numerator").flatten();
    let page = fields.remove("numerators").flatten();
    let raw = match (shape, single, page, fields.contains_key("id")) {
        (Shape::Wrapped, Some(row), None, false) => row,
        (Shape::Page, None, Some(rows), false) => rows,
        (Shape::Direct, None, None, true) => &response.result,
        _ => return Err(Error::Protocol("unexpected CRM numerator result shape")),
    };
    serde_json::from_str(raw.get()).map_err(|_| Error::Protocol("invalid CRM numerator data"))
}

fn single(response: &CallResult, shape: Shape, expected: Option<Id>) -> Result<Numerator> {
    let row: Numerator = decode_result(response, shape)?;
    if row.id.is_none_or(|id| id.get() == 0) || (expected.is_some() && row.id != expected) {
        return Err(Error::Protocol("missing or unexpected numerator ID"));
    }
    Ok(row)
}

/// REST v1 methods for document numerators in CRM.
pub struct Numerators<'a>(&'a Client);

impl Client {
    /// Borrow this client for `crm.documentgenerator.numerator.*`.
    pub fn numerators(&self) -> Numerators<'_> {
        Numerators(self)
    }
}

impl Numerators<'_> {
    fn v1(&self, method: &'static str, id: Option<Id>) -> Result<&Client> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        if id == Some(Id(0)) {
            return Err(Error::Params("expected a positive numerator ID".into()));
        }
        Ok(self.0)
    }

    /// Read one page. This method supplies no server cursor, so advance by
    /// [`ListResult::next_start`] even if the reported page count is missing.
    pub async fn list(&self, params: &ListParams) -> Result<ListResult> {
        const METHOD: &str = "crm.documentgenerator.numerator.list";
        const PAGE_SIZE: usize = 50;
        let response = self
            .v1(METHOD, None)?
            .call_opts(METHOD, params, CallOptions::idempotent())
            .await?;
        let numerators: Vec<Numerator> = decode_result(&response, Shape::Page)?;
        if numerators.iter().any(|row| row.id == Some(Id(0))) {
            return Err(Error::Protocol("invalid numerator ID"));
        }
        let next_start = match numerators.len() {
            PAGE_SIZE => Some(
                params
                    .start
                    .unwrap_or(0)
                    .checked_add(PAGE_SIZE as u64)
                    .ok_or(Error::Protocol("numerator offset overflow"))?,
            ),
            n if n < PAGE_SIZE => None,
            _ => return Err(Error::Protocol("oversized numerator page")),
        };
        Ok(ListResult {
            numerators,
            total: response.total,
            next_start,
        })
    }

    /// Retrieve a numerator by ID from `result.numerator`.
    pub async fn get(&self, id: Id) -> Result<Numerator> {
        const METHOD: &str = "crm.documentgenerator.numerator.get";
        let response = self
            .v1(METHOD, Some(id))?
            .call_opts(METHOD, &json!({"id": id}), CallOptions::idempotent())
            .await?;
        single(&response, Shape::Wrapped, Some(id))
    }

    /// Create a numerator and return the saved record from `result.numerator`.
    pub async fn add(&self, fields: &NumeratorFields) -> Result<Numerator> {
        const METHOD: &str = "crm.documentgenerator.numerator.add";
        let client = self.v1(METHOD, None)?;
        fields.check()?;
        let fields = fields.values();
        for key in ["name", "template"] {
            if fields
                .get(key)
                .and_then(|s| s.as_str())
                .is_none_or(|s| s.trim().is_empty())
            {
                return Err(Error::Params(format!(
                    "expected a nonblank numerator {key}"
                )));
            }
        }
        let response = client.call(METHOD, &Write { id: None, fields }).await?;
        single(&response, Shape::Wrapped, None)
    }

    /// Update supplied fields. The saved record appears directly in `result`.
    pub async fn update(&self, id: Id, fields: &NumeratorFields) -> Result<Numerator> {
        const METHOD: &str = "crm.documentgenerator.numerator.update";
        let client = self.v1(METHOD, Some(id))?;
        fields.check()?;
        let response = client
            .call(
                METHOD,
                &Write {
                    id: Some(id),
                    fields: fields.view(),
                },
            )
            .await?;
        single(&response, Shape::Direct, Some(id))
    }

    /// Delete a numerator. Linked document templates retain its ID.
    pub async fn delete(&self, id: Id) -> Result<()> {
        const METHOD: &str = "crm.documentgenerator.numerator.delete";
        let response = self
            .v1(METHOD, Some(id))?
            .call(METHOD, &json!({"id":id}))
            .await?;
        if response.result.get().trim() != "null" {
            return Err(Error::Protocol("expected a null numerator delete result"));
        }
        Ok(())
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-numerators.md")]
struct NumeratorsGuide;

// Only the address endpoints share these result shapes and identity rules.
use serde::{de::DeserializeOwned, Serialize};
use serde_json::value::RawValue;

use crate::response::{object, raw_u64, Section};
use crate::typed::restv3;
use crate::{CallOptions, Client, Error, Id, Result};

pub(super) enum Reply {
    Item(Id),
    Items,
    Created,
    Status(Id),
    LeadItem(Id),
    LeadStatus(Id),
}

// An optional echo must identify this lead. A duplicate is not an unambiguous echo.
pub(super) fn check_lead(fields: &Section<'_>, lead_id: Id) -> Result<()> {
    for (key, expected) in [
        ("id", lead_id),
        ("leadId", lead_id),
        ("ownerId", lead_id),
        ("ownerTypeId", Id(1)),
    ] {
        if let Some(raw) = fields.get(key) {
            if raw.and_then(raw_u64) != Some(expected.get()) {
                return Err(Error::Protocol("conflicting lead address identity"));
            }
        }
    }
    Ok(())
}

impl Reply {
    pub(super) async fn request<T: DeserializeOwned>(
        self,
        client: &Client,
        method: &'static str,
        body: &impl Serialize,
    ) -> Result<T> {
        const INVALID: &str = "invalid address result or conflicting address identity";
        let (key, options) = match self {
            Self::Item(_) | Self::LeadItem(_) => ("item", CallOptions::idempotent()),
            Self::Items => ("items", CallOptions::idempotent()),
            Self::Created => ("id", CallOptions::default()),
            Self::Status(_) | Self::LeadStatus(_) => ("result", CallOptions::default()),
        };
        let raw: Box<RawValue> = restv3::call(client, method, body, options, INVALID).await?;
        let result = object(&raw, &mut None).ok_or(Error::Protocol(INVALID))?;
        // Allow unknown metadata, but never accept two different payload shapes.
        // A status alongside a read or a new ID must indicate success.
        if (key != "item" && result.contains_key("item"))
            || (key != "items" && result.contains_key("items"))
            || (key != "result"
                && result
                    .get("result")
                    .is_some_and(|v| v.is_none_or(|r| r.get() != "true")))
        {
            return Err(Error::Protocol(INVALID));
        }
        let id = result.get("id");
        match self {
            Self::LeadItem(lead) | Self::LeadStatus(lead) => check_lead(&result, lead)?,
            Self::Item(expected) | Self::Status(expected) => {
                if id.is_some_and(|v| v.and_then(raw_u64) != Some(expected.get())) {
                    return Err(Error::Protocol(INVALID));
                }
            }
            Self::Items if id.is_some() => return Err(Error::Protocol(INVALID)),
            Self::Created if id.copied().flatten().and_then(raw_u64).unwrap_or(0) == 0 => {
                return Err(Error::Protocol(INVALID));
            }
            _ => {}
        }
        let value = result
            .get(key)
            .copied()
            .flatten()
            .ok_or(Error::Protocol(INVALID))?;
        serde_json::from_str(value.get()).map_err(|_| Error::Protocol(INVALID))
    }
}

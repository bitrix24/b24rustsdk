//! REST v1 application and portal introspection. Use [Client::application]
//! with a webhook or an OAuth session.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::json;

use crate::{CallOptions, CallResult, Client, Error, Id, Result};

/// A flag sent as a JSON boolean, as `"Y"`/`"N"`, or as `1`/`0` in either a
/// number or a string. Any other value is an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Flag(pub bool);

impl<'de> Deserialize<'de> for Flag {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Bool(bool),
            Number(u64),
            Text(String),
        }
        match Raw::deserialize(d)? {
            Raw::Bool(value) => Ok(Self(value)),
            Raw::Number(1) => Ok(Self(true)),
            Raw::Number(0) => Ok(Self(false)),
            Raw::Text(text) if text == "Y" || text == "1" => Ok(Self(true)),
            Raw::Text(text) if text == "N" || text == "0" => Ok(Self(false)),
            _ => Err(serde::de::Error::custom("expected a boolean, Y, N, 1 or 0")),
        }
    }
}

/// A signed whole number of days. `app.info` reports a negative `DAYS` once
/// the subscription has expired. The portal may send it as a JSON number, as
/// a decimal string, or as a float with no fractional part such as `12.0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Days(pub i64);

impl Days {
    /// Return the number of days.
    pub fn get(self) -> i64 {
        self.0
    }
}

fn whole(value: f64) -> Option<i64> {
    // `i64::MAX as f64` rounds up to 2^63, so the upper bound is exclusive.
    let range = -(2f64.powi(63))..2f64.powi(63);
    (value.is_finite() && value.fract() == 0.0 && range.contains(&value)).then_some(value as i64)
}

impl<'de> Deserialize<'de> for Days {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct V;
        impl serde::de::Visitor<'_> for V {
            type Value = Days;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("a whole number of days, as a number or a string")
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<Days, E> {
                Ok(Days(v))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<Days, E> {
                i64::try_from(v)
                    .map(Days)
                    .map_err(|_| E::custom("days out of range"))
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<Days, E> {
                whole(v)
                    .map(Days)
                    .ok_or_else(|| E::custom("expected a whole number of days"))
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<Days, E> {
                let v = v.trim();
                v.parse::<i64>()
                    .ok()
                    .or_else(|| v.parse::<f64>().ok().and_then(whole))
                    .map(Days)
                    .ok_or_else(|| E::custom("expected a whole number of days"))
            }
        }
        d.deserialize_any(V)
    }
}

record! {
    /// The `app.info` result. An application gets its ID, code, version and
    /// status. A webhook gets `SCOPE` and `LICENSE` only.
    AppInfo, false, {
        id: Id => "ID",
        code: String => "CODE",
        version: Id => "VERSION",
        status: String => "STATUS",
        installed: Flag => "INSTALLED",
        payment_expired: Flag => "PAYMENT_EXPIRED",
        days: Days => "DAYS",
        language_id: String => "LANGUAGE_ID",
        license: String => "LICENSE",
        license_type: String => "LICENSE_TYPE",
        license_family: String => "LICENSE_FAMILY",
        scope: Vec<String> => "SCOPE",
    }
}

/// The `method.get` result for one REST method name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct MethodInfo {
    /// `isExisting`: the portal knows the method.
    pub exists: bool,
    /// `isAvailable`: the current authorization may call it.
    pub available: bool,
}

/// REST v1 application and portal introspection. Obtain with [Client::application].
pub struct Application<'a>(&'a Client);

impl Client {
    /// Borrow this client for `app.info`, `scope`, `method.get` and `feature.get`.
    pub fn application(&self) -> Application<'_> {
        Application(self)
    }
}

fn check_name(method: &str, value: &str) -> Result<()> {
    if value.trim().is_empty() {
        return Err(Error::Params(format!("{method} requires a non-empty name")));
    }
    Ok(())
}

impl Application<'_> {
    async fn read(&self, method: &'static str, params: &impl Serialize) -> Result<CallResult> {
        self.0
            .call_opts(method, params, CallOptions::idempotent())
            .await
    }

    fn v1(&self, method: &'static str) -> Result<()> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        Ok(())
    }

    /// Read the application or webhook with `app.info`.
    pub async fn info(&self) -> Result<AppInfo> {
        self.v1("app.info")?;
        self.read("app.info", &()).await?.decode()
    }

    /// List scope codes with `scope`. With `full`, list every scope of the portal
    /// instead of those granted to the current authorization.
    pub async fn scopes(&self, full: bool) -> Result<Vec<String>> {
        self.v1("scope")?;
        let params = if full {
            json!({"full": true})
        } else {
            json!({})
        };
        self.read("scope", &params).await?.decode()
    }

    /// Check with `method.get` whether a REST method exists and is callable.
    pub async fn method(&self, name: &str) -> Result<MethodInfo> {
        #[derive(Deserialize)]
        struct Raw {
            #[serde(rename = "isExisting")]
            exists: Option<bool>,
            #[serde(rename = "isAvailable")]
            available: Option<bool>,
        }

        self.v1("method.get")?;
        check_name("method.get", name)?;
        let response = self.read("method.get", &json!({"name": name})).await?;
        if !response.result.get().trim_start().starts_with('{') {
            return Err(Error::Protocol("expected a method.get result object"));
        }
        let raw: Raw = response
            .decode()
            .map_err(|_| Error::Protocol("invalid method.get result"))?;
        match (raw.exists, raw.available) {
            (Some(false), Some(true)) => Err(Error::Protocol("unknown method marked available")),
            (Some(exists), Some(available)) => Ok(MethodInfo { exists, available }),
            _ => Err(Error::Protocol("missing method.get flags")),
        }
    }

    /// Check with `feature.get` whether the portal's plan includes a feature code.
    pub async fn feature(&self, code: &str) -> Result<bool> {
        #[derive(Deserialize)]
        struct Raw {
            value: Option<String>,
        }

        self.v1("feature.get")?;
        check_name("feature.get", code)?;
        let response = self.read("feature.get", &json!({"CODE": code})).await?;
        if !response.result.get().trim_start().starts_with('{') {
            return Err(Error::Protocol("expected a feature.get result object"));
        }
        let raw: Raw = response
            .decode()
            .map_err(|_| Error::Protocol("invalid feature.get result"))?;
        match raw.value.as_deref() {
            Some("Y") => Ok(true),
            Some("N") => Ok(false),
            _ => Err(Error::Protocol("expected feature.get value Y or N")),
        }
    }
}

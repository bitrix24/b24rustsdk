use super::{
    parse::scalar, AppAuth, AppError, AppEvent, AppRequest, EventKind, Result, MAX_BODY_BYTES,
};
use crate::{codes, oauth::Region, Id};
use serde::Deserialize;
use std::{fmt, time::Duration};
use subtle::ConstantTimeEq;

/// Trusted record loaded by the application using (client_id, member_id).
/// Load only active installations. Persist the token in protected storage.
/// A default value completes a literal; [Verifier] rejects an empty record.
#[derive(Clone, Default)]
pub struct Installation {
    /// Configured application ID.
    pub client_id: String,
    /// Confirmed portal identifier.
    pub member_id: String,
    /// Confirmed portal host, including a port if present.
    pub domain: String,
    /// Confirmed REST endpoint.
    pub client_endpoint: String,
    /// Event token saved at installation or after a verified update.
    pub application_token: String,
}

/// Identity reported by the authorization service for the access token.
#[non_exhaustive]
pub struct AppInfo {
    /// Region that recognized the token.
    pub region: Region,
    /// Confirmed application identifier.
    pub client_id: String,
    /// Confirmed installation identifier within this application.
    pub member_id: String,
    /// Portal host reported directly or inferred from the confirmed endpoint.
    pub domain: String,
    /// Confirmed REST endpoint, possibly absent for a page.
    pub client_endpoint: String,
    /// Authorized user, when reported.
    pub user_id: Option<Id>,
    /// Granted scopes.
    pub scope: String,
    /// Installation status.
    pub status: String,
    /// Whether the service reported that installation has finished.
    pub installed: bool,
}

/// A callback whose identity was checked by [Verifier]. Arbitrary payload
/// fields and optional credentials are still supplied by the sender.
pub struct Verified<T> {
    value: T,
    info: Option<AppInfo>,
}

impl<T> fmt::Debug for Verified<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Verified([redacted])")
    }
}

impl<T> Verified<T> {
    /// Read the original callback without changing its verified identity.
    pub fn get(&self) -> &T {
        &self.value
    }

    /// Present for pages, installations and updates. Ordinary events and
    /// uninstallations authenticate only through the saved event token.
    pub fn info(&self) -> Option<&AppInfo> {
        self.info.as_ref()
    }
}

impl Verified<AppEvent> {
    /// New record to save for installation, reinstallation or update only.
    /// The application must commit changes atomically against the version it
    /// loaded before verification. This method never writes to storage.
    pub fn replacement(&self) -> Option<Installation> {
        let info = self.info()?;
        Some(Installation {
            client_id: info.client_id.clone(),
            member_id: info.member_id.clone(),
            domain: info.domain.clone(),
            client_endpoint: info.client_endpoint.clone(),
            application_token: self.value.auth.application_token.clone(),
        })
    }
}

/// Checks one application's callbacks. No client secret is needed.
pub struct Verifier {
    client_id: String,
    http: reqwest::Client,
    origins: [String; 2],
}

impl Verifier {
    /// Use the expected client ID from trusted application configuration.
    pub fn new(client_id: impl Into<String>) -> Result<Self> {
        let client_id = client_id.into();
        if client_id.trim().is_empty() {
            return Err(AppError::Invalid("configured client_id"));
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| AppError::Unavailable)?;
        Ok(Self {
            client_id,
            http,
            origins: [Region::Ru.origin().into(), Region::Global.origin().into()],
        })
    }

    /// Verify the page identity through app.info. Page claims alone cannot
    /// replace the saved event token.
    pub async fn verify_page(&self, page: AppRequest) -> Result<Verified<AppRequest>> {
        let info = self.check_access(&page.auth).await?;
        Ok(Verified {
            value: page,
            info: Some(info),
        })
    }

    /// Check an event against the current installation. Only ONAPPINSTALL
    /// may omit the saved record. ONAPPUPDATE requires a fresh access context,
    /// because the incoming event token may already have rotated.
    pub async fn verify_event(
        &self,
        event: AppEvent,
        saved: Option<&Installation>,
    ) -> Result<Verified<AppEvent>> {
        event.validate_name()?;
        let auth = &event.auth;
        let kind = event.kind();
        if auth.application_token.trim().is_empty() {
            return Err(AppError::Invalid("application_token"));
        }
        if let Some(current) = saved {
            if current.client_id != self.client_id
                || current.member_id != auth.member_id
                || auth.member_id.trim().is_empty()
            {
                return Err(AppError::Mismatch("installation"));
            }
            if !auth.domain.is_empty() && !auth.domain.eq_ignore_ascii_case(&current.domain) {
                return Err(AppError::Mismatch("domain"));
            }
            if !auth.client_endpoint.is_empty()
                && !same_endpoint(&auth.client_endpoint, &current.client_endpoint)
            {
                return Err(AppError::Mismatch("client_endpoint"));
            }
        } else if kind != EventKind::Install {
            return Err(AppError::NoInstallation);
        }
        let info = match kind {
            EventKind::Install | EventKind::Update => {
                if auth.client_endpoint.is_empty() {
                    return Err(AppError::Invalid("client_endpoint"));
                }
                Some(self.check_access(auth).await?)
            }
            EventKind::Uninstall | EventKind::Other => {
                if !auth.client_id.is_empty() && auth.client_id != self.client_id {
                    return Err(AppError::Mismatch("client_id"));
                }
                let token = &saved.ok_or(AppError::NoInstallation)?.application_token;
                if token.trim().is_empty()
                    || !bool::from(token.as_bytes().ct_eq(auth.application_token.as_bytes()))
                {
                    return Err(AppError::Mismatch("application_token"));
                }
                None
            }
        };
        Ok(Verified { value: event, info })
    }

    async fn check_access(&self, auth: &AppAuth) -> Result<AppInfo> {
        if auth.access_token.trim().is_empty()
            || auth.member_id.trim().is_empty()
            || !valid_domain(&auth.domain)
        {
            return Err(AppError::Invalid("access context"));
        }
        if !auth.client_id.is_empty() && auth.client_id != self.client_id {
            return Err(AppError::Mismatch("client_id"));
        }
        if !auth.client_endpoint.is_empty() {
            let (host, _) =
                endpoint(&auth.client_endpoint).ok_or(AppError::Invalid("client_endpoint"))?;
            if !host.eq_ignore_ascii_case(&auth.domain) {
                return Err(AppError::Mismatch("client_endpoint"));
            }
        }

        let regions = if same_endpoint(
            &auth.server_endpoint,
            &format!("{}/rest/", Region::Global.origin()),
        ) {
            [Region::Global, Region::Ru]
        } else {
            [Region::Ru, Region::Global]
        };
        let info = match self.app_info(regions[0], &auth.access_token).await {
            Err(AppError::UnknownToken) => self.app_info(regions[1], &auth.access_token).await?,
            result => result?,
        };
        if info.client_id != self.client_id {
            return Err(AppError::Mismatch("client_id"));
        }
        if info.member_id != auth.member_id {
            return Err(AppError::Mismatch("member_id"));
        }
        if !info.domain.eq_ignore_ascii_case(&auth.domain) {
            return Err(AppError::Mismatch("domain"));
        }
        if !auth.client_endpoint.is_empty()
            && !same_endpoint(&auth.client_endpoint, &info.client_endpoint)
        {
            return Err(AppError::Mismatch("client_endpoint"));
        }
        if auth.user_id.is_some() && auth.user_id != info.user_id {
            return Err(AppError::Mismatch("user_id"));
        }
        Ok(info)
    }

    async fn app_info(&self, region: Region, token: &str) -> Result<AppInfo> {
        let origin = match region {
            Region::Ru => &self.origins[0],
            Region::Global => &self.origins[1],
        };
        let mut response = self
            .http
            .post(format!("{origin}/rest/app.info"))
            .form(&[("auth", token)])
            .send()
            .await
            .map_err(|_| AppError::Unavailable)?;
        let status = response.status().as_u16();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| AppError::Unavailable)? {
            if chunk.len() > MAX_BODY_BYTES - bytes.len() {
                return Err(AppError::InvalidInfo);
            }
            bytes.extend_from_slice(&chunk);
        }
        let envelope = crate::response::decode("app.info", status, &bytes, None).map_err(
            |error| match error {
                crate::Error::Api(api)
                    if matches!(status, 200 | 400 | 401)
                        && (api.code.eq_ignore_ascii_case(codes::NO_AUTH_FOUND)
                            || api.code.eq_ignore_ascii_case(codes::INVALID_TOKEN)) =>
                {
                    AppError::UnknownToken
                }
                crate::Error::Api(api) if api.code.eq_ignore_ascii_case(codes::EXPIRED_TOKEN) => {
                    AppError::ExpiredToken
                }
                crate::Error::Api(_) => AppError::Rejected(status),
                _ => AppError::InvalidInfo,
            },
        )?;
        let info: InfoResponse =
            serde_json::from_str(envelope.result.get()).map_err(|_| AppError::InvalidInfo)?;
        info.confirm(region)
    }
}

#[derive(Deserialize)]
struct InfoResponse {
    #[serde(deserialize_with = "scalar")]
    client_id: String,
    user_id: Option<Id>,
    #[serde(default)]
    scope: String,
    install: InstallResponse,
}

#[derive(Deserialize)]
struct InstallResponse {
    #[serde(deserialize_with = "scalar")]
    member_id: String,
    #[serde(default)]
    domain: String,
    #[serde(default)]
    client_endpoint: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    installed: serde_json::Value,
}

impl InfoResponse {
    fn confirm(self, region: Region) -> Result<AppInfo> {
        let install = self.install;
        let mut domain = install.domain;
        if !install.client_endpoint.is_empty() {
            let (host, _) = endpoint(&install.client_endpoint).ok_or(AppError::InvalidInfo)?;
            if domain.is_empty() {
                domain = host.to_owned();
            } else if !host.eq_ignore_ascii_case(&domain) {
                return Err(AppError::InvalidInfo);
            }
        }
        if !valid_domain(&domain) || self.user_id == Some(Id(0)) {
            return Err(AppError::InvalidInfo);
        }
        let installed = match install.installed {
            serde_json::Value::String(s) => {
                matches!(s.to_ascii_lowercase().as_str(), "true" | "y" | "1")
            }
            serde_json::Value::Bool(b) => b,
            other => other.as_u64() == Some(1),
        };
        Ok(AppInfo {
            region,
            client_id: self.client_id,
            member_id: install.member_id,
            user_id: self.user_id,
            domain,
            client_endpoint: install.client_endpoint,
            scope: self.scope,
            status: install.status,
            installed,
        })
    }
}

pub(super) fn valid_domain(domain: &str) -> bool {
    let host = match domain.split_once(':') {
        Some((host, port))
            if port.bytes().all(|b| b.is_ascii_digit())
                && port.parse::<u16>().is_ok_and(|n| n != 0) =>
        {
            host
        }
        Some(_) => return false,
        None => domain,
    };
    host.len() <= 253
        && host.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || c == b'-')
        })
}

// Compare the declared authority including explicit ports. Check the original
// path before URL normalization can change it.
fn endpoint(raw: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = raw.split_once("://")?;
    let (host, path) = rest.split_once('/')?;
    let path = path.strip_suffix('/').unwrap_or(path);
    if !scheme.eq_ignore_ascii_case("https")
        || !valid_domain(host)
        || !path.split('/').all(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
        })
    {
        return None;
    }
    crate::endpoint::Endpoint::parse(raw, false, true).ok()?;
    Some((host, path))
}

fn same_endpoint(a: &str, b: &str) -> bool {
    match (endpoint(a), endpoint(b)) {
        (Some((a, ap)), Some((b, bp))) => a.eq_ignore_ascii_case(b) && ap == bp,
        _ => false,
    }
}

#[cfg(test)]
mod tests;

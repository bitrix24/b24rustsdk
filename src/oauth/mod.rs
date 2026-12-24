//! Server-side OAuth for REST v1. Keep one session per independent grant.
//! Storage and cross-process serialization belong to the application.
mod session;

/// A shared OAuth grant. Clones coordinate refreshes and persist each new pair together.
pub use session::Session;
/// A version conflict or a temporary failure of the application's token store.
pub use session::StoreError;
/// Asynchronous result of loading or saving one grant through [`TokenStore`].
pub use session::StoreFuture;
pub use session::TokenStore;

use crate::{endpoint::Endpoint, Id};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use std::{fmt, time::Duration};
use url::Url;

/// Select the authorization service from trusted application configuration.
#[derive(Clone, Copy, Debug)]
#[non_exhaustive]
pub enum Region {
    /// Russian authorization service.
    Ru,
    /// Global authorization service.
    Global,
}
impl Region {
    pub(crate) fn origin(self) -> &'static str {
        match self {
            Self::Ru => "https://oauth.bitrix24.tech",
            Self::Global => "https://oauth.bitrix.info",
        }
    }
}

/// Failure to exchange, validate or persist an OAuth grant.
///
/// Errors omit request URLs, credentials and response bodies.
#[derive(Debug, Clone, Copy, thiserror::Error, PartialEq, Eq)]
#[non_exhaustive]
pub enum OAuthError {
    /// Invalid input, malformed response or invalid token pair.
    #[error("invalid OAuth input or token response")]
    Invalid,
    /// The authorization service rejected the grant.
    #[error("authorization server rejected the grant")]
    Rejected,
    /// The outcome of the exchange could not be determined.
    #[error("authorization response unavailable, check session before retrying")]
    Unavailable,
    /// The token store could not load or save the pair.
    #[error("token pair not persisted")]
    Storage,
    /// The refreshed pair belongs to a different portal or user.
    #[error("OAuth identity changed")]
    Identity,
    /// A concurrent store update could not be reconciled.
    #[error("concurrent grant update requires reloading the session")]
    Conflict,
}

/// An OAuth token pair and its portal and user identity.
/// Serialize only into trusted storage. Debug output is redacted.
/// A default value completes a literal; a session rejects empty tokens.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct TokenSet {
    /// Access token for REST requests.
    pub access_token: String,
    /// Refresh token to exchange for the next pair.
    pub refresh_token: String,
    /// Portal REST endpoint for this grant.
    pub client_endpoint: String,
    /// Portal identifier supplied by the authorization service.
    pub member_id: String,
    /// Identifier of the authorized user.
    pub user_id: Id,
    /// Lifetime of the access token in seconds, when supplied.
    #[serde(default)]
    pub expires_in: Option<u64>,
    /// Access token expiration as a Unix timestamp, when supplied.
    #[serde(default)]
    pub expires: Option<u64>,
    /// Granted scopes as returned by the service, or an empty string if omitted.
    #[serde(default)]
    pub scope: String,
}
impl fmt::Debug for TokenSet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TokenSet([redacted])")
    }
}
impl TokenSet {
    fn from_response(bytes: &[u8], local: bool) -> Result<Self, OAuthError> {
        // A JSON map decoded into Value would lose duplicate keys, and Serde
        // can decode a positional array into a struct. Check the wire object first.
        let raw: &RawValue = serde_json::from_slice(bytes).map_err(|_| OAuthError::Invalid)?;
        let mut issue = None;
        let fields = crate::response::object(raw, &mut issue).ok_or(OAuthError::Invalid)?;
        if issue.is_some() {
            return Err(OAuthError::Invalid);
        }
        if fields.contains_key("error") {
            return Err(OAuthError::Rejected);
        }
        let pair: Self = serde_json::from_str(raw.get()).map_err(|_| OAuthError::Invalid)?;
        pair.validate(local)?;
        Ok(pair)
    }

    fn validate(&self, local: bool) -> Result<(), OAuthError> {
        if self.access_token.trim().is_empty()
            || self.refresh_token.trim().is_empty()
            || self.member_id.trim().is_empty()
            || self.user_id.0 == 0
        {
            return Err(OAuthError::Invalid);
        }
        Endpoint::parse(&self.client_endpoint, local, true).map_err(|_| OAuthError::Invalid)?;
        Ok(())
    }
}

/// OAuth client for authorization and token exchange.
/// Client credentials are used exclusively at the selected OAuth service.
pub struct Client {
    id: String,
    secret: String,
    service: String,
    http: reqwest::Client,
    local: bool,
}
impl Client {
    /// Configure the service region and application credentials.
    pub fn new(
        region: Region,
        id: impl Into<String>,
        secret: impl Into<String>,
    ) -> Result<Self, OAuthError> {
        let id = id.into();
        let secret = secret.into();
        if id.trim().is_empty() || secret.trim().is_empty() {
            return Err(OAuthError::Invalid);
        }
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(30))
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .map_err(|_| OAuthError::Unavailable)?;
        Ok(Self {
            id,
            secret,
            http,
            service: format!("{}/oauth/token/", region.origin()),
            local: false,
        })
    }

    /// Build the login URL for a trusted portal origin. The application must
    /// compare the returned state with the one-time value before exchange.
    pub fn authorize_url(
        &self,
        portal: &str,
        state: &str,
        redirect_uri: Option<&str>,
    ) -> Result<Url, OAuthError> {
        let mut url = Url::parse(portal).map_err(|_| OAuthError::Invalid)?;
        if state.trim().is_empty()
            || url.scheme() != "https"
            || url.path() != "/"
            || url.query().is_some()
            || url.fragment().is_some()
            || url.password().is_some()
            || !url.username().is_empty()
        {
            return Err(OAuthError::Invalid);
        }
        url.set_path("/oauth/authorize/");
        url.query_pairs_mut()
            .append_pair("client_id", &self.id)
            .append_pair("state", state);
        if let Some(uri) = redirect_uri {
            url.query_pairs_mut().append_pair("redirect_uri", uri);
        }
        Ok(url)
    }

    /// Exchange a one-time authorization code for a validated token pair.
    pub async fn exchange_code(&self, code: &str) -> Result<TokenSet, OAuthError> {
        self.grant("authorization_code", "code", code).await
    }

    /// Exchange a refresh token for a validated pair without persisting it.
    /// Use [`Session`] to coordinate rotation and storage.
    pub async fn refresh_token(&self, refresh_token: &str) -> Result<TokenSet, OAuthError> {
        self.grant("refresh_token", "refresh_token", refresh_token)
            .await
    }
    async fn grant(&self, kind: &str, key: &str, value: &str) -> Result<TokenSet, OAuthError> {
        if value.trim().is_empty() {
            return Err(OAuthError::Invalid);
        }
        let mut url = Url::parse(&self.service).map_err(|_| OAuthError::Invalid)?;
        url.query_pairs_mut()
            .append_pair("grant_type", kind)
            .append_pair("client_id", &self.id)
            .append_pair("client_secret", &self.secret)
            .append_pair(key, value);
        let mut response = self
            .http
            .get(url)
            .send()
            .await
            .map_err(|_| OAuthError::Unavailable)?;
        if !response.status().is_success() {
            return Err(if response.status().is_client_error() {
                OAuthError::Rejected
            } else {
                OAuthError::Unavailable
            });
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|_| OAuthError::Unavailable)?
        {
            if bytes.len() + chunk.len() > 1024 * 1024 {
                return Err(OAuthError::Invalid);
            }
            bytes.extend_from_slice(&chunk);
        }
        TokenSet::from_response(&bytes, self.local)
    }
}

#[cfg(test)]
mod tests;

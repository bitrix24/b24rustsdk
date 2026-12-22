use crate::{Error, Result};
use url::{Host, Url};

#[derive(PartialEq, Eq)]
pub(crate) struct Endpoint {
    base: Url,
    pub(crate) v3: bool,
}

impl Endpoint {
    pub(crate) fn parse(raw: &str, loopback: bool, oauth: bool) -> Result<Self> {
        let mut base = Url::parse(raw.trim()).map_err(|_| Error::Url("malformed URL".into()))?;
        let local = loopback
            && base.scheme() == "http"
            && match base.host() {
                Some(Host::Ipv4(addr)) => addr.is_loopback(),
                Some(Host::Ipv6(addr)) => addr.is_loopback(),
                _ => false,
            };
        if (base.scheme() != "https" && !local)
            || base.host().is_none()
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return Err(Error::Url(
                "expected HTTPS without credentials, query or fragment".into(),
            ));
        }
        let path = base.path().trim_end_matches('/');
        let segments = path.split('/').collect::<Vec<_>>();
        let v3 = match segments.as_slice() {
            [.., "rest"] if oauth => false,
            [.., "rest", "api"] if oauth => return Err(Error::V3Unsupported("OAuth")),
            [.., "rest", user, token] if !oauth && valid_hook(user, token) => false,
            [.., "rest", "api", user, token] if !oauth && valid_hook(user, token) => true,
            _ => return Err(Error::Url("invalid Bitrix24 REST endpoint".into())),
        };
        base.set_path(&format!("{path}/"));
        Ok(Self { base, v3 })
    }

    /// Only called on a freshly validated OAuth v1 endpoint.
    #[cfg(feature = "oauth")]
    pub(crate) fn use_oauth_v3(&mut self) -> Result<()> {
        self.base
            .path_segments_mut()
            .map_err(|_| Error::Url("invalid base".into()))?
            .pop_if_empty()
            .push("api")
            .push("");
        self.v3 = true;
        Ok(())
    }

    pub(crate) fn host(&self) -> Option<&str> {
        self.base.host_str()
    }

    /// The REST v3 batch route. [Self::method] refuses `batch` so that a plain
    /// call cannot send it with an object body.
    pub(crate) fn batch_v3(&self) -> Result<Url> {
        if !self.v3 {
            return Err(Error::V1Unsupported("call_batch_v3"));
        }
        let mut url = self.base.clone();
        url.path_segments_mut()
            .map_err(|_| Error::Url("invalid base".into()))?
            .pop_if_empty()
            .push("batch");
        Ok(url)
    }

    pub(crate) fn method(&self, method: &str) -> Result<Url> {
        let name = if self.v3 {
            method
        } else {
            method.strip_suffix(".json").unwrap_or(method)
        };
        validate_method(name)?;
        if self.v3 && name.eq_ignore_ascii_case("batch") {
            return Err(Error::V3Unsupported("batch"));
        }
        let mut url = self.base.clone();
        let mut parts = url
            .path_segments_mut()
            .map_err(|_| Error::Url("invalid base".into()))?;
        parts.pop_if_empty();
        if self.v3 {
            parts.push(name);
        } else {
            parts.push(&format!("{name}.json"));
        }
        drop(parts);
        Ok(url)
    }
}

fn valid_hook(user: &str, token: &str) -> bool {
    user.parse::<u64>().is_ok_and(|id| id > 0) && !token.is_empty()
}

pub(crate) fn validate_method(method: &str) -> Result<()> {
    if method.ends_with(".json")
        || method.split('.').any(|part| {
            part.is_empty()
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
        })
    {
        return Err(Error::Params("invalid REST method name".into()));
    }
    Ok(())
}

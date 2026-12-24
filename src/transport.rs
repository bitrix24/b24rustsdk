use crate::{request::Body, response, CallResult, Client, Error, Result};
use reqwest::header::{HeaderValue, CONTENT_TYPE};
use url::Url;

const JSON: HeaderValue = HeaderValue::from_static("application/json");

// A method-level failure inside a successful response must bypass the
// gateway retry policy, even when the method reports a limiter code.
pub(crate) enum Reply {
    Success(CallResult),
    MethodError(Box<crate::ApiError>),
}

impl Client {
    /// Build a byte-body request that no OAuth session rewrites, so every
    /// attempt can send a clone sharing the body instead of copying it.
    /// Hands the body back if the request cannot be built, so that the
    /// regular path reports the error on each attempt as before.
    pub(crate) fn fixed_request(&self, url: &Url, body: Body) -> Result<reqwest::Request, Body> {
        #[cfg(feature = "multipart")]
        if matches!(body, Body::Form(_)) {
            return Err(body);
        }
        let probe = self.inner.http.post(url.clone()).header(CONTENT_TYPE, JSON);
        match (body, probe.build()) {
            (Body::Json(bytes) | Body::BatchV3(bytes), Ok(mut request)) => {
                *request.body_mut() = Some(bytes.into());
                Ok(request)
            }
            (body, _) => Err(body),
        }
    }

    /// Build the request without sending it. Errors here prove nothing was sent.
    /// On the `last` attempt an owned payload moves into the request instead
    /// of being copied; the body must not be sent again after that.
    /// `checked` keeps the OAuth check of a JSON body, which never changes
    /// between attempts, so that only the first attempt scans it.
    pub(crate) fn prepare_request(
        &self,
        url: Url,
        body: &mut Body,
        last: bool,
        access: Option<&str>,
        checked: &mut Option<bool>,
    ) -> Result<reqwest::RequestBuilder> {
        let request = self.inner.http.post(url);
        Ok(match body {
            Body::Json(bytes) => {
                let bytes = match access {
                    Some(token) => {
                        let has_fields = match *checked {
                            Some(has_fields) => has_fields,
                            None => *checked.insert(crate::request::validate_oauth_json(bytes)?),
                        };
                        crate::request::authorized(bytes, token, has_fields)?
                    }
                    None if last => std::mem::take(bytes),
                    None => bytes.clone(),
                };
                request.header(CONTENT_TYPE, JSON).body(bytes)
            }
            Body::BatchV3(bytes) => {
                let bytes = if last {
                    std::mem::take(bytes)
                } else {
                    bytes.clone()
                };
                let request = request.header(CONTENT_TYPE, JSON).body(bytes);
                match access {
                    Some(token) => {
                        let mut value =
                            reqwest::header::HeaderValue::try_from(format!("Bearer {token}"))
                                .map_err(|_| Error::Params("invalid access token".into()))?;
                        value.set_sensitive(true);
                        request.header(reqwest::header::AUTHORIZATION, value)
                    }
                    None => request,
                }
            }
            #[cfg(feature = "multipart")]
            Body::Form(upload) => {
                let mut form = if last {
                    std::mem::take(upload).into_form()
                } else {
                    upload.form()
                };
                if let Some(token) = access {
                    form = form.text("auth", token.to_owned());
                }
                request.multipart(form)
            }
        })
    }

    pub(crate) async fn send_once(
        &self,
        method: &str,
        request: reqwest::Result<reqwest::Request>,
    ) -> Result<Reply> {
        let transport = |source: reqwest::Error| Error::Transport {
            method: method.to_owned(),
            source: crate::TransportError::new(source),
        };
        // Same as RequestBuilder::send: a build error surfaces as a send error.
        let request = request.map_err(transport)?;
        let resp = self.inner.http.execute(request).await.map_err(transport)?;
        let status = resp.status().as_u16();
        let retry_after = resp
            .headers()
            .get(reqwest::header::RETRY_AFTER)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok());
        let bytes = resp.bytes().await.map_err(transport)?;
        let result = response::decode(method, status, &bytes, retry_after)?;
        if status == 200 && !self.is_v3() {
            if let Some(mut api) = response::biconnector_error(method, &result.result) {
                api.http_status = status;
                api.retry_after = retry_after;
                api.raw_body = String::from_utf8_lossy(&bytes).into_owned();
                return Ok(Reply::MethodError(Box::new(api)));
            }
        }
        Ok(Reply::Success(result))
    }
}

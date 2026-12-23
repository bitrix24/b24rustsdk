use crate::{request::Body, transport::Reply, CallResult, Client, Error, Result};
use std::time::Duration;
use tokio::time::{timeout_at, Instant};
use url::Url;

fn call_timeout(method: &str, attempts: u32) -> Error {
    Error::CallTimeout {
        method: method.to_owned(),
        attempts,
    }
}

// timeout_at polls its inner future first. Check the clock before accepting
// a ready value, including errors that could otherwise trigger a retry.
fn check_ready<T>(deadline: Option<Instant>, method: &str, attempts: u32, value: T) -> Result<T> {
    if deadline.is_some_and(|at| Instant::now() >= at) {
        return Err(call_timeout(method, attempts));
    }
    Ok(value)
}

#[cfg(feature = "oauth")]
fn is_expired(error: &Error) -> bool {
    error
        .api()
        .is_some_and(|api| api.http_status == 401 && api.code == crate::codes::EXPIRED_TOKEN)
}

impl Client {
    pub(crate) async fn send_with_retry(
        &self,
        method: &str,
        body: Vec<u8>,
        idempotent: bool,
    ) -> Result<CallResult> {
        self.execute(method, Body::Json(body), idempotent).await
    }

    pub(crate) async fn execute(
        &self,
        method: &str,
        body: Body,
        idempotent: bool,
    ) -> Result<CallResult> {
        self.execute_counted(method, body, idempotent, &mut 0)
            .await?
            .validate_metadata()
    }

    pub(crate) async fn execute_counted(
        &self,
        method: &str,
        body: Body,
        idempotent: bool,
        attempts: &mut u32,
    ) -> Result<CallResult> {
        let url = match body {
            Body::BatchV3(_) => self.inner.endpoint.batch_v3()?,
            _ => self.inner.endpoint.method(method)?,
        };
        if self.call_timeout == Some(Duration::ZERO) {
            // Normally authorized() checks the JSON when preparing the send.
            #[cfg(feature = "oauth")]
            if let (Some(_), Body::Json(bytes)) = (&self.inner.session, &body) {
                crate::request::validate_oauth_json(bytes)?;
            }
            return Err(call_timeout(method, *attempts));
        }
        let deadline = self
            .call_timeout
            .and_then(|t| Instant::now().checked_add(t));
        // Keep the counter outside the timed future so a cancelled batch chunk
        // still knows whether any REST attempt started.
        let run = self.run_attempts(method, url, body, idempotent, attempts, deadline);
        match deadline {
            None => run.await,
            Some(at) => timeout_at(at, run)
                .await
                .unwrap_or_else(|_| Err(call_timeout(method, *attempts))),
        }
    }

    async fn run_attempts(
        &self,
        method: &str,
        url: Url,
        body: Body,
        idempotent: bool,
        attempts: &mut u32,
        deadline: Option<Instant>,
    ) -> Result<CallResult> {
        let check_deadline = |attempts| check_ready(deadline, method, attempts, ());
        let policy = &self.inner.retry;
        // A REST v3 batch is never replayed: the portal may check limits and
        // tokens per command, after earlier commands have already written.
        let once = matches!(body, Body::BatchV3(_));
        let mut remaining = if once { 1 } else { policy.max_attempts.max(1) };
        let mut delay = policy.base_delay.min(policy.max_delay);
        #[cfg(feature = "oauth")]
        let mut refreshed = false;
        #[cfg(feature = "oauth")]
        let fixed = self.inner.session.is_none();
        #[cfg(not(feature = "oauth"))]
        let fixed = true;
        let (mut template, mut body) = if fixed {
            match self.fixed_request(&url, body) {
                Ok(request) => (Some(request), None),
                Err(body) => (None, Some(body)),
            }
        } else {
            (None, Some(body))
        };
        let mut checked = None;
        loop {
            remaining -= 1;
            #[cfg(feature = "oauth")]
            let snapshot = match &self.inner.session {
                Some(session) => Some(session.snapshot().await),
                None => None,
            };
            check_deadline(*attempts)?;
            #[cfg(feature = "oauth")]
            let snapshot = snapshot.transpose()?;
            #[cfg(feature = "oauth")]
            let access = snapshot.as_ref().map(|(_, token)| &**token);
            #[cfg(not(feature = "oauth"))]
            let access = None;
            // A request that cannot be built was never sent: do not count it.
            let request = match (template.take(), &mut body) {
                (Some(request), _) => {
                    if remaining > 0 {
                        // A byte body always clones: it only bumps a refcount.
                        template = request.try_clone();
                    }
                    Ok(request)
                }
                (None, Some(body)) => self
                    .prepare_request(url.clone(), body, remaining == 0, access, &mut checked)?
                    .build(),
                (None, None) => return Err(Error::Protocol("request body cannot be replayed")),
            };
            *attempts += 1;
            let response = self.send_once(method, request).await;
            let mut error = match check_ready(deadline, method, *attempts, response)? {
                Ok(Reply::Success(result)) => return Ok(result),
                Ok(Reply::MethodError(mut api)) => {
                    api.method = method.to_owned();
                    api.attempt = *attempts;
                    return Err(Error::Api(api));
                }
                Err(error) => error,
            };
            if let Error::Api(api) = &mut error {
                api.method = method.to_owned();
                api.attempt = *attempts;
            }
            if remaining == 0 {
                // Rotate the token so that the caller's next call can succeed,
                // but return the original error without resending.
                #[cfg(feature = "oauth")]
                if once && is_expired(&error) {
                    if let (Some(session), Some((generation, _))) = (&self.inner.session, snapshot)
                    {
                        if check_deadline(*attempts).is_ok() {
                            let _ = session.refresh(generation).await;
                        }
                    }
                }
                return Err(error);
            }
            let minimum = error
                .api()
                .and_then(|a| a.retry_after)
                .map(Duration::from_secs)
                .unwrap_or_default();
            if minimum > policy.max_delay {
                return Err(error);
            }
            #[cfg(feature = "oauth")]
            if !refreshed && is_expired(&error) {
                if let (Some(session), Some((generation, _))) = (&self.inner.session, snapshot) {
                    refreshed = true;
                    if !minimum.is_zero() {
                        tokio::time::sleep(minimum).await;
                    }
                    check_deadline(*attempts)?;
                    let result = session.refresh(generation).await;
                    check_deadline(*attempts)?;
                    result?;
                    continue;
                }
            }
            if !error.retryable(idempotent) {
                return Err(error);
            }
            tokio::time::sleep(delay.max(minimum)).await;
            delay = delay.saturating_mul(2).min(policy.max_delay);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn expired_deadline_wins_over_ready_success_and_error() {
        let past = Instant::now() - Duration::from_secs(1);
        for response in [Ok(()), Err(Error::Protocol("late response"))] {
            let result = timeout_at(past, async {
                let ready = std::future::ready(response).await;
                check_ready(Some(past), "profile", 2, ready)?
            })
            .await
            .expect("the inner future is immediately ready");
            assert!(matches!(
                result,
                Err(Error::CallTimeout { method, attempts: 2 }) if method == "profile"
            ));
        }
    }
}

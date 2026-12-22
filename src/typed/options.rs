//! REST v1 application and per-user option storage for OAuth applications.
//! Enable both `typed` and `oauth`, then use [Client::options].
#![cfg(feature = "oauth")]

use serde_json::{json, Map, Value};

use crate::{CallOptions, CallResult, Client, Error, Result};

/// Options keyed by name, as stored by the application.
pub type Options = Map<String, Value>;

/// REST v1 option storage. Obtain with [Client::options].
pub struct OptionStore<'a>(&'a Client);

impl Client {
    /// Borrow this client for `app.option.*` and `user.option.*`.
    pub fn options(&self) -> OptionStore<'_> {
        OptionStore(self)
    }
}

/// Fail before HTTP unless the client uses an OAuth session on REST v1.
pub(crate) fn require_app(client: &Client, method: &'static str) -> Result<()> {
    if client.is_v3() {
        return Err(Error::V3Unsupported(method));
    }
    if client.inner.session.is_none() {
        return Err(Error::Params(format!("{method} requires an OAuth session")));
    }
    Ok(())
}

impl OptionStore<'_> {
    async fn get(&self, method: &'static str, key: Option<&str>) -> Result<Options> {
        require_app(self.0, method)?;
        let params = match key {
            Some(key) if key.trim().is_empty() => {
                return Err(Error::Params(format!(
                    "{method} requires a non-empty option"
                )))
            }
            Some(key) => json!({"option": key}),
            None => json!({}),
        };
        let response = self
            .0
            .call_opts(method, &params, CallOptions::idempotent())
            .await?;
        let value: Value = response.decode()?;
        match (key, value) {
            (Some(_), Value::Null) => Ok(Options::new()),
            (Some(key), value) => Ok(Options::from_iter([(key.to_owned(), value)])),
            (None, Value::Object(all)) => Ok(all),
            // PHP serializes an empty associative array as `[]`.
            (None, Value::Array(rows)) if rows.is_empty() => Ok(Options::new()),
            (None, _) => Err(Error::Protocol("expected an options object")),
        }
    }

    async fn set(&self, method: &'static str, options: &Options) -> Result<()> {
        require_app(self.0, method)?;
        if options.is_empty() || options.keys().any(|key| key.trim().is_empty()) {
            return Err(Error::Params(format!(
                "{method} requires options with non-empty names"
            )));
        }
        // Same bytes as `json!({"options": options})` without copying every value.
        #[derive(serde::Serialize)]
        struct Set<'a> {
            options: &'a Options,
        }
        let response: CallResult = self
            .0
            .call_opts(method, &Set { options }, CallOptions::default())
            .await?;
        match response.result.get().trim() {
            "true" => Ok(()),
            _ => Err(Error::Protocol("expected option set result true")),
        }
    }

    /// Read application options with `app.option.get`. Pass a name for one option.
    /// A `null` value is returned as an empty map.
    pub async fn app_get(&self, key: Option<&str>) -> Result<Options> {
        self.get("app.option.get", key).await
    }

    /// Store application options with `app.option.set`. Existing keys are replaced.
    /// Only a portal administrator may call it; others get `ACCESS_DENIED`.
    pub async fn app_set(&self, options: &Options) -> Result<()> {
        self.set("app.option.set", options).await
    }

    /// Read the current user's options with `user.option.get`.
    /// Pass a name for one option. A `null` value is returned as an empty map.
    pub async fn user_get(&self, key: Option<&str>) -> Result<Options> {
        self.get("user.option.get", key).await
    }

    /// Store options for the current user with `user.option.set`.
    pub async fn user_set(&self, options: &Options) -> Result<()> {
        self.set("user.option.set", options).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typed::events::tests::{reply, setup};
    use wiremock::{
        matchers::{method, path},
        Mock, ResponseTemplate,
    };

    fn options(value: Value) -> Options {
        value.as_object().unwrap().clone()
    }

    #[tokio::test]
    async fn app_and_user_options_round_trip_values_unchanged() {
        let (server, client) = setup().await;
        let store = client.options();
        for (prefix, app) in [("app", true), ("user", false)] {
            let written = options(json!({"mode":"daily","limits":{"max":5},"flag":false}));
            reply(
                &server,
                &format!("{prefix}.option.set"),
                json!({"options": written}),
                json!(true),
            )
            .await;
            reply(
                &server,
                &format!("{prefix}.option.get"),
                json!({"option":"limits"}),
                json!({"max":5}),
            )
            .await;
            reply(
                &server,
                &format!("{prefix}.option.get"),
                json!({}),
                json!({"mode":"daily","flag":"0"}),
            )
            .await;
            reply(
                &server,
                &format!("{prefix}.option.get"),
                json!({"option":"absent"}),
                Value::Null,
            )
            .await;
            reply(
                &server,
                &format!("{prefix}.option.get"),
                json!({}),
                json!([]),
            )
            .await;
            let (one, all, absent, empty) = if app {
                store.app_set(&written).await.unwrap();
                (
                    store.app_get(Some("limits")).await.unwrap(),
                    store.app_get(None).await.unwrap(),
                    store.app_get(Some("absent")).await.unwrap(),
                    store.app_get(None).await.unwrap(),
                )
            } else {
                store.user_set(&written).await.unwrap();
                (
                    store.user_get(Some("limits")).await.unwrap(),
                    store.user_get(None).await.unwrap(),
                    store.user_get(Some("absent")).await.unwrap(),
                    store.user_get(None).await.unwrap(),
                )
            };
            assert_eq!(one, options(json!({"limits":{"max":5}})));
            assert_eq!(all, options(json!({"mode":"daily","flag":"0"})));
            assert!(absent.is_empty());
            assert!(empty.is_empty());
        }
    }

    #[tokio::test]
    async fn only_true_confirms_a_write_and_lists_need_an_object() {
        let (server, client) = setup().await;
        let store = client.options();
        let written = options(json!({"mode":"daily"}));
        for value in [
            json!(false),
            json!(1),
            json!("true"),
            Value::Null,
            json!({}),
        ] {
            reply(
                &server,
                "app.option.set",
                json!({"options": written}),
                value.clone(),
            )
            .await;
            assert!(matches!(
                store.app_set(&written).await,
                Err(Error::Protocol(_))
            ));
            reply(
                &server,
                "user.option.set",
                json!({"options": written}),
                value,
            )
            .await;
            assert!(matches!(
                store.user_set(&written).await,
                Err(Error::Protocol(_))
            ));
        }
        for value in [Value::Null, json!("x"), json!(1), json!([1]), json!(false)] {
            reply(&server, "app.option.get", json!({}), value).await;
            assert!(matches!(store.app_get(None).await, Err(Error::Protocol(_))));
        }
    }

    #[tokio::test]
    async fn invalid_parameters_fail_before_http() {
        let (server, client) = setup().await;
        let store = client.options();
        let blank = options(json!({" ": 1}));
        for error in [
            store.app_set(&Options::new()).await.unwrap_err(),
            store.user_set(&blank).await.unwrap_err(),
            store.app_get(Some("")).await.unwrap_err(),
            store.user_get(Some(" ")).await.unwrap_err(),
        ] {
            assert!(matches!(error, Error::Params(_)));
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn ambiguous_502_replays_only_reads() {
        let (server, client) = setup().await;
        let store = client.options();
        for name in ["app.option.set", "user.option.set", "app.option.get"] {
            Mock::given(method("POST"))
                .and(path(format!("/rest/{name}.json")))
                .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
                .up_to_n_times(1)
                .expect(1)
                .mount(&server)
                .await;
        }
        let written = options(json!({"mode":"daily"}));
        for error in [
            store.app_set(&written).await.unwrap_err(),
            store.user_set(&written).await.unwrap_err(),
        ] {
            let api = error.api().unwrap();
            assert_eq!((api.http_status, api.attempt), (502, 1));
        }
        reply(&server, "app.option.get", json!({}), json!([])).await;
        assert!(store.app_get(None).await.unwrap().is_empty());
        assert_eq!(server.received_requests().await.unwrap().len(), 4);
    }
}

#[cfg(test)]
mod perf {
    use super::*;

    /// Timing probe for the set body, ignored by default.
    #[test]
    #[ignore = "timing probe"]
    fn perf_option_set_body() {
        #[derive(serde::Serialize)]
        struct Set<'a> {
            options: &'a Options,
        }
        let options: Options = (0..200)
            .map(|i| {
                (
                    format!("k{i}"),
                    json!({"list": [i, "value", {"nested": true}]}),
                )
            })
            .collect();
        let time = |f: &dyn Fn() -> Vec<u8>| {
            let start = std::time::Instant::now();
            for _ in 0..2000 {
                std::hint::black_box(f());
            }
            start.elapsed() / 2000
        };
        let old = time(&|| serde_json::to_vec(&json!({"options": options})).unwrap());
        let new = time(&|| serde_json::to_vec(&Set { options: &options }).unwrap());
        assert_eq!(
            serde_json::to_vec(&json!({"options": options})).unwrap(),
            serde_json::to_vec(&Set { options: &options }).unwrap()
        );
        println!("PERF option_set_200 json={old:?} borrowed={new:?}");
    }
}

//! REST v1 event subscriptions and test delivery for OAuth applications.
//! Enable both `typed` and `oauth`, then use [`Client::events`].
#![cfg(feature = "oauth")]

use crate::{CallOptions, CallResult, Client, Error, Id, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Parameters shared by `event.bind` and `event.unbind`.
#[derive(Clone, Serialize)]
#[serde(tag = "event_type", rename_all = "lowercase")]
#[non_exhaustive]
pub enum Subscription {
    /// Deliver the event to an HTTP handler.
    #[non_exhaustive]
    Online {
        /// Event code, for example `ONAPPTEST`.
        event: String,
        /// Public handler URL.
        handler: String,
        /// User ID, or zero for the user who triggered the event.
        /// Omitting this on unbind can match multiple users for an administrator.
        #[serde(skip_serializing_if = "Option::is_none")]
        auth_type: Option<Id>,
    },
    /// Queue the event for offline processing. Requires administrator rights.
    #[non_exhaustive]
    Offline {
        /// Event code supported by the offline queue.
        event: String,
        /// Source key for a separate queue.
        #[serde(skip_serializing_if = "Option::is_none")]
        auth_connector: Option<String>,
    },
}

impl Subscription {
    /// Omit `auth_type` and let the portal select the user when binding.
    ///
    /// **When an administrator calls [`Events::unbind`] with this subscription,
    /// the portal removes all of the application's online bindings for this event
    /// and handler URL across all users.** Use [`Self::online_for_user`] to
    /// restrict removal to a specific `auth_type`.
    pub fn online(event: impl Into<String>, handler: impl Into<String>) -> Self {
        Self::Online {
            event: event.into(),
            handler: handler.into(),
            auth_type: None,
        }
    }

    /// Bind or unbind an online handler with an explicit numeric `auth_type`.
    /// Pass the user's ID to match only that user. For administrators, `Id(0)`
    /// selects only bindings that run as the user who triggered the event.
    pub fn online_for_user(event: impl Into<String>, handler: impl Into<String>, user: Id) -> Self {
        Self::Online {
            event: event.into(),
            handler: handler.into(),
            auth_type: Some(user),
        }
    }

    /// Bind or unbind the application's common offline queue.
    pub fn offline(event: impl Into<String>) -> Self {
        Self::Offline {
            event: event.into(),
            auth_connector: None,
        }
    }

    /// Bind or unbind a separate offline queue identified by a source key.
    /// Unbinding requires the same key.
    pub fn offline_for_connector(event: impl Into<String>, connector: impl Into<String>) -> Self {
        Self::Offline {
            event: event.into(),
            auth_connector: Some(connector.into()),
        }
    }
}

/// Options for the online `ONOFFLINEEVENT` notification.
#[derive(Clone, Serialize)]
pub struct BindOptions {
    /// Minimum notification interval in seconds. Zero requests one per operation.
    #[serde(rename = "minTimeout")]
    pub min_timeout: u64,
}

impl BindOptions {
    /// Set the minimum notification interval in seconds.
    pub fn new(min_timeout: u64) -> Self {
        Self { min_timeout }
    }
}

/// Register a subscription, optionally configuring notifications.
#[derive(Clone, Serialize)]
pub struct BindParams {
    /// Subscription to register. Reuse it to remove the handler.
    #[serde(flatten)]
    pub subscription: Subscription,
    /// Optional settings for `ONOFFLINEEVENT`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub options: Option<BindOptions>,
}

impl BindParams {
    /// Register with the default notification settings.
    pub fn new(subscription: Subscription) -> Self {
        Self {
            subscription,
            options: None,
        }
    }
}

/// Filters for `events`. With neither set, list the application's available codes.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub struct AvailableParams {
    /// A scope, or an empty string for common events. Takes precedence over `FULL`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Include events outside the application's scopes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full: Option<bool>,
}

/// Top-level parameters echoed in the `ONAPPTEST` callback's `data.QUERY`.
#[derive(Clone, Default, Serialize)]
#[serde(transparent)]
pub struct TestParams {
    /// Application-defined values. The OAuth session supplies `auth`.
    pub data: Map<String, Value>,
}

impl TestParams {
    /// Send a correlation marker as `data.QUERY.marker`.
    pub fn marker(marker: impl Into<String>) -> Self {
        Self {
            data: Map::from_iter([("marker".into(), Value::String(marker.into()))]),
        }
    }
}

/// Delivery mode as reported by the numeric `offline` field of `event.get`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum EventType {
    /// HTTP handler (`0`).
    Online,
    /// Offline queue (`1`).
    Offline,
    /// A mode this version does not know. The number is in [`Handler::raw`].
    Unknown,
}

impl<'de> Deserialize<'de> for EventType {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        match u64::deserialize(d)? {
            0 => Ok(Self::Online),
            1 => Ok(Self::Offline),
            _ => Ok(Self::Unknown),
        }
    }
}

record! {
    /// An `event.get` row. Online handlers provide a URL and authorization user.
    /// Offline subscriptions provide a connector ID, possibly an empty string.
    Handler, false, {
        event: String => "event",
        handler: String => "handler",
        auth_type: Id => "auth_type",
        connector_id: String => "connector_id",
        event_type: EventType => "offline",
    }
}

/// REST v1 application events. Obtain with [`Client::events`].
pub struct Events<'a>(&'a Client);

impl Client {
    /// Borrow this client for OAuth application event methods.
    pub fn events(&self) -> Events<'_> {
        Events(self)
    }
}

impl Events<'_> {
    async fn call(
        &self,
        method: &'static str,
        params: &impl Serialize,
        options: CallOptions,
    ) -> Result<CallResult> {
        if self.0.is_v3() {
            return Err(Error::V3Unsupported(method));
        }
        if self.0.inner.session.is_none() {
            return Err(Error::Params(format!("{method} requires an OAuth session")));
        }
        self.0.call_opts(method, params, options).await
    }

    /// Register a handler with `event.bind`. Preserve the server's boolean flag.
    pub async fn bind(&self, params: &BindParams) -> Result<bool> {
        self.call("event.bind", params, CallOptions::default())
            .await?
            .decode()
    }

    /// Remove matching handlers with `event.unbind` and return `result.count`.
    ///
    /// For online subscriptions without `auth_type`, an administrator removes
    /// all of this application's bindings for the event and URL across all users.
    /// Other users can remove only their own bindings. Use
    /// [`Subscription::online_for_user`] to match an explicit `auth_type`.
    pub async fn unbind(&self, subscription: &Subscription) -> Result<u64> {
        #[derive(Deserialize)]
        struct Removed {
            count: u64,
        }

        let response = self
            .call("event.unbind", subscription, CallOptions::default())
            .await?;
        // Serde also accepts a positional array when decoding a struct.
        if !response.result.get().trim_start().starts_with('{') {
            return Err(Error::Protocol("expected an event.unbind result object"));
        }
        Ok(response.decode::<Removed>()?.count)
    }

    /// List visible subscriptions in registration order with `event.get`.
    pub async fn get(&self) -> Result<Vec<Handler>> {
        self.call("event.get", &(), CallOptions::idempotent())
            .await?
            .decode()
    }

    /// List event codes with `events`, optionally filtered by scope.
    pub async fn available(&self, params: &AvailableParams) -> Result<Vec<String>> {
        self.call("events", params, CallOptions::idempotent())
            .await?
            .decode()
    }

    /// Enqueue `ONAPPTEST` with `event.test`. A numeric 1 acknowledges queueing only.
    pub async fn test(&self, params: &TestParams) -> Result<u64> {
        let accepted: u64 = self
            .call("event.test", params, CallOptions::default())
            .await?
            .decode()?;
        if accepted != 1 {
            return Err(Error::Protocol("expected event.test result 1"));
        }
        Ok(accepted)
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-events.md")]
struct EventsGuide;

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::oauth::{self, Region, Session, StoreFuture, TokenSet, TokenStore};
    use crate::{endpoint::Endpoint, Retry};
    use serde_json::json;
    use std::{sync::Arc, time::Duration};
    use wiremock::{
        matchers::{body_json, method, path},
        Mock, MockServer, ResponseTemplate,
    };

    struct Store;
    impl TokenStore for Store {
        fn load(&self) -> StoreFuture<'_, (u64, TokenSet)> {
            Box::pin(async {
                Ok((
                    0,
                    TokenSet {
                        access_token: "synthetic".into(),
                        refresh_token: "unused".into(),
                        client_endpoint: "https://example.invalid/rest/".into(),
                        member_id: "fixture".into(),
                        user_id: Id(15),
                        expires_in: None,
                        expires: None,
                        scope: String::new(),
                    },
                ))
            })
        }

        fn save<'a>(&'a self, _: u64, _: &'a TokenSet) -> StoreFuture<'a, ()> {
            panic!("unexpected token rotation")
        }
    }

    pub(crate) async fn setup() -> (MockServer, Client) {
        let server = MockServer::start().await;
        let auth = oauth::Client::new(Region::Ru, "fixture", "unused").unwrap();
        let session = Session::load(auth, Arc::new(Store)).await.unwrap();
        let mut client = Client::session_builder(session)
            .retry(Retry {
                max_attempts: 2,
                base_delay: Duration::ZERO,
                max_delay: Duration::ZERO,
            })
            .build()
            .unwrap();
        // Public OAuth sessions require HTTPS. Change only the test client's
        // transport endpoint, keeping its session and auth injection intact.
        Arc::get_mut(&mut client.inner).unwrap().endpoint =
            Endpoint::parse(&format!("{}/rest/", server.uri()), true, true).unwrap();
        (server, client)
    }

    pub(crate) async fn reply(server: &MockServer, name: &str, mut params: Value, result: Value) {
        params["auth"] = json!("synthetic");
        Mock::given(method("POST"))
            .and(path(format!("/rest/{name}.json")))
            .and(body_json(params))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": result})))
            .up_to_n_times(1)
            .expect(1)
            .mount(server)
            .await;
    }

    const URL: &str = "https://example.invalid/notify";

    #[tokio::test]
    async fn online_handler_and_test_marker_use_flat_parameters() {
        let (server, client) = setup().await;
        let events = client.events();
        let params = BindParams::new(Subscription::online_for_user("ONAPPTEST", URL, Id(0)));
        let body = json!({"event":"ONAPPTEST","handler":URL,"auth_type":0,"event_type":"online"});
        reply(&server, "event.bind", body.clone(), json!(true)).await;
        assert!(events.bind(&params).await.unwrap());
        reply(
            &server,
            "event.test",
            json!({"marker":"run-42","any":false}),
            json!(1),
        )
        .await;
        let mut probe = TestParams::marker("run-42");
        probe.data.insert("any".into(), json!(false));
        assert_eq!(events.test(&probe).await.unwrap(), 1);
        reply(
            &server,
            "event.get",
            json!({}),
            json!([
                {"event":"ONAPPTEST","handler":URL,"auth_type":"0","offline":0},
                {"event":"ONCRMLEADADD","offline":1,"connector_id":""}
            ]),
        )
        .await;
        let rows = events.get().await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].auth_type, Some(Id(0)));
        assert_eq!(rows[0].event_type, Some(EventType::Online));
        assert_eq!(rows[1].event_type, Some(EventType::Offline));
        assert_eq!(rows[1].connector_id.as_deref(), Some(""));
        assert_eq!(rows[1].handler, None);
        reply(&server, "event.unbind", body, json!({"count":1})).await;
        assert_eq!(events.unbind(&params.subscription).await.unwrap(), 1);
    }

    #[tokio::test]
    async fn unbind_distinguishes_an_explicit_user_from_an_omitted_auth_type() {
        let (server, client) = setup().await;
        let events = client.events();
        let user = Subscription::online_for_user("ONAPPTEST", URL, Id(15));
        let unfiltered = Subscription::online("ONAPPTEST", URL);
        reply(
            &server,
            "event.unbind",
            json!({"event":"ONAPPTEST","event_type":"online","handler":URL,"auth_type":15}),
            json!({"count":1}),
        )
        .await;
        reply(
            &server,
            "event.unbind",
            json!({"event":"ONAPPTEST","event_type":"online","handler":URL}),
            json!({"count":2}),
        )
        .await;
        assert_eq!(events.unbind(&user).await.unwrap(), 1);
        assert_eq!(events.unbind(&unfiltered).await.unwrap(), 2);
    }

    #[tokio::test]
    async fn offline_queue_and_online_notifications_have_different_bodies() {
        let (server, client) = setup().await;
        let events = client.events();
        let queue = BindParams::new(Subscription::offline_for_connector(
            "ONCRMDEALUPDATE",
            "source",
        ));
        let body =
            json!({"event":"ONCRMDEALUPDATE","event_type":"offline","auth_connector":"source"});
        reply(&server, "event.bind", body.clone(), json!(false)).await;
        assert!(!events.bind(&queue).await.unwrap());
        reply(&server, "event.unbind", body, json!({"count":0})).await;
        assert_eq!(events.unbind(&queue.subscription).await.unwrap(), 0);

        let notify = BindParams {
            subscription: Subscription::online("ONOFFLINEEVENT", URL),
            options: Some(BindOptions { min_timeout: 0 }),
        };
        reply(&server, "event.bind", json!({
            "event":"ONOFFLINEEVENT","handler":URL,"event_type":"online","options":{"minTimeout":0}
        }), json!(true)).await;
        assert!(events.bind(&notify).await.unwrap());
    }

    #[tokio::test]
    async fn available_preserves_empty_scope_and_explicit_false() {
        let (server, client) = setup().await;
        let events = client.events();
        reply(
            &server,
            "events",
            json!({"SCOPE":"","FULL":false}),
            json!(["ONAPPTEST"]),
        )
        .await;
        let params = AvailableParams {
            scope: Some(String::new()),
            full: Some(false),
        };
        assert_eq!(events.available(&params).await.unwrap(), ["ONAPPTEST"]);
        reply(&server, "events", json!({"FULL":true}), json!([])).await;
        assert!(events
            .available(&AvailableParams {
                scope: None,
                full: Some(true)
            })
            .await
            .unwrap()
            .is_empty());
        reply(&server, "event.get", json!({}), json!([])).await;
        assert!(events.get().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn malformed_results_do_not_confirm_writes_or_turn_into_empty_lists() {
        let (server, client) = setup().await;
        let events = client.events();
        let params = BindParams::new(Subscription::online("ONAPPTEST", URL));
        let body = json!({"event":"ONAPPTEST","event_type":"online","handler":URL});
        for value in [Value::Null, json!(1), json!("true"), json!([])] {
            reply(&server, "event.bind", body.clone(), value).await;
            assert!(events.bind(&params).await.is_err());
        }
        for value in [
            Value::Null,
            json!(false),
            json!([1]),
            json!({}),
            json!({"count":null}),
            json!({"count":-1}),
            json!({"count":"1"}),
        ] {
            reply(&server, "event.unbind", body.clone(), value).await;
            assert!(events.unbind(&params.subscription).await.is_err());
        }
        for value in [
            Value::Null,
            json!(false),
            json!(true),
            json!(0),
            json!(2),
            json!("1"),
            json!([]),
        ] {
            reply(&server, "event.test", json!({}), value).await;
            assert!(events.test(&TestParams::default()).await.is_err());
        }
        for value in [
            Value::Null,
            json!(false),
            json!({}),
            json!([null]),
            json!([[]]),
        ] {
            reply(&server, "event.get", json!({}), value.clone()).await;
            assert!(events.get().await.is_err());
            reply(&server, "events", json!({}), value).await;
            assert!(events.available(&AvailableParams::default()).await.is_err());
        }
    }

    #[tokio::test]
    async fn ambiguous_502_replays_only_reads() {
        let (server, client) = setup().await;
        let events = client.events();
        for name in [
            "event.bind",
            "event.unbind",
            "event.test",
            "event.get",
            "events",
        ] {
            Mock::given(method("POST"))
                .and(path(format!("/rest/{name}.json")))
                .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
                .up_to_n_times(1)
                .expect(1)
                .mount(&server)
                .await;
        }
        let params = BindParams::new(Subscription::online("ONAPPTEST", URL));
        for error in [
            events.bind(&params).await.unwrap_err(),
            events.unbind(&params.subscription).await.unwrap_err(),
            events.test(&TestParams::marker("run")).await.unwrap_err(),
        ] {
            let api = error.api().unwrap();
            assert_eq!((api.http_status, api.attempt), (502, 1));
        }
        reply(&server, "event.get", json!({}), json!([])).await;
        reply(&server, "events", json!({}), json!([])).await;
        assert!(events.get().await.unwrap().is_empty());
        assert!(events
            .available(&AvailableParams::default())
            .await
            .unwrap()
            .is_empty());
        assert_eq!(server.received_requests().await.unwrap().len(), 7);
    }

    #[tokio::test]
    async fn missing_result_does_not_confirm_test_delivery() {
        let (server, client) = setup().await;
        Mock::given(path("/rest/event.test.json"))
            .and(body_json(json!({"auth":"synthetic","marker":"probe"})))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
            .expect(1)
            .mount(&server)
            .await;
        let result = client.events().test(&TestParams::marker("probe")).await;
        assert!(matches!(result, Err(Error::Protocol("missing result"))));
    }

    #[tokio::test]
    async fn portal_errors_keep_the_server_code() {
        let (server, client) = setup().await;
        Mock::given(path("/rest/events.json"))
            .respond_with(
                ResponseTemplate::new(403).set_body_json(json!({"error":"WRONG_AUTH_TYPE"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let error = client
            .events()
            .available(&AvailableParams::default())
            .await
            .unwrap_err();
        assert_eq!(error.api().unwrap().code, "WRONG_AUTH_TYPE");
    }
}

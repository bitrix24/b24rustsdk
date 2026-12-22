//! REST v1 widget placements for OAuth applications.
//! Enable both `typed` and `oauth`, then use [Client::placements].
#![cfg(feature = "oauth")]

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::options::require_app;
use crate::{CallOptions, CallResult, Client, Error, Id, Result};

/// Interface texts for one language in `LANG_ALL`.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct Lang {
    /// Widget title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Widget description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Group label for several handlers of one placement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_name: Option<String>,
}

/// Parameters for `placement.bind`.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct BindParams {
    /// Placement code, for example `CRM_DEAL_DETAIL_TAB`.
    pub placement: String,
    /// HTTPS URL of the handler.
    pub handler: String,
    /// Widget title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Widget description.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Group label for several handlers of one placement.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_name: Option<String>,
    /// Texts keyed by language ID.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub lang_all: BTreeMap<String, Lang>,
    /// Placement-specific display options.
    #[serde(skip_serializing_if = "Map::is_empty")]
    pub options: Map<String, Value>,
    /// Show the widget only to this user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Id>,
}

impl BindParams {
    /// Bind a handler for all users without interface texts.
    pub fn new(placement: impl Into<String>, handler: impl Into<String>) -> Self {
        Self {
            placement: placement.into(),
            handler: handler.into(),
            ..Default::default()
        }
    }
}

/// Parameters for `placement.unbind`.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct UnbindParams {
    /// Placement code.
    pub placement: String,
    /// Handler URL. **Without it, every handler of the application at this
    /// placement is removed.**
    #[serde(skip_serializing_if = "Option::is_none")]
    pub handler: Option<String>,
    /// Remove only bindings registered for this user.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_id: Option<Id>,
}

impl UnbindParams {
    /// Remove one handler URL from a placement.
    pub fn handler(placement: impl Into<String>, handler: impl Into<String>) -> Self {
        Self {
            placement: placement.into(),
            handler: Some(handler.into()),
            user_id: None,
        }
    }
}

/// Filters for `placement.list`. With neither set, list codes for granted scopes.
#[derive(Clone, Default, Serialize)]
#[serde(rename_all = "UPPERCASE")]
pub struct ListParams {
    /// Restrict the list to one scope.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scope: Option<String>,
    /// Include placements outside the application's scopes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full: Option<bool>,
}

record! {
    /// A `placement.get` row for a handler registered by this application.
    Binding, false, {
        placement: String => "placement",
        handler: String => "handler",
        user_id: Id => "userId",
        title: String => "title",
        description: String => "description",
        group_name: String => "groupName",
        options: Value => "options",
        lang_all: Value => "langAll",
    }
}

/// REST v1 widget placements. Obtain with [Client::placements].
pub struct Placements<'a>(&'a Client);

impl Client {
    /// Borrow this client for `placement.*` in an OAuth application session.
    pub fn placements(&self) -> Placements<'_> {
        Placements(self)
    }
}

fn check(method: &str, placement: &str, handler: Option<&str>) -> Result<()> {
    if placement.trim().is_empty() || handler.is_some_and(|url| url.trim().is_empty()) {
        return Err(Error::Params(format!(
            "{method} requires a non-empty placement and handler"
        )));
    }
    Ok(())
}

impl Placements<'_> {
    async fn call(
        &self,
        method: &'static str,
        params: &impl Serialize,
        options: CallOptions,
    ) -> Result<CallResult> {
        require_app(self.0, method)?;
        self.0.call_opts(method, params, options).await
    }

    /// List placement codes available to the application with `placement.list`.
    pub async fn list(&self, params: &ListParams) -> Result<Vec<String>> {
        self.call("placement.list", params, CallOptions::idempotent())
            .await?
            .decode()
    }

    /// List the application's registered handlers with `placement.get`.
    pub async fn get(&self) -> Result<Vec<Binding>> {
        self.call("placement.get", &(), CallOptions::idempotent())
            .await?
            .decode()
    }

    /// Register a handler with `placement.bind`. Only `true` confirms it.
    pub async fn bind(&self, params: &BindParams) -> Result<()> {
        require_app(self.0, "placement.bind")?;
        check("placement.bind", &params.placement, Some(&params.handler))?;
        let response = self
            .0
            .call_opts("placement.bind", params, CallOptions::default())
            .await?;
        match response.result.get().trim() {
            "true" => Ok(()),
            _ => Err(Error::Protocol("expected placement.bind result true")),
        }
    }

    /// Remove handlers with `placement.unbind` and return `result.count`.
    /// The count may arrive as a number or as a decimal string.
    pub async fn unbind(&self, params: &UnbindParams) -> Result<u64> {
        #[derive(Deserialize)]
        struct Removed {
            count: Id,
        }

        require_app(self.0, "placement.unbind")?;
        check(
            "placement.unbind",
            &params.placement,
            params.handler.as_deref(),
        )?;
        let response = self
            .0
            .call_opts("placement.unbind", params, CallOptions::default())
            .await?;
        if !response.result.get().trim_start().starts_with('{') {
            return Err(Error::Protocol("expected a placement.unbind result object"));
        }
        response
            .decode::<Removed>()
            .map(|removed| removed.count.get())
            .map_err(|_| Error::Protocol("invalid placement.unbind count"))
    }
}

#[cfg(doctest)]
#[doc = include_str!("../../docs/typed-app.md")]
struct AppGuide;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::typed::events::tests::{reply, setup};
    use serde_json::json;
    use wiremock::{
        matchers::{method, path},
        Mock, ResponseTemplate,
    };

    const TAB: &str = "CRM_DEAL_DETAIL_TAB";
    const URL: &str = "https://example.invalid/tab";

    #[tokio::test]
    async fn bind_list_get_and_unbind_use_flat_uppercase_parameters() {
        let (server, client) = setup().await;
        let api = client.placements();
        let mut params = BindParams::new(TAB, URL);
        params.title = Some("Tab".into());
        params.group_name = Some("Tools".into());
        params.user_id = Some(Id(15));
        params.options = Map::from_iter([("errorHandlerUrl".into(), json!(URL))]);
        params.lang_all.insert(
            "en".into(),
            Lang {
                title: Some("Tab".into()),
                ..Default::default()
            },
        );
        reply(
            &server,
            "placement.bind",
            json!({"PLACEMENT":TAB,"HANDLER":URL,"TITLE":"Tab","GROUP_NAME":"Tools",
                   "LANG_ALL":{"en":{"TITLE":"Tab"}},"OPTIONS":{"errorHandlerUrl":URL},"USER_ID":15}),
            json!(true),
        )
        .await;
        api.bind(&params).await.unwrap();
        reply(
            &server,
            "placement.list",
            json!({"SCOPE":"crm","FULL":false}),
            json!([TAB]),
        )
        .await;
        let filter = ListParams {
            scope: Some("crm".into()),
            full: Some(false),
        };
        assert_eq!(api.list(&filter).await.unwrap(), [TAB]);
        reply(
            &server,
            "placement.get",
            json!({}),
            json!([{"placement":TAB,"handler":URL,"userId":"15","title":"Tab","options":[],
                    "langAll":{"en":{"TITLE":"Tab"}},"private":"marker"}]),
        )
        .await;
        let rows = api.get().await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].placement.as_deref(), Some(TAB));
        assert_eq!(rows[0].user_id, Some(Id(15)));
        assert_eq!(rows[0].description, None);
        assert!(rows[0].raw.get().contains("marker"));
        reply(
            &server,
            "placement.unbind",
            json!({"PLACEMENT":TAB,"HANDLER":URL}),
            json!({"count":1}),
        )
        .await;
        assert_eq!(
            api.unbind(&UnbindParams::handler(TAB, URL)).await.unwrap(),
            1
        );
        let all = UnbindParams {
            placement: TAB.into(),
            ..Default::default()
        };
        reply(
            &server,
            "placement.unbind",
            json!({"PLACEMENT":TAB}),
            json!({"count":"2"}),
        )
        .await;
        assert_eq!(api.unbind(&all).await.unwrap(), 2);
        reply(&server, "placement.list", json!({}), json!([])).await;
        assert!(api.list(&ListParams::default()).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn malformed_results_do_not_confirm_writes_or_become_empty_lists() {
        let (server, client) = setup().await;
        let api = client.placements();
        let params = BindParams::new(TAB, URL);
        let body = json!({"PLACEMENT":TAB,"HANDLER":URL});
        for value in [
            json!(false),
            Value::Null,
            json!(1),
            json!("true"),
            json!({}),
        ] {
            reply(&server, "placement.bind", body.clone(), value).await;
            assert!(matches!(api.bind(&params).await, Err(Error::Protocol(_))));
        }
        let unbind = UnbindParams::handler(TAB, URL);
        for value in [
            Value::Null,
            json!(1),
            json!([1]),
            json!({}),
            json!({"count":null}),
            json!({"count":-1}),
            json!({"count":"-1"}),
            json!({"count":"x"}),
            json!({"count":1.5}),
            json!({"count":true}),
        ] {
            reply(&server, "placement.unbind", body.clone(), value).await;
            assert!(matches!(api.unbind(&unbind).await, Err(Error::Protocol(_))));
        }
        for value in [Value::Null, json!({}), json!([null]), json!([[]])] {
            reply(&server, "placement.get", json!({}), value.clone()).await;
            assert!(api.get().await.is_err());
            reply(&server, "placement.list", json!({}), value).await;
            assert!(api.list(&ListParams::default()).await.is_err());
        }
    }

    #[tokio::test]
    async fn invalid_parameters_fail_before_http() {
        let (server, client) = setup().await;
        let api = client.placements();
        for error in [
            api.bind(&BindParams::new("", URL)).await.unwrap_err(),
            api.bind(&BindParams::new(TAB, " ")).await.unwrap_err(),
            api.unbind(&UnbindParams::default()).await.unwrap_err(),
            api.unbind(&UnbindParams::handler(TAB, ""))
                .await
                .unwrap_err(),
        ] {
            assert!(matches!(error, Error::Params(_)));
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn ambiguous_502_replays_only_reads() {
        let (server, client) = setup().await;
        let api = client.placements();
        for name in [
            "placement.bind",
            "placement.unbind",
            "placement.get",
            "placement.list",
        ] {
            Mock::given(method("POST"))
                .and(path(format!("/rest/{name}.json")))
                .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
                .up_to_n_times(1)
                .expect(1)
                .mount(&server)
                .await;
        }
        for error in [
            api.bind(&BindParams::new(TAB, URL)).await.unwrap_err(),
            api.unbind(&UnbindParams::handler(TAB, URL))
                .await
                .unwrap_err(),
        ] {
            let api = error.api().unwrap();
            assert_eq!((api.http_status, api.attempt), (502, 1));
        }
        reply(&server, "placement.get", json!({}), json!([])).await;
        reply(&server, "placement.list", json!({}), json!([])).await;
        assert!(api.get().await.unwrap().is_empty());
        assert!(api.list(&ListParams::default()).await.unwrap().is_empty());
        assert_eq!(server.received_requests().await.unwrap().len(), 6);
    }

    #[tokio::test]
    async fn portal_errors_keep_the_server_code() {
        let (server, client) = setup().await;
        Mock::given(path("/rest/placement.bind.json"))
            .respond_with(ResponseTemplate::new(400).set_body_json(
                json!({"error":"ERROR_PLACEMENT_HANDLER_ALREADY_BINDED","error_description":"dup"}),
            ))
            .expect(1)
            .mount(&server)
            .await;
        let error = client
            .placements()
            .bind(&BindParams::new(TAB, URL))
            .await
            .unwrap_err();
        assert_eq!(
            error.api().unwrap().code,
            "ERROR_PLACEMENT_HANDLER_ALREADY_BINDED"
        );
    }
}

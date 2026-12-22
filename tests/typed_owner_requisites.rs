#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::requisites::{
    records::{ListParams, RequisiteFields},
    Owner,
};
use bitrix24::typed::restv3::{Direction, GetParams, Pagination};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const OWNERS: [(Owner, &str, &str); 2] = [
    (Owner::Company, "company", "companyId"),
    (Owner::Contact, "contact", "contactId"),
];
const V3: &str = "/rest/api/1/test/";
const OWNER_ID: Id = Id(17);
const ID: Id = Id(42);

fn client(server: &MockServer, base: &str) -> Client {
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        })
        .build()
        .unwrap()
}

async fn respond(
    server: &MockServer,
    kind: &str,
    action: &str,
    body: Value,
    response: ResponseTemplate,
) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}crm.{kind}.requisite.{action}")))
        .and(body_json(body))
        .respond_with(response)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn ok(result: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"result": result}))
}

#[tokio::test]
async fn reads_use_the_owner_route_and_retry_502_without_losing_the_projection() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key) in OWNERS {
        let api = client.crm().requisites(owner);
        let select: Vec<_> = [
            "id",
            key,
            "presetId",
            "name",
            "active",
            "inn",
            "addresses.city",
            "bankRequisites.name",
            "custom",
        ]
        .into_iter()
        .map(String::from)
        .collect();
        let raw = format!(
            r#"{{"id":"42", "{key}":17,"presetId":"3","name":null,"active":false,"inn":"001","addresses":[{{"city":"Example"}}],"bankRequisites":[{{"name":"Test"}}],"custom":9007199254740993}}"#
        );
        let body = json!({"id":42, "select":select});
        respond(
            &server,
            kind,
            "get",
            body.clone(),
            ResponseTemplate::new(502),
        )
        .await;
        respond(
            &server,
            kind,
            "get",
            body,
            ResponseTemplate::new(200).set_body_raw(
                format!(r#"{{"result":{{"item":{raw}}}}}"#),
                "application/json",
            ),
        )
        .await;
        let row = api
            .get(&GetParams {
                id: ID,
                select: Some(select),
            })
            .await
            .unwrap();
        assert_eq!(row.id, Some(ID));
        assert_eq!(row.preset_id, Some(Id(3)));
        assert_eq!(
            row.company_id,
            (owner == Owner::Company).then_some(OWNER_ID)
        );
        assert_eq!(
            row.contact_id,
            (owner == Owner::Contact).then_some(OWNER_ID)
        );
        assert_eq!(row.name, None);
        assert_eq!(row.active, Some(false));
        assert_eq!(row.inn.as_deref(), Some("001"));
        assert_eq!(row.addresses.as_ref().unwrap()[0]["city"], "Example");
        assert_eq!(row.bank_requisites.as_ref().unwrap()[0]["name"], "Test");
        assert_eq!(row.raw.get(), raw);
        assert!(!format!("{row:?}").contains("Example"));

        let body = json!({"filter":[[key,"=",17]],"order":{"id":"desc"},
            "select":["name", key], "pagination":{"limit":2,"offset":4}});
        respond(
            &server,
            kind,
            "list",
            body.clone(),
            ResponseTemplate::new(502),
        )
        .await;
        respond(
            &server,
            kind,
            "list",
            body,
            ok(json!({"items":[{"name":"Main",(key):"17","future":false}]})),
        )
        .await;
        let rows = api
            .list(&ListParams {
                select: Some(vec!["name".into(), key.into()]),
                order: Some(Direction::Desc),
                pagination: Some(Pagination {
                    limit: Some(2),
                    offset: Some(4),
                    page: None,
                }),
                ..ListParams::new(OWNER_ID)
            })
            .await
            .unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, None);
        assert_eq!(rows[0].name.as_deref(), Some("Main"));
        assert!(rows[0].raw.get().contains(r#""future":false"#));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 8);
}

#[tokio::test]
async fn default_projection_empty_page_and_explicit_selection_without_id() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key) in OWNERS {
        let api = client.crm().requisites(owner);
        respond(
            &server,
            kind,
            "get",
            json!({"id":42}),
            ok(json!({"item":{"id":42}})),
        )
        .await;
        let row = api.get(&GetParams::new(ID)).await.unwrap();
        assert_eq!(row.id, Some(ID));
        assert!(row.name.is_none());
        respond(
            &server,
            kind,
            "get",
            json!({"id":42,"select":["name"]}),
            ok(json!({"item":{"name":"Only name"}})),
        )
        .await;
        assert!(api
            .get(&GetParams {
                id: ID,
                select: Some(vec!["name".into()])
            })
            .await
            .unwrap()
            .id
            .is_none());
        respond(
            &server,
            kind,
            "list",
            json!({"filter":[[key,"=",17]]}),
            ok(json!({"items":[]})),
        )
        .await;
        assert!(api
            .list(&ListParams::new(OWNER_ID))
            .await
            .unwrap()
            .is_empty());
    }
}

#[tokio::test]
async fn writes_use_owner_only_on_add_and_preserve_the_returned_boolean() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key) in OWNERS {
        let api = client.crm().requisites(owner);
        let mut fields = RequisiteFields::new(Id(3), "Main");
        fields.active = Some(false);
        fields.extra.insert("name".into(), json!("ignored"));
        fields.extra.insert("presetId".into(), json!(0));
        fields.extra.insert("vatNumber".into(), json!("003"));
        respond(
            &server,
            kind,
            "add",
            json!({"fields":{
                (key):17,"presetId":3,"name":"Main","active":false,"vatNumber":"003"
            }}),
            ok(json!({"id":"42"})),
        )
        .await;
        assert_eq!(api.add(OWNER_ID, &fields).await.unwrap(), ID);

        let mut patch = RequisiteFields {
            preset_id: Some(Id(4)),
            sort: Some(0),
            ..Default::default()
        };
        patch.extra.insert("vatNumber".into(), Value::Null);
        respond(
            &server,
            kind,
            "update",
            json!({"id":42,"fields":{"presetId":4,"sort":0,"vatNumber":null}}),
            ok(json!({"result":false})),
        )
        .await;
        assert!(!api.update(ID, &patch).await.unwrap());
        respond(
            &server,
            kind,
            "update",
            json!({"id":42,"fields":{}}),
            ok(json!({"result":true})),
        )
        .await;
        assert!(api.update(ID, &RequisiteFields::default()).await.unwrap());
        respond(
            &server,
            kind,
            "delete",
            json!({"id":42}),
            ok(json!({"result":true})),
        )
        .await;
        assert!(api.delete(ID).await.unwrap());
    }
}

#[tokio::test]
async fn no_write_replays_a_bare_502() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key) in OWNERS {
        let api = client.crm().requisites(owner);
        for (action, body) in [
            (
                "add",
                json!({"fields":{(key):17, "presetId":3,"name":"Main"}}),
            ),
            (
                "update",
                json!({"id":42,"fields":{"name":"Main","presetId":3}}),
            ),
            ("delete", json!({"id":42})),
        ] {
            respond(&server, kind, action, body, ResponseTemplate::new(502)).await;
        }
        let fields = RequisiteFields::new(Id(3), "Main");
        for error in [
            api.add(OWNER_ID, &fields).await.unwrap_err(),
            api.update(ID, &fields).await.unwrap_err(),
            api.delete(ID).await.unwrap_err(),
        ] {
            let api = error.api().unwrap();
            assert_eq!((api.http_status, api.attempt), (502, 1));
        }
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 6);
}

#[tokio::test]
async fn version_and_input_checks_precede_http() {
    let server = MockServer::start().await;
    let v1 = client(&server, "/rest/1/test/");
    let v3 = client(&server, V3);
    for (owner, kind, _) in OWNERS {
        for client in [&v1, &v3] {
            let api = client.crm().requisites(owner);
            let fields = RequisiteFields::new(Id(3), "Main");
            for (action, error) in [
                ("get", api.get(&GetParams::new(Id(0))).await.unwrap_err()),
                ("list", api.list(&ListParams::new(Id(0))).await.unwrap_err()),
                ("add", api.add(Id(0), &fields).await.unwrap_err()),
                ("update", api.update(Id(0), &fields).await.unwrap_err()),
                ("delete", api.delete(Id(0)).await.unwrap_err()),
            ] {
                if client.is_v3() {
                    assert!(matches!(error, Error::Params(_)));
                } else {
                    let expected = format!("crm.{kind}.requisite.{action}");
                    assert!(matches!(error, Error::V1Unsupported(name) if name == expected));
                }
            }
        }
        let api = v3.crm().requisites(owner);
        for pagination in [
            Pagination {
                limit: Some(0),
                ..Default::default()
            },
            Pagination {
                page: Some(1),
                ..Default::default()
            },
        ] {
            let mut params = ListParams::new(OWNER_ID);
            params.pagination = Some(pagination);
            assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
        }
        for fields in [
            RequisiteFields::default(),
            RequisiteFields {
                name: Some("Title".into()),
                ..Default::default()
            },
            RequisiteFields {
                preset_id: Some(Id(3)),
                ..Default::default()
            },
            RequisiteFields::new(Id(0), "Main"),
            RequisiteFields::new(Id(3), "  "),
        ] {
            assert!(matches!(
                api.add(OWNER_ID, &fields).await,
                Err(Error::Params(_))
            ));
        }
        for (key, value) in [
            ("id", json!(1)),
            ("companyId", json!(2)),
            ("contactId", json!(2)),
            ("ownerId", json!(2)),
            ("companyID", json!(2)),
            ("presetID", json!(0)),
            ("Name", json!("")),
            ("addresses", json!([])),
            ("bankRequisites", json!([])),
            ("name", json!("")),
            ("presetId", json!(0)),
            ("presetId", json!(-1)),
        ] {
            let mut fields = RequisiteFields::default();
            fields.extra.insert(key.into(), value);
            assert!(matches!(
                api.update(ID, &fields).await,
                Err(Error::Params(_))
            ));
            fields.name = Some("Main".into());
            fields.preset_id = Some(Id(3));
            if !matches!(key, "name" | "presetId") {
                assert!(matches!(
                    api.add(OWNER_ID, &fields).await,
                    Err(Error::Params(_))
                ));
            }
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn rejects_wrong_wrappers_rows_and_conflicting_identifiers() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key) in OWNERS {
        let api = client.crm().requisites(owner);
        let other_key = if key == "companyId" {
            "contactId"
        } else {
            "companyId"
        };
        for result in [
            json!([{"id":42}]),
            json!({"item":[]}),
            json!({"item":{}}),
            json!({"item":{"id":43}}),
            json!({"item":{"id":0}}),
            json!({"item":{"id":42,"presetId":0}}),
            json!({"item":{"id":42,(key):0}}),
            json!({"item":{"id":42,(other_key):17}}),
            json!({"item":{"id":42,"addresses":[7]}}),
        ] {
            respond(&server, kind, "get", json!({"id":42}), ok(result)).await;
            assert!(matches!(
                api.get(&GetParams::new(ID)).await,
                Err(Error::Protocol(_))
            ));
        }
        for result in [
            json!([[]]),
            json!({"items":{}}),
            json!({"items":[[]]}),
            json!({"items":[{"id":0}]}),
            json!({"items":[{"id":42},{}]}),
            json!({"items":[{"id":42,(key):18}]}),
        ] {
            respond(
                &server,
                kind,
                "list",
                json!({"filter":[[key,"=",17]]}),
                ok(result),
            )
            .await;
            assert!(matches!(
                api.list(&ListParams::new(OWNER_ID)).await,
                Err(Error::Protocol(_))
            ));
        }
        let fields = RequisiteFields::new(Id(3), "Main");
        for result in [
            json!([42]),
            json!({"item":{"id":42}}),
            json!({"id":0}),
            json!({"id":-1}),
            json!({"id":42,"result":false}),
        ] {
            respond(
                &server,
                kind,
                "add",
                json!({"fields":{(key):17,"presetId":3,"name":"Main"}}),
                ok(result),
            )
            .await;
            assert!(matches!(
                api.add(OWNER_ID, &fields).await,
                Err(Error::Protocol(_))
            ));
        }
        for result in [json!(true), json!([true]), json!({"result":1}), json!({})] {
            respond(
                &server,
                kind,
                "update",
                json!({"id":42,"fields":{}}),
                ok(result.clone()),
            )
            .await;
            respond(&server, kind, "delete", json!({"id":42}), ok(result)).await;
            assert!(matches!(
                api.update(ID, &RequisiteFields::default()).await,
                Err(Error::Protocol(_))
            ));
            assert!(matches!(api.delete(ID).await, Err(Error::Protocol(_))));
        }
    }
}

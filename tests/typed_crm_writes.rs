#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::DealFields;
use bitrix24::{Client, Error, Id, Result, Retry};
use serde_json::json;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V1: &str = "/rest/1/test/";
const V3: &str = "/rest/api/1/test/";
const ID: Id = Id(42);
const METHODS: [&str; 4] = [
    "crm.deal.update",
    "crm.deal.delete",
    "crm.contact.delete",
    "crm.company.delete",
];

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

async fn writes(client: &Client, id: Id) -> [Result<bool>; 4] {
    let crm = client.crm();
    [
        crm.deal_update(id, &DealFields::default()).await,
        crm.deal_delete(id).await,
        crm.contact_delete(id).await,
        crm.company_delete(id).await,
    ]
}

#[tokio::test]
async fn deal_patch_keeps_zero_false_clears_and_custom_fields() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let fields = DealFields {
        category_id: Some(Id(0)),
        stage_id: Some("NEW".into()),
        assigned_by_id: Some(Id(17)),
        opened: Some(false),
        extra: [
            ("opened".into(), json!(true)),
            ("companyId".into(), json!(null)),
            ("contactsId".into(), json!([])),
            ("UF_CRM_123".into(), json!(9007199254740993u64)),
        ]
        .into_iter()
        .collect(),
        ..Default::default()
    };
    let body = json!({"id":42,"fields":{
        "categoryId":0,"stageId":"NEW","assignedById":17,"opened":false,
        "companyId":null,"contactsId":[],"UF_CRM_123":9007199254740993u64
    }});
    Mock::given(method("POST"))
        .and(path(format!("{V3}crm.deal.update")))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":{"result":true}})))
        .expect(1)
        .mount(&server)
        .await;

    assert!(client.crm().deal_update(ID, &fields).await.unwrap());
    assert_eq!(fields.extra["opened"], true);
}

#[tokio::test]
async fn writes_use_numeric_ids_exact_v3_paths_and_nested_booleans() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for flag in [true, false] {
        for name in METHODS {
            let body = if name == "crm.deal.update" {
                json!({"id":42,"fields":{}})
            } else {
                json!({"id":42})
            };
            Mock::given(method("POST"))
                .and(path(format!("{V3}{name}")))
                .and(body_json(body))
                .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                    "result":{"result":flag},"time":{"duration":0.01}
                })))
                .up_to_n_times(1)
                .expect(1)
                .mount(&server)
                .await;
        }
        for result in writes(&client, ID).await {
            assert_eq!(result.unwrap(), flag);
        }
    }
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 8);
    for request in requests
        .iter()
        .filter(|r| r.url.path().ends_with(".delete"))
    {
        assert_eq!(request.body, br#"{"id":42}"#);
    }
}

#[tokio::test]
async fn v1_and_zero_record_ids_are_rejected_before_http() {
    let server = MockServer::start().await;
    let v1 = client(&server, V1);
    for id in [ID, Id(0)] {
        for (result, expected) in writes(&v1, id).await.into_iter().zip(METHODS) {
            assert!(matches!(result, Err(Error::V1Unsupported(name)) if name == expected));
        }
    }
    for result in writes(&client(&server, V3), Id(0)).await {
        assert!(matches!(result, Err(Error::Params(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn malformed_flags_and_conflicting_envelopes_never_confirm_a_write() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for raw in [
        r#"{}"#,
        r#"{"result":null}"#,
        r#"{"result":true}"#,
        r#"{"result":false}"#,
        r#"{"result":[]}"#,
        r#"{"result":[true]}"#,
        r#"{"result":{}}"#,
        r#"{"result":{"id":42}}"#,
        r#"{"result":{"result":null}}"#,
        r#"{"result":{"result":1}}"#,
        r#"{"result":{"result":"true"}}"#,
        r#"{"result":{"result":"private-marker"}}"#,
        r#"{"result":{"result":false,"result":true}}"#,
        r#"{"result":{"result":true},"error":"QUERY_LIMIT_EXCEEDED"}"#,
    ] {
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_raw(raw, "application/json"))
            .up_to_n_times(4)
            .expect(4)
            .mount(&server)
            .await;
        for result in writes(&client, ID).await {
            let error = result.unwrap_err();
            assert!(matches!(error, Error::Protocol(_)));
            assert!(!format!("{error:?}").contains("private-marker"));
        }
    }
}

#[tokio::test]
async fn entity_not_found_remains_an_api_error_without_exposing_details() {
    const CODE: &str = "BITRIX_REST_V3_EXCEPTION_ENTITYNOTFOUNDEXCEPTION";
    let server = MockServer::start().await;
    let client = client(&server, V3);
    Mock::given(method("POST"))
        .and(path(format!("{V3}crm.contact.delete")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error":{"code":CODE,"message":"private-marker"}
        })))
        .expect(1)
        .mount(&server)
        .await;

    let err = client.crm().contact_delete(ID).await.unwrap_err();
    assert!(err.is_code(CODE));
    assert!(!format!("{err:?} {err}").contains("private-marker"));
}

#[tokio::test]
async fn no_write_is_replayed_after_a_bare_502() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for name in METHODS {
        Mock::given(method("POST"))
            .and(path(format!("{V3}{name}")))
            .respond_with(ResponseTemplate::new(502))
            .expect(1)
            .mount(&server)
            .await;
    }
    for (result, name) in writes(&client, ID).await.into_iter().zip(METHODS) {
        let err = result.unwrap_err();
        let api = err.api().unwrap();
        assert_eq!(api.method, name);
        assert_eq!((api.http_status, api.attempt), (502, 1));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

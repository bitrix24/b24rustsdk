#![cfg(feature = "typed")]

use bitrix24::typed::crm::requisites::banks::BankRequisite;
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use bitrix24::{Client, Error, Id, Result, Retry};
use serde_json::{json, Value};
use std::time::Duration;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V3: &str = "/rest/api/1/test/";
const OWNERS: [(&str, &str, Id); 2] = [
    ("company", "companyId", Id(12)),
    ("contact", "contactId", Id(27)),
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

async fn banks(
    client: &Client,
    owner: &str,
    id: Id,
    params: &ListParams,
) -> Result<Vec<BankRequisite>> {
    let api = client.crm().requisite_directory();
    match owner {
        "company" => api.company_banks(id, params).await,
        "contact" => api.contact_banks(id, params).await,
        _ => unreachable!(),
    }
}

fn route(kind: &str) -> String {
    format!("crm.{kind}.list")
}

async fn reply(server: &MockServer, kind: &str, body: Value, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}{}", route(kind))))
        .and(header("content-type", "application/json"))
        .and(body_json(body))
        .respond_with(response)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn success(result: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"result":result}))
}

fn select(keys: &[&str]) -> ListParams {
    ListParams {
        select: Some(keys.iter().map(|key| (*key).to_owned()).collect()),
        ..Default::default()
    }
}

#[tokio::test]
async fn directory_preserves_groups_owner_keys_sort_priority_and_raw() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisite_directory();
    let group = json!({"type":"filter","logic":"or","conditions":[
        ["ownerTypeId","=",4],["ownerTypeId","=",3]
    ]});
    let params = ListParams {
        filter: Some(vec![json!(["id", ">", 0]), group.clone()]),
        order: Order(vec![Sort::desc("ownerId"), Sort::asc("id")]),
        pagination: Some(Pagination {
            limit: Some(2),
            offset: Some(8),
            page: None,
        }),
        ..select(&[
            "id",
            "ownerTypeId",
            "ownerId",
            "presetId",
            "active",
            "inn",
            "companyTitle",
            "future",
        ])
    };
    reply(&server, "requisite", json!({
        "filter":[["id",">",0], group],
        "select":["id","ownerTypeId","ownerId","presetId","active","inn","companyTitle","future"],
        "order":{"ownerId":"desc","id":"asc"},
        "pagination":{"limit":2,"offset":8}
    }), success(json!({"items":[
        {"id":10,"ownerId":"27","ownerTypeId":3,"presetId":2,"active":false,"inn":null},
        {"id":"11","ownerId":12,"ownerTypeId":"4","presetId":"1","active":true,
         "inn":"0001","companyTitle":"Mock","future":{"value":"kept"}}
    ]}))).await;
    let rows = api.list(&params).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].owner_id, Some(Id(27)));
    assert_eq!(rows[0].owner_type_id, Some(Id(3)));
    assert_eq!(rows[0].active, Some(false));
    assert_eq!(rows[0].inn, None);
    assert_eq!(rows[1].id, Some(Id(11)));
    assert_eq!(rows[1].owner_type_id, Some(Id(4)));
    assert_eq!(rows[1].preset_id, Some(Id(1)));
    assert_eq!(rows[1].company_title.as_deref(), Some("Mock"));
    assert_eq!(rows[1].inn.as_deref(), Some("0001"));
    assert_eq!(
        bitrix24::unwrap_key(&rows[1].raw, "future").unwrap().get(),
        r#"{"value":"kept"}"#
    );
    assert!(!format!("{rows:?}").contains("kept"));
    let requests = server.received_requests().await.unwrap();
    let body = std::str::from_utf8(&requests[0].body).unwrap();
    assert!(body.contains(r#""order":{"ownerId":"desc","id":"asc"}"#));

    reply(
        &server,
        "requisite",
        json!({"select":["inn"]}),
        success(json!({"items":[{"inn":null}]})),
    )
    .await;
    let rows = api.list(&select(&["inn"])).await.unwrap();
    assert_eq!(rows[0].id, None);
    assert_eq!(rows[0].raw.get(), r#"{"inn":null}"#);
}

#[tokio::test]
async fn owner_banks_use_one_flat_filter_and_can_span_requisites() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let params = ListParams {
        order: Order(vec![Sort::desc("bankName"), Sort::asc("id")]),
        pagination: Some(Pagination {
            limit: Some(4),
            offset: Some(0),
            page: None,
        }),
        ..select(&[
            "id",
            "requisiteId",
            "name",
            "bankName",
            "bankAccountNumber",
            "bik",
        ])
    };
    for (owner, key, id) in OWNERS {
        let kind = format!("{owner}.bankrequisite");
        reply(&server, &kind, json!({
            "filter":[key,"=",id],
            "select":["id","requisiteId","name","bankName","bankAccountNumber","bik"],
            "order":{"bankName":"desc","id":"asc"},
            "pagination":{"limit":4,"offset":0}
        }), success(json!({"items":[
            {"id":"8","requisiteId":101,"name":"A","bankName":"Mock","bankAccountNumber":"00008","bik":"001","future":true},
            {"id":9,"requisiteId":"102","name":"B","bankName":null,"bankAccountNumber":null}
        ]}))).await;
        let rows = banks(&client, owner, id, &params).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, Some(Id(8)));
        assert_eq!(rows[0].requisite_id, Some(Id(101)));
        assert_eq!(rows[0].bank_account_number.as_deref(), Some("00008"));
        assert_eq!(rows[0].bik.as_deref(), Some("001"));
        assert_eq!(
            bitrix24::unwrap_key(&rows[0].raw, "future").unwrap().get(),
            "true"
        );
        assert!(!format!("{rows:?}").contains("00008"));
        assert_eq!(rows[1].requisite_id, Some(Id(102)));
        assert_eq!(rows[1].bank_name, None);
        assert_eq!(rows[1].bank_account_number, None);
        assert!(params.filter.is_none());
        let requests = server.received_requests().await.unwrap();
        let body = std::str::from_utf8(&requests.last().unwrap().body).unwrap();
        assert!(body.contains(r#""order":{"bankName":"desc","id":"asc"}"#));

        reply(
            &server,
            &kind,
            json!({"filter":[key,"=",id],"select":["bankName"]}),
            success(json!({"items":[{"bankName":null}]})),
        )
        .await;
        let rows = banks(&client, owner, id, &select(&["bankName"]))
            .await
            .unwrap();
        assert_eq!(rows[0].id, None);
        assert_eq!(rows[0].requisite_id, None);
    }
}

#[tokio::test]
async fn v1_fails_before_validation_or_http_for_each_route() {
    let server = MockServer::start().await;
    let client = client(&server, "/rest/1/test/");
    let params = ListParams::default();
    assert!(matches!(
        client.crm().requisite_directory().list(&params).await,
        Err(Error::V1Unsupported(method)) if method == route("requisite")
    ));
    for (owner, _, _) in OWNERS {
        assert!(matches!(
            banks(&client, owner, Id(0), &params).await,
            Err(Error::V1Unsupported(method)) if method == route(&format!("{owner}.bankrequisite"))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_fields_filters_and_pagination_fail_locally() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisite_directory();
    for params in [
        ListParams {
            pagination: Some(Pagination {
                page: Some(1),
                ..Default::default()
            }),
            ..Default::default()
        },
        ListParams {
            pagination: Some(Pagination {
                limit: Some(0),
                ..Default::default()
            }),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::asc("id"), Sort::desc("id")]),
            ..Default::default()
        },
        select(&["companyId"]),
        select(&["contactId"]),
    ] {
        assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
        for (owner, _, id) in OWNERS {
            assert!(matches!(
                banks(&client, owner, id, &params).await,
                Err(Error::Params(_))
            ));
        }
    }
    for params in [
        select(&["addresses"]),
        select(&["bankRequisites.id"]),
        ListParams {
            order: Order(vec![Sort::asc("name")]),
            ..Default::default()
        },
        ListParams {
            filter: Some(vec![json!("ownerId"), json!("="), json!(1)]),
            ..Default::default()
        },
        ListParams {
            filter: Some(vec![json!(["companyId", "=", 1])]),
            ..Default::default()
        },
        ListParams {
            filter: Some(vec![
                json!({"type":"filter","conditions":[["ownerTypeId","in",[3,2]]]}),
            ]),
            ..Default::default()
        },
    ] {
        assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
    }
    for (owner, key, id) in OWNERS {
        assert!(matches!(
            banks(&client, owner, Id(0), &ListParams::default()).await,
            Err(Error::Params(_))
        ));
        for params in [
            ListParams {
                filter: Some(vec![json!([key, "=", id])]),
                ..Default::default()
            },
            ListParams {
                filter: Some(vec![]),
                ..Default::default()
            },
            ListParams {
                order: Order(vec![Sort::desc("requisiteId")]),
                ..Default::default()
            },
            ListParams {
                order: Order(vec![Sort::asc(key)]),
                ..Default::default()
            },
        ] {
            assert!(matches!(
                banks(&client, owner, id, &params).await,
                Err(Error::Params(_))
            ));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_group_types_fail_at_any_depth_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisite_directory();
    for kind in [
        Value::Null,
        json!(""),
        json!("FILTER"),
        json!("or"),
        json!(false),
        json!(1),
        json!([]),
        json!({}),
    ] {
        let bad = json!({"type":kind,"logic":"or","conditions":[["id","=",1],["id","=",2]]});
        let nested =
            json!({"type":"filter","logic":"and","conditions":[["ownerTypeId","=",3],bad]});
        for group in [bad, nested] {
            let params = ListParams {
                filter: Some(vec![group]),
                ..Default::default()
            };
            assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn groups_can_omit_type_at_any_depth_without_changing_the_request() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisite_directory();
    let group = json!({"logic":"or","conditions":[
        ["id","=",1],
        {"logic":"and","conditions":[["ownerTypeId","=",3],["id",">",2]]}
    ]});
    reply(
        &server,
        "requisite",
        json!({"filter":[group]}),
        success(json!({"items":[]})),
    )
    .await;
    let params = ListParams {
        filter: Some(vec![group]),
        ..Default::default()
    };
    assert!(api.list(&params).await.unwrap().is_empty());
}

#[tokio::test]
async fn owner_type_operands_must_match_the_operator_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisite_directory();
    for condition in [
        json!(["ownerTypeId", "in", 4]),
        json!(["ownerTypeId", "between", [3]]),
        json!(["ownerTypeId", "between", [3, 4, 4]]),
        json!(["ownerTypeId", "between", 4]),
        json!(["ownerTypeId", "in", []]),
        json!(["ownerTypeId", "in", [3, "4"]]),
        json!(["ownerTypeId", "=", [4]]),
        json!(["ownerTypeId", ">", [3, 4]]),
        json!({"type":"filter","conditions":[["ownerTypeId","in",3]]}),
    ] {
        let params = ListParams {
            filter: Some(vec![condition]),
            ..Default::default()
        };
        assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn owner_type_comparisons_lists_and_ranges_keep_their_wire_shape() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisite_directory();
    for condition in [
        json!(["ownerTypeId", ">=", 3]),
        json!(["ownerTypeId", "in", [4]]),
        json!(["ownerTypeId", "between", [3, 4]]),
        json!({"type":"filter","logic":"or","conditions":[["ownerTypeId",[3,4]],["ownerTypeId","=",3]]}),
    ] {
        reply(
            &server,
            "requisite",
            json!({"filter":[condition]}),
            success(json!({"items":[]})),
        )
        .await;
        let params = ListParams {
            filter: Some(vec![condition]),
            ..Default::default()
        };
        assert!(api.list(&params).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn bank_name_is_required_in_the_default_projection_for_both_owners() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let params = ListParams::default();
    for (owner, key, id) in OWNERS {
        let kind = format!("{owner}.bankrequisite");
        let body = json!({"filter":[key,"=",id]});
        let valid = json!({"id":1,"requisiteId":2,"name":"Main","bankName":null});
        reply(
            &server,
            &kind,
            body.clone(),
            success(json!({"items":[valid]})),
        )
        .await;
        let rows = banks(&client, owner, id, &params).await.unwrap();
        assert_eq!(rows[0].name.as_deref(), Some("Main"));
        assert_eq!(rows[0].bank_name, None);

        for row in [
            json!({"id":3,"requisiteId":2}),
            json!({"id":3,"requisiteId":2,"name":null}),
            json!({"id":3,"requisiteId":2,"name":""}),
            json!({"id":3,"requisiteId":2,"name":"   "}),
        ] {
            reply(
                &server,
                &kind,
                body.clone(),
                success(json!({"items":[valid,row]})),
            )
            .await;
            assert!(matches!(
                banks(&client, owner, id, &params).await,
                Err(Error::Protocol(_))
            ));
        }
    }
}

#[tokio::test]
async fn every_route_rejects_malformed_pages_and_invalid_identities() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisite_directory();
    let params = ListParams::default();
    for result in [
        json!([]),
        json!([[]]),
        json!({"item":{"id":1}}),
        json!({"items":null}),
        json!({"items":{}}),
        json!({"items":[null]}),
        json!({"items":[[]]}),
        json!({"items":[[1]]}),
        json!({"items":[{}]}),
        json!({"items":[{"id":1,"requisiteId":2,"name":"A"},{"id":0,"requisiteId":2,"name":"B"}]}),
        json!({"items":[{"id":-1,"requisiteId":2,"name":"A"}]}),
    ] {
        reply(&server, "requisite", json!({}), success(result.clone())).await;
        assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
        for (owner, key, id) in OWNERS {
            reply(
                &server,
                &format!("{owner}.bankrequisite"),
                json!({"filter":[key,"=",id]}),
                success(result.clone()),
            )
            .await;
            assert!(matches!(
                banks(&client, owner, id, &params).await,
                Err(Error::Protocol(_))
            ));
        }
    }
    for row in [
        json!({"id":1,"ownerTypeId":2}),
        json!({"id":1,"ownerId":0}),
        json!({"id":1,"presetId":"0"}),
        json!({"id":1,"inn":123}),
    ] {
        reply(
            &server,
            "requisite",
            json!({}),
            success(json!({"items":[row]})),
        )
        .await;
        assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
    }
    for field in ["id", "ownerId", "ownerTypeId", "presetId"] {
        reply(
            &server,
            "requisite",
            json!({"select":[field]}),
            success(json!({"items":[{}]})),
        )
        .await;
        assert!(matches!(
            api.list(&select(&[field])).await,
            Err(Error::Protocol(_))
        ));
    }
    for (owner, key, id) in OWNERS {
        let kind = format!("{owner}.bankrequisite");
        for row in [
            json!({"id":1,"name":"A"}),
            json!({"id":1,"requisiteId":0,"name":"A"}),
            json!({"id":1,"requisiteId":2,"name":"A","bankAccountNumber":123}),
        ] {
            reply(
                &server,
                &kind,
                json!({"filter":[key,"=",id]}),
                success(json!({"items":[row]})),
            )
            .await;
            assert!(matches!(
                banks(&client, owner, id, &params).await,
                Err(Error::Protocol(_))
            ));
        }
        for field in ["id", "requisiteId", "name", "bankName"] {
            let row = if field == "bankName" {
                json!([])
            } else {
                json!({})
            };
            reply(
                &server,
                &kind,
                json!({"filter":[key,"=",id],"select":[field]}),
                success(json!({"items":[row]})),
            )
            .await;
            assert!(matches!(
                banks(&client, owner, id, &select(&[field])).await,
                Err(Error::Protocol(_))
            ));
        }
    }
}

#[tokio::test]
async fn every_route_retries_502_and_accepts_an_empty_page() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisite_directory();
    let params = ListParams::default();
    for response in [
        ResponseTemplate::new(502),
        success(json!({"items":[{"id":1}]})),
    ] {
        reply(&server, "requisite", json!({}), response).await;
    }
    assert_eq!(api.list(&params).await.unwrap()[0].id, Some(Id(1)));
    reply(
        &server,
        "requisite",
        json!({}),
        success(json!({"items":[]})),
    )
    .await;
    assert!(api.list(&params).await.unwrap().is_empty());
    for (owner, key, id) in OWNERS {
        for response in [ResponseTemplate::new(502), success(json!({"items":[]}))] {
            reply(
                &server,
                &format!("{owner}.bankrequisite"),
                json!({"filter":[key,"=",id]}),
                response,
            )
            .await;
        }
        assert!(banks(&client, owner, id, &params).await.unwrap().is_empty());
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 7);
}

#[tokio::test]
async fn access_denial_is_final_and_zero_timeout_sends_nothing() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let expired = client.with_call_timeout(Duration::ZERO);
    let params = ListParams::default();
    let denied = ResponseTemplate::new(403).set_body_json(json!({
        "error":{"code":"ACCESS_DENIED","message":"Unavailable"}
    }));
    reply(&server, "requisite", json!({}), denied.clone()).await;
    let error = client
        .crm()
        .requisite_directory()
        .list(&params)
        .await
        .unwrap_err();
    assert!(error.is_code("ACCESS_DENIED"));
    assert!(matches!(
        expired.crm().requisite_directory().list(&params).await,
        Err(Error::CallTimeout { attempts: 0, .. })
    ));
    for (owner, key, id) in OWNERS {
        reply(
            &server,
            &format!("{owner}.bankrequisite"),
            json!({"filter":[key,"=",id]}),
            denied.clone(),
        )
        .await;
        let error = banks(&client, owner, id, &params).await.unwrap_err();
        assert!(error.is_code("ACCESS_DENIED"));
        assert!(matches!(
            banks(&expired, owner, id, &params).await,
            Err(Error::CallTimeout { attempts: 0, .. })
        ));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

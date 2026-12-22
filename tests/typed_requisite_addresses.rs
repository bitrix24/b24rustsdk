#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::requisites::{
    addresses::{AddressFields, AddressGetParams, AddressId},
    Owner,
};
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const OWNERS: [Owner; 2] = [Owner::Company, Owner::Contact];
const V3: &str = "/rest/api/1/test/";
const KEY: AddressId = AddressId {
    requisite_id: Id(42),
    type_id: Id(6),
};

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

fn name(owner: Owner, action: &str) -> String {
    let kind = match owner {
        Owner::Company => "company",
        Owner::Contact => "contact",
    };
    format!("crm.{kind}.requisite.address.{action}")
}

async fn reply(server: &MockServer, owner: Owner, action: &str, body: Value, result: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}{}", name(owner, action))))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn fields() -> AddressFields {
    AddressFields {
        city: Some("Example".into()),
        ..Default::default()
    }
}

fn key_body() -> Value {
    json!({"requisiteId":42,"typeId":6})
}

fn list_body() -> Value {
    json!({"filter":[["requisiteId","=",42]]})
}

#[tokio::test]
async fn default_reads_request_all_fields_for_each_owner_and_preserve_raw() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let record = json!({
        "requisiteId":"42","typeId":6,"address1":"Test street","address2":"",
        "city":"Example","postalCode":"00123","region":"Central","province":"Western",
        "country":"Exampleland","countryCode":"XX","future":{"value":"private-marker"}
    });
    for owner in OWNERS {
        let api = client.crm().requisites(owner);
        reply(&server, owner, "get", key_body(), json!({"item":record})).await;
        let row = api.address_get(&AddressGetParams::new(KEY)).await.unwrap();
        assert_eq!((row.requisite_id, row.type_id), (Some(Id(42)), Some(Id(6))));
        assert_eq!(row.address1.as_deref(), Some("Test street"));
        assert_eq!(row.address2.as_deref(), Some(""));
        assert_eq!(row.postal_code.as_deref(), Some("00123"));
        assert_eq!(row.country_code.as_deref(), Some("XX"));
        assert_eq!(
            serde_json::from_str::<Value>(row.raw.get()).unwrap(),
            record
        );
        assert!(!format!("{row:?}").contains("private-marker"));

        reply(
            &server,
            owner,
            "list",
            list_body(),
            json!({"items":[record,{"requisiteId":42,"typeId":"1","region":null}]}),
        )
        .await;
        let rows = api.address_list(Id(42), &Default::default()).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].province.as_deref(), Some("Western"));
        assert_eq!(rows[1].type_id, Some(Id(1)));
        assert!(rows[1].region.is_none() && rows[1].city.is_none());
        reply(&server, owner, "list", list_body(), json!({"items":[]})).await;
        assert!(api
            .address_list(Id(42), &Default::default())
            .await
            .unwrap()
            .is_empty());
    }
}

#[tokio::test]
async fn selected_rows_can_omit_keys_and_list_preserves_filter_and_sort_priority() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let group =
        json!({"type":"filter","logic":"or","conditions":[["typeId","=",1],["typeId","=",6]]});
    let params = ListParams {
        select: Some(vec!["typeId".into(), "city".into()]),
        filter: Some(vec![group.clone()]),
        order: Order(vec![Sort::desc("typeId"), Sort::asc("city")]),
        pagination: Some(Pagination {
            limit: Some(1000),
            offset: Some(0),
            page: None,
        }),
    };
    for owner in OWNERS {
        let api = client.crm().requisites(owner);
        let get = AddressGetParams {
            id: KEY,
            select: Some(vec!["city".into()]),
        };
        reply(
            &server,
            owner,
            "get",
            json!({"requisiteId":42,"typeId":6,"select":["city"]}),
            json!({"item":{"city":"Example"}}),
        )
        .await;
        let row = api.address_get(&get).await.unwrap();
        assert_eq!(row.city.as_deref(), Some("Example"));
        assert_eq!((row.type_id, row.requisite_id), (None, None));
        reply(
            &server,
            owner,
            "list",
            json!({
                "filter":[["requisiteId","=",42],group], "select":["typeId","city"],
                "order":{"typeId":"desc","city":"asc"}, "pagination":{"limit":1000,"offset":0}
            }),
            json!({"items":[{"typeId":"6","city":"Example"},{"typeId":1,"city":""}]}),
        )
        .await;
        let rows = api.address_list(Id(42), &params).await.unwrap();
        assert_eq!(rows[0].type_id, Some(Id(6)));
        assert_eq!(rows[0].requisite_id, None);
        assert_eq!(rows[1].city.as_deref(), Some(""));
        let requests = server.received_requests().await.unwrap();
        let body = std::str::from_utf8(&requests.last().unwrap().body).unwrap();
        assert!(body.contains(r#""order":{"typeId":"desc","city":"asc"}"#));
    }
    assert_eq!(params.filter, Some(vec![group]));
}

#[tokio::test]
async fn both_owners_use_a_nested_key_on_create_and_a_flat_key_on_update_and_delete() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let mut create = fields();
    create.extra.insert("city".into(), Value::Null);
    create.extra.insert("postalCode".into(), json!("00123"));
    create.extra.insert("future".into(), json!({"code":1}));
    let mut patch = AddressFields {
        address2: Some("".into()),
        ..Default::default()
    };
    patch.extra.insert("region".into(), Value::Null);
    for owner in OWNERS {
        let api = client.crm().requisites(owner);
        reply(&server,owner,"add",json!({"fields":{
            "requisiteId":42,"typeId":6,"city":"Example","postalCode":"00123","future":{"code":1}
        }}),json!({"id":{"requisiteId":42,"typeId":"6"}})).await;
        let id = api.address_add(KEY, &create).await.unwrap();
        assert_eq!(id, KEY);
        let flag = owner == Owner::Company;
        reply(
            &server,
            owner,
            "update",
            json!({"requisiteId":42,"typeId":6,"fields":{"address2":"","region":null}}),
            json!({"result":flag}),
        )
        .await;
        assert_eq!(api.address_update(id, &patch).await.unwrap(), flag);
        reply(&server, owner, "delete", key_body(), json!({"result":flag})).await;
        assert_eq!(api.address_delete(id).await.unwrap(), flag);
    }
}

async fn failures(client: &Client, owner: Owner, key: AddressId) -> [(&'static str, Error); 5] {
    let api = client.crm().requisites(owner);
    [
        (
            "get",
            api.address_get(&AddressGetParams::new(key))
                .await
                .unwrap_err(),
        ),
        (
            "list",
            api.address_list(key.requisite_id, &Default::default())
                .await
                .unwrap_err(),
        ),
        ("add", api.address_add(key, &fields()).await.unwrap_err()),
        (
            "update",
            api.address_update(key, &fields()).await.unwrap_err(),
        ),
        ("delete", api.address_delete(key).await.unwrap_err()),
    ]
}

#[tokio::test]
async fn version_precedes_positive_id_checks_for_both_owners() {
    let server = MockServer::start().await;
    let v1 = client(&server, "/rest/1/test/");
    let v3 = client(&server, V3);
    let invalid = AddressId::new(Id(0), Id(6));
    for owner in OWNERS {
        for (action, err) in failures(&v1, owner, invalid).await {
            assert!(matches!(err, Error::V1Unsupported(method) if method == name(owner, action)));
        }
        for (_, err) in failures(&v3, owner, invalid).await {
            assert!(matches!(err, Error::Params(_)));
        }
        let api = v3.crm().requisites(owner);
        let key = AddressId::new(Id(42), Id(0));
        for error in [
            api.address_get(&AddressGetParams::new(key))
                .await
                .unwrap_err(),
            api.address_add(key, &fields()).await.unwrap_err(),
            api.address_update(key, &fields()).await.unwrap_err(),
            api.address_delete(key).await.unwrap_err(),
        ] {
            assert!(matches!(error, Error::Params(_)));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn list_rejects_repeated_scope_invalid_pagination_and_duplicate_sort_keys() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisites(Owner::Contact);
    for condition in [
        json!(["requisiteId", "=", 42]),
        json!({"type":"filter","logic":"or","conditions":[{"conditions":[["requisiteId","=",9]]}]}),
    ] {
        let params = ListParams {
            filter: Some(vec![condition]),
            ..Default::default()
        };
        assert!(matches!(
            api.address_list(Id(42), &params).await,
            Err(Error::Params(_))
        ));
    }
    for (page, limit) in [(None, 0), (None, 1001), (Some(1), 1)] {
        let params = ListParams {
            pagination: Some(Pagination {
                page,
                limit: Some(limit),
                offset: None,
            }),
            ..Default::default()
        };
        assert!(matches!(
            api.address_list(Id(42), &params).await,
            Err(Error::Params(_))
        ));
    }
    let duplicate = ListParams {
        order: Order(vec![Sort::asc("city"), Sort::desc("city")]),
        ..Default::default()
    };
    assert!(matches!(
        api.address_list(Id(42), &duplicate).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn write_fields_cannot_substitute_keys_or_bypass_address_validation() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisites(Owner::Company);
    for (key, value) in [
        ("typeId", json!(1)),
        ("requisiteId", json!(9)),
        ("postalCode", json!(12)),
        ("id", Value::Null),
    ] {
        let mut invalid = fields();
        invalid.extra.insert(key.into(), value);
        assert!(matches!(
            api.address_add(KEY, &invalid).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            api.address_update(KEY, &invalid).await,
            Err(Error::Params(_))
        ));
    }
    let blank = AddressFields {
        city: Some(" ".into()),
        ..Default::default()
    };
    assert!(matches!(
        api.address_add(KEY, &blank).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        api.address_add(KEY, &Default::default()).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        api.address_update(KEY, &Default::default()).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn reads_reject_wrong_wrappers_and_broken_or_mismatched_keys() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let owner = Owner::Company;
    let api = client.crm().requisites(owner);
    for result in [
        Value::Null,
        key_body(),
        json!([key_body()]),
        json!({"item":[]}),
        json!({"item":null}),
        json!({"item":{"requisiteId":42,"typeId":1}}),
        json!({"item":{"requisiteId":"43","typeId":6}}),
        json!({"item":{"requisiteId":42}}),
        json!({"item":{"typeId":6}}),
        json!({"item":{"requisiteId":42,"typeId":6,"postalCode":123}}),
    ] {
        reply(&server, owner, "get", key_body(), result).await;
        assert!(matches!(
            api.address_get(&AddressGetParams::new(KEY)).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!([]),
        json!([[key_body()]]),
        json!({"items":{}}),
        json!({"items":[[]]}),
        json!({"items":[null]}),
        json!({"items":[{"requisiteId":42,"typeId":0}]}),
        json!({"items":[{"requisiteId":"41","typeId":"6"}]}),
        json!({"items":[{"typeId":6}]}),
        json!({"items":[{"requisiteId":42}]}),
    ] {
        reply(&server, owner, "list", list_body(), result).await;
        assert!(matches!(
            api.address_list(Id(42), &Default::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    let selected = ListParams {
        select: Some(vec!["typeId".into()]),
        ..Default::default()
    };
    for row in [
        json!({"city":"Example"}),
        json!({"typeId":6,"requisiteId":9}),
    ] {
        reply(
            &server,
            owner,
            "list",
            json!({"filter":[["requisiteId","=",42]],"select":["typeId"]}),
            json!({"items":[row]}),
        )
        .await;
        assert!(matches!(
            api.address_list(Id(42), &selected).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn creation_requires_an_exact_composite_key_and_writes_require_nested_booleans() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let owner = Owner::Contact;
    let api = client.crm().requisites(owner);
    for result in [
        Value::Null,
        key_body(),
        json!([key_body()]),
        json!({"id":42}),
        json!({"id":[42,6]}),
        json!({"id":{"typeId":6}}),
        json!({"id":{"requisiteId":42}}),
        json!({"id":{"requisiteId":0,"typeId":6}}),
        json!({"id":{"requisiteId":42,"typeId":"0"}}),
        json!({"id":{"requisiteId":41,"typeId":6}}),
        json!({"id":{"requisiteId":42,"typeId":1}}),
        json!({"id":key_body(),"result":false}),
    ] {
        reply(
            &server,
            owner,
            "add",
            json!({"fields":{"requisiteId":42,"typeId":6,"city":"Example"}}),
            result,
        )
        .await;
        assert!(matches!(
            api.address_add(KEY, &fields()).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!(true),
        json!([true]),
        json!({}),
        json!({"result":1}),
        json!({"result":"true"}),
        json!({"result":null}),
    ] {
        reply(
            &server,
            owner,
            "update",
            json!({"requisiteId":42,"typeId":6,"fields":{"city":"Example"}}),
            result.clone(),
        )
        .await;
        reply(&server, owner, "delete", key_body(), result).await;
        assert!(matches!(
            api.address_update(KEY, &fields()).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(
            api.address_delete(KEY).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn only_reads_retry_502_for_each_owner() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for owner in OWNERS {
        for (action, attempts) in [
            ("get", 2),
            ("list", 2),
            ("add", 1),
            ("update", 1),
            ("delete", 1),
        ] {
            Mock::given(method("POST"))
                .and(path(format!("{V3}{}", name(owner, action))))
                .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
                .expect(attempts)
                .mount(&server)
                .await;
        }
        for (action, err) in failures(&client, owner, KEY).await {
            let api = err.api().unwrap();
            assert_eq!(api.http_status, 502);
            assert_eq!(
                api.attempt,
                if matches!(action, "get" | "list") {
                    2
                } else {
                    1
                }
            );
        }
    }
}

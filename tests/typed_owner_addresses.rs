#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::{
    owner_addresses::{Address, AddressFields, ListParams},
    requisites::Owner,
};
use bitrix24::typed::restv3::{Order, Pagination, Sort};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const OWNERS: [(Owner, &str, &str, &str); 2] = [
    (Owner::Company, "company", "companyId", "contactId"),
    (Owner::Contact, "contact", "contactId", "companyId"),
];
const V3: &str = "/rest/api/1/test/";
const OWNER_ID: Id = Id(17);
const ADDRESS_ID: Id = Id(42);
const LEGAL: Id = Id(6);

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

async fn reply(
    server: &MockServer,
    kind: &str,
    action: &str,
    body: Value,
    response: ResponseTemplate,
) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}crm.{kind}.address.{action}")))
        .and(body_json(body))
        .respond_with(response)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn ok(result: Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"result":result}))
}

fn address(key: &str) -> Value {
    json!({
        "id":"42", (key):17, "typeId":6, "requisiteId":"83",
        "address1":"Sample 1", "address2":"", "city":"Test City", "postalCode":"00001",
        "region":"", "province":"", "country":"", "countryCode":"",
        "future": {"active":false, "count":0}
    })
}

fn fields() -> AddressFields {
    AddressFields {
        city: Some("Test City".into()),
        ..Default::default()
    }
}

#[tokio::test]
async fn reads_retry_and_keep_all_fields_and_original_json() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key, _) in OWNERS {
        let api = client.crm().addresses(owner);
        let raw = address(key).to_string().replace(":", ": ");
        let get = json!({"id":42});
        reply(
            &server,
            kind,
            "get",
            get.clone(),
            ResponseTemplate::new(502),
        )
        .await;
        reply(
            &server,
            kind,
            "get",
            get,
            ResponseTemplate::new(200).set_body_raw(
                format!(r#"{{"result":{{"item":{raw}}}}}"#),
                "application/json",
            ),
        )
        .await;
        let row = api.get(ADDRESS_ID).await.unwrap();
        assert_eq!(
            (row.id, row.type_id, row.requisite_id),
            (ADDRESS_ID, LEGAL, Id(83))
        );
        assert_eq!((row.owner, row.owner_id), (owner, OWNER_ID));
        assert_eq!(row.address1, "Sample 1");
        assert_eq!(row.address2, "");
        assert_eq!(row.postal_code, "00001");
        assert_eq!(row.city, "Test City");
        assert_eq!(row.extra.len(), 1);
        assert_eq!(row.extra["future"], json!({"active":false, "count":0}));
        assert_eq!(row.raw.get(), raw);
        assert_eq!(format!("{row:?}"), "Address { .. }");

        let body = json!({"filter":[[key,"=",17],["typeId","=",6]],
            "order":{"typeId":"desc","id":"asc"},"pagination":{"limit":2,"offset":0}});
        reply(
            &server,
            kind,
            "list",
            body.clone(),
            ResponseTemplate::new(502),
        )
        .await;
        reply(
            &server,
            kind,
            "list",
            body,
            ok(json!({"items":[address(key)]})),
        )
        .await;
        let params = ListParams {
            type_id: Some(LEGAL),
            order: Order(vec![Sort::desc("typeId"), Sort::asc("id")]),
            pagination: Some(Pagination {
                limit: Some(2),
                offset: Some(0),
                page: None,
            }),
            ..ListParams::new(OWNER_ID)
        };
        let rows = api.list(&params).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].owner, owner);
        assert_eq!(rows[0].id, ADDRESS_ID);
        assert_eq!(rows[0].extra, row.extra);
        let requests = server.received_requests().await.unwrap();
        let body = std::str::from_utf8(&requests.last().unwrap().body).unwrap();
        assert!(body.contains(r#""order":{"typeId":"desc","id":"asc"}"#));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 8);
}

#[tokio::test]
async fn one_owner_can_span_requisites_and_an_empty_page_is_distinct_from_an_error() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key, _) in OWNERS {
        let api = client.crm().addresses(owner);
        let mut params = ListParams::new(OWNER_ID);
        let mut second = address(key);
        second["id"] = json!(43);
        second["typeId"] = json!("11");
        second["requisiteId"] = json!(90);
        let filter = json!([[key, "=", 17]]);
        reply(
            &server,
            kind,
            "list",
            json!({"filter":filter}),
            ok(json!({"items":[address(key),second]})),
        )
        .await;
        let rows = api.list(&params).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(
            (rows[1].id, rows[1].type_id, rows[1].requisite_id),
            (Id(43), Id(11), Id(90))
        );

        params.pagination = Some(Pagination {
            page: Some(2),
            limit: Some(2),
            offset: None,
        });
        let body = json!({"filter":filter,"pagination":{"page":2,"limit":2}});
        reply(&server, kind, "list", body.clone(), ok(json!({"items":[]}))).await;
        assert!(api.list(&params).await.unwrap().is_empty());
        let code = "BITRIX_REST_V3_EXCEPTION_ENTITYNOTFOUNDEXCEPTION";
        reply(
            &server,
            kind,
            "list",
            body,
            ResponseTemplate::new(400)
                .set_body_json(json!({"error":{"code":code,"message":"Missing owner"}})),
        )
        .await;
        assert!(api.list(&params).await.unwrap_err().is_code(code));
    }
}

#[tokio::test]
async fn writes_use_single_ids_and_preserve_partial_updates_and_false() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key, _) in OWNERS {
        let api = client.crm().addresses(owner);
        let mut new = AddressFields {
            postal_code: Some("00000".into()),
            country: Some("Example".into()),
            country_code: Some("EX".into()),
            ..fields()
        };
        new.extra.insert("city".into(), json!("ignored"));
        new.extra.insert("future".into(), json!(false));
        new.extra.insert("index".into(), json!(0));
        reply(
            &server,
            kind,
            "add",
            json!({"fields":{
                (key):17,"typeId":6,"city":"Test City","postalCode":"00000","country":"Example",
                "countryCode":"EX","future":false,"index":0
            }}),
            ok(json!({"id":"42"})),
        )
        .await;
        let id = api.add(OWNER_ID, LEGAL, &new).await.unwrap();
        assert_eq!(id, ADDRESS_ID);
        let patch = AddressFields {
            address2: Some(String::new()),
            ..Default::default()
        };
        reply(
            &server,
            kind,
            "update",
            json!({"id":42,"fields":{"address2":""}}),
            ok(json!({"result":false})),
        )
        .await;
        assert!(!api.update(id, &patch).await.unwrap());
        reply(
            &server,
            kind,
            "update",
            json!({"id":42,"fields":{}}),
            ok(json!({"result":true})),
        )
        .await;
        assert!(api.update(id, &AddressFields::default()).await.unwrap());
        reply(
            &server,
            kind,
            "delete",
            json!({"id":42}),
            ok(json!({"result":false})),
        )
        .await;
        assert!(!api.delete(id).await.unwrap());
    }
}

#[tokio::test]
async fn each_documented_type_accepts_a_single_text_field_including_zero() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().addresses(Owner::Company);
    let mut input = AddressFields::default();
    input.extra.insert("address2".into(), json!("0"));
    for type_id in [1, 4, 6, 9, 11] {
        let body = json!({"fields":{"companyId":17,"typeId":type_id,"address2":"0"}});
        reply(
            &server,
            "company",
            "add",
            body,
            ok(json!({"id":100+type_id})),
        )
        .await;
        assert_eq!(
            api.add(OWNER_ID, Id(type_id), &input).await.unwrap(),
            Id(100 + type_id)
        );
    }
}

#[tokio::test]
async fn ambiguous_writes_are_never_replayed() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key, _) in OWNERS {
        let api = client.crm().addresses(owner);
        for (action, body) in [
            (
                "add",
                json!({"fields":{(key):17,"typeId":6,"city":"Test City"}}),
            ),
            ("update", json!({"id":42,"fields":{"city":"Test City"}})),
            ("delete", json!({"id":42})),
        ] {
            reply(&server, kind, action, body, ResponseTemplate::new(502)).await;
        }
        for error in [
            api.add(OWNER_ID, LEGAL, &fields()).await.unwrap_err(),
            api.update(ADDRESS_ID, &fields()).await.unwrap_err(),
            api.delete(ADDRESS_ID).await.unwrap_err(),
        ] {
            let e = error.api().unwrap();
            assert_eq!((e.http_status, e.attempt), (502, 1));
        }
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 6);
}

#[tokio::test]
async fn version_precedes_positive_id_checks_on_all_routes() {
    let server = MockServer::start().await;
    for base in ["/rest/1/test/", V3] {
        let client = client(&server, base);
        for (owner, kind, _, _) in OWNERS {
            let api = client.crm().addresses(owner);
            for (action, err) in [
                ("get", api.get(Id(0)).await.unwrap_err()),
                ("list", api.list(&ListParams::new(Id(0))).await.unwrap_err()),
                ("add", api.add(Id(0), LEGAL, &fields()).await.unwrap_err()),
                ("update", api.update(Id(0), &fields()).await.unwrap_err()),
                ("delete", api.delete(Id(0)).await.unwrap_err()),
            ] {
                if base == V3 {
                    assert!(matches!(err, Error::Params(_)));
                } else {
                    let expected = format!("crm.{kind}.address.{action}");
                    assert!(matches!(err, Error::V1Unsupported(name) if name == expected));
                }
            }
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_filters_order_pagination_and_writes_fail_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, _, _, _) in OWNERS {
        let api = client.crm().addresses(owner);
        for type_id in [Id(0), Id(2)] {
            let mut params = ListParams::new(OWNER_ID);
            params.type_id = Some(type_id);
            assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
            assert!(matches!(
                api.add(OWNER_ID, type_id, &fields()).await,
                Err(Error::Params(_))
            ));
        }
        for order in [
            Order(vec![Sort::asc("requisiteId")]),
            Order(vec![Sort::desc("id"), Sort::asc("id")]),
            Order(vec![Sort::desc("city")]),
        ] {
            let params = ListParams {
                order,
                ..ListParams::new(OWNER_ID)
            };
            assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
        }
        for pagination in [
            Pagination {
                limit: Some(0),
                ..Default::default()
            },
            Pagination {
                page: Some(0),
                ..Default::default()
            },
        ] {
            let mut params = ListParams::new(OWNER_ID);
            params.pagination = Some(pagination);
            assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
        }
        for input in [
            AddressFields::default(),
            AddressFields {
                city: Some("  ".into()),
                ..Default::default()
            },
            AddressFields {
                country_code: Some("EX".into()),
                ..Default::default()
            },
            AddressFields {
                country_code: Some("EX".into()),
                ..fields()
            },
        ] {
            assert!(matches!(
                api.add(OWNER_ID, LEGAL, &input).await,
                Err(Error::Params(_))
            ));
        }
        for key in [
            "id",
            "typeId",
            "requisiteId",
            "companyId",
            "contactId",
            "ownerId",
            "ownerTypeId",
            "TYPE_ID",
            "CompanyID",
            "postalCode",
            "address1",
            "countryCode",
            "",
        ] {
            let mut input = fields();
            input.extra.insert(key.into(), json!(0));
            assert!(matches!(
                api.add(OWNER_ID, LEGAL, &input).await,
                Err(Error::Params(_))
            ));
            assert!(matches!(
                api.update(ADDRESS_ID, &input).await,
                Err(Error::Params(_))
            ));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn every_documented_field_is_required_and_duplicate_ids_are_rejected() {
    let row = address("companyId");
    assert_eq!(
        serde_json::from_value::<Address>(row.clone()).unwrap().id,
        ADDRESS_ID
    );
    for key in row.as_object().unwrap().keys().filter(|k| *k != "future") {
        let mut partial = row.clone();
        partial.as_object_mut().unwrap().remove(key);
        assert!(
            serde_json::from_value::<Address>(partial.clone()).is_err(),
            "{key}"
        );
        partial[key] = Value::Null;
        assert!(serde_json::from_value::<Address>(partial).is_err(), "{key}");
    }
    let duplicate = row.to_string().replacen('{', r#"{"id":77,"#, 1);
    assert!(serde_json::from_str::<Address>(&duplicate).is_err());
}

#[tokio::test]
async fn reads_reject_bad_shapes_wrong_owners_conflicting_ids_and_incomplete_rows() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key, other) in OWNERS {
        let api = client.crm().addresses(owner);
        let mut invalid = vec![
            json!([address(key)]),
            json!({}),
            json!({"item":[]}),
            json!({"item":address(other)}),
            json!({"item":address(key),"result":false}),
            json!({"item":{"id":42, (key):17,"typeId":6,"requisiteId":83}}),
        ];
        for (name, value) in [
            ("id", json!(99)),
            ("id", json!(0)),
            ("typeId", json!(0)),
            (key, json!("0")),
            ("requisiteId", json!(0)),
            (other, json!(17)),
            (other, Value::Null),
            ("countryCode", Value::Null),
            ("postalCode", json!(123)),
        ] {
            let mut row = address(key);
            row[name] = value;
            invalid.push(json!({"item":row}));
        }
        for result in invalid {
            reply(&server, kind, "get", json!({"id":42}), ok(result)).await;
            assert!(matches!(api.get(ADDRESS_ID).await, Err(Error::Protocol(_))));
        }

        let mut wrong_owner = address(key);
        wrong_owner[key] = json!(18);
        let mut different_id = address(key);
        different_id["id"] = json!(99);
        let mut different_type = address(key);
        different_type["typeId"] = json!(4);
        for result in [
            json!([]),
            json!({}),
            json!({"items":null}),
            json!({"items":{}}),
            json!({"items":[],"result":false}),
            json!({"items":[address(key),{}]}),
            json!({"items":[address(other)]}),
            json!({"items":[wrong_owner]}),
            json!({"items":[address(key),different_id]}),
            json!({"items":[address(key),different_type]}),
        ] {
            reply(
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
        let mut params = ListParams::new(OWNER_ID);
        params.type_id = Some(LEGAL);
        reply(
            &server,
            kind,
            "list",
            json!({"filter":[[key,"=",17],["typeId","=",6]]}),
            ok(json!({"items":[different_type]})),
        )
        .await;
        assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn writes_reject_wrong_wrappers_composite_ids_and_conflicting_status() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, key, _) in OWNERS {
        let api = client.crm().addresses(owner);
        for result in [
            json!(42),
            json!([42]),
            json!({"item":{"id":42}}),
            json!({"id":0}),
            json!({"id":{"requisiteId":83,"typeId":6}}),
            json!({"id":42,"result":false}),
            json!({"id":42,"item":{"id":43}}),
        ] {
            reply(
                &server,
                kind,
                "add",
                json!({"fields":{(key):17,"typeId":6,"city":"Test City"}}),
                ok(result),
            )
            .await;
            assert!(matches!(
                api.add(OWNER_ID, LEGAL, &fields()).await,
                Err(Error::Protocol(_))
            ));
        }
        for result in [
            json!([true]),
            json!(true),
            json!({"result":0}),
            json!({"result":"false"}),
            json!({"result":true,"id":99}),
            json!({"result":false,"id":"99"}),
            json!({}),
        ] {
            reply(
                &server,
                kind,
                "update",
                json!({"id":42,"fields":{}}),
                ok(result.clone()),
            )
            .await;
            reply(&server, kind, "delete", json!({"id":42}), ok(result)).await;
            assert!(matches!(
                api.update(ADDRESS_ID, &AddressFields::default()).await,
                Err(Error::Protocol(_))
            ));
            assert!(matches!(
                api.delete(ADDRESS_ID).await,
                Err(Error::Protocol(_))
            ));
        }
    }
}

#[tokio::test]
async fn update_and_delete_accept_matching_ids_and_unknown_metadata() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind, _, _) in OWNERS {
        let api = client.crm().addresses(owner);
        for (id, expected) in [(json!(42), true), (json!("42"), false)] {
            let result = json!({
                "result":expected,"id":id,"futureMeta":{"count":0,"visible":false}
            });
            reply(
                &server,
                kind,
                "update",
                json!({"id":42,"fields":{"city":"Test City"}}),
                ok(result.clone()),
            )
            .await;
            reply(&server, kind, "delete", json!({"id":42}), ok(result)).await;
            assert_eq!(api.update(ADDRESS_ID, &fields()).await.unwrap(), expected);
            assert_eq!(api.delete(ADDRESS_ID).await.unwrap(), expected);
        }
    }
}

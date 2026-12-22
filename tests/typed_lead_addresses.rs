#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::lead_addresses::{DirectoryAddress, LeadAddress, LeadAddressFields};
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V3: &str = "/rest/api/1/test/";
const LEAD: Id = Id(42);
const GET: &str = "crm.lead.address.get";
const SET: &str = "crm.lead.address.set";
const DELETE: &str = "crm.lead.address.delete";
const LIST: &str = "crm.address.list";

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

async fn reply(server: &MockServer, route: &str, body: Value, result: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}{route}")))
        .and(header("content-type", "application/json"))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn empty_address() -> Value {
    json!({
        "address1":"","address2":"","city":"","postalCode":"",
        "region":"","province":"","country":"","countryCode":""
    })
}

fn clear_city() -> LeadAddressFields {
    LeadAddressFields {
        city: Some(String::new()),
        ..Default::default()
    }
}

fn select(keys: &[&str]) -> ListParams {
    ListParams {
        select: Some(keys.iter().map(|s| (*s).to_owned()).collect()),
        ..Default::default()
    }
}

#[tokio::test]
async fn lead_get_uses_only_the_lead_id_and_keeps_empty_strings_and_raw() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().lead_addresses();
    let item = json!({
        "address1":"Test street","address2":"","city":"Example","postalCode":"00123",
        "region":"Central","province":"Northern","country":"Exampleland","countryCode":"XX",
        "extension":{"note":"private-marker","flag":false,"number":0}
    });
    reply(&server, GET, json!({"id":42}), json!({"item":item})).await;
    let address: LeadAddress = api.get(LEAD).await.unwrap();
    assert_eq!(address.address1.as_deref(), Some("Test street"));
    assert_eq!(address.address2.as_deref(), Some(""));
    assert_eq!(address.city.as_deref(), Some("Example"));
    assert_eq!(address.postal_code.as_deref(), Some("00123"));
    assert_eq!(address.region.as_deref(), Some("Central"));
    assert_eq!(address.province.as_deref(), Some("Northern"));
    assert_eq!(address.country.as_deref(), Some("Exampleland"));
    assert_eq!(address.country_code.as_deref(), Some("XX"));
    assert_eq!(
        serde_json::from_str::<Value>(address.raw.get()).unwrap(),
        item
    );
    assert_eq!(format!("{address:?}"), "LeadAddress { .. }");

    reply(
        &server,
        GET,
        json!({"id":42}),
        json!({"item":empty_address()}),
    )
    .await;
    let empty = api.get(LEAD).await.unwrap();
    assert_eq!(empty.city.as_deref(), Some(""));
    assert_eq!(empty.country_code.as_deref(), Some(""));
}

#[tokio::test]
async fn lead_writes_are_partial_accept_a_clear_and_return_the_exact_boolean() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().lead_addresses();
    let mut patch = LeadAddressFields {
        address1: Some("Test street".into()),
        postal_code: Some("00101".into()),
        country_code: Some("XX".into()),
        ..clear_city()
    };
    patch.extra.insert("city".into(), json!("overridden"));
    patch.extra.insert("region".into(), json!("North"));
    reply(
        &server,
        SET,
        json!({"id":42,"fields":{
            "address1":"Test street","postalCode":"00101","countryCode":"XX","city":"",
            "region":"North"
        }}),
        json!({"result":true}),
    )
    .await;
    assert!(api.set(LEAD, &patch).await.unwrap());
    reply(
        &server,
        SET,
        json!({"id":42,"fields":{"city":""}}),
        json!({"result":false}),
    )
    .await;
    assert!(!api.set(LEAD, &clear_city()).await.unwrap());
    for flag in [false, true] {
        reply(&server, DELETE, json!({"id":42}), json!({"result":flag})).await;
        assert_eq!(api.delete(LEAD).await.unwrap(), flag);
    }
}

#[tokio::test]
async fn unsupported_extra_reaches_the_server_and_preserves_the_api_error() {
    const CODE: &str = "BITRIX_REST_V3_EXCEPTION_UNKNOWNDTOPROPERTYEXCEPTION";
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let mut patch = clear_city();
    patch
        .extra
        .insert("future".into(), json!({"visible":false,"number":0}));
    Mock::given(method("POST"))
        .and(path(format!("{V3}{SET}")))
        .and(body_json(json!({"id":42,"fields":{
            "city":"","future":{"visible":false,"number":0}
        }})))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error":{"code":CODE,"message":"Unknown field future in AddressDto"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let err = client
        .crm()
        .lead_addresses()
        .set(LEAD, &patch)
        .await
        .unwrap_err();
    assert!(err.is_code(CODE));
    assert_eq!(err.api().unwrap().http_status, 400);
}

#[tokio::test]
async fn documented_contact_page_allows_zero_requisites_with_or_without_owner_projection() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let params = ListParams {
        filter: Some(vec![
            json!(["ownerTypeId", "=", 3]),
            json!(["id", ">", 100]),
        ]),
        order: Order(vec![Sort::asc("id")]),
        pagination: Some(Pagination {
            limit: Some(50),
            ..Default::default()
        }),
        ..select(&[
            "id",
            "typeId",
            "ownerTypeId",
            "ownerId",
            "requisiteId",
            "address1",
            "city",
        ])
    };
    reply(&server, LIST, json!({
        "filter":[["ownerTypeId","=",3],["id",">",100]],
        "select":["id","typeId","ownerTypeId","ownerId","requisiteId","address1","city"],
        "order":{"id":"asc"},"pagination":{"limit":50}
    }), json!({"items":[
        {"id":101,"typeId":1,"ownerTypeId":3,"ownerId":113,"requisiteId":0,"address1":"","city":""},
        {"id":103,"typeId":1,"ownerTypeId":3,"ownerId":115,"requisiteId":0,"address1":"","city":""}
    ]})).await;
    let rows = client.crm().address_list(&params).await.unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].owner_type_id, Some(Id(3)));
    assert_eq!(rows[0].owner_id, Some(Id(113)));
    assert!(rows.iter().all(|row| row.requisite_id == Some(Id(0))));

    let partial = ListParams {
        filter: Some(vec![json!(["ownerTypeId", [3, 4]])]),
        ..select(&["requisiteId"])
    };
    reply(
        &server,
        LIST,
        json!({"filter":[["ownerTypeId",[3,4]]],"select":["requisiteId"]}),
        json!({"items":[{"requisiteId":0}]}),
    )
    .await;
    let row = client.crm().address_list(&partial).await.unwrap().remove(0);
    assert_eq!(row.requisite_id, Some(Id(0)));
    assert_eq!(row.owner_type_id, None);
}

#[tokio::test]
async fn projected_rows_keep_exact_and_constraints_inside_or_branches() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let params = ListParams {
        filter: Some(vec![
            json!(["id", 101]),
            json!({"logic":"or","conditions":[["id",102],["ownerId",42]]}),
        ]),
        ..select(&["ownerId"])
    };
    let body = json!({"select":["ownerId"], "filter":[
        ["id",101],{"logic":"or","conditions":[["id",102],["ownerId",42]]}
    ]});
    reply(
        &server,
        LIST,
        body.clone(),
        json!({"items":[{"ownerId":41}]}),
    )
    .await;
    assert!(matches!(
        client.crm().address_list(&params).await,
        Err(Error::Protocol(_))
    ));
    reply(&server, LIST, body, json!({"items":[{"ownerId":42}]})).await;
    let row = client.crm().address_list(&params).await.unwrap().remove(0);
    assert_eq!(row.id, None);
    assert_eq!(row.owner_id, Some(LEAD));
}

#[tokio::test]
async fn projected_rows_must_allow_one_common_member_of_an_in_filter() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    // The wire request retains duplicates and order. Only the local lookup is sorted.
    let filter = vec![
        json!(["id", "in", [103, 101, 103]]),
        json!({"logic":"or","conditions":[["id",102],["ownerId",42]]}),
    ];
    let body = json!({"select":["ownerId"],"filter":filter});
    let params = ListParams {
        filter: Some(filter),
        ..select(&["ownerId"])
    };
    reply(
        &server,
        LIST,
        body.clone(),
        json!({"items":[{"ownerId":41}]}),
    )
    .await;
    assert!(matches!(
        client.crm().address_list(&params).await,
        Err(Error::Protocol(_))
    ));
    reply(&server, LIST, body, json!({"items":[{"ownerId":42}]})).await;
    let row = client.crm().address_list(&params).await.unwrap().remove(0);
    assert_eq!(row.id, None);
    assert_eq!(row.owner_id, Some(LEAD));
}

#[tokio::test]
async fn directory_export_keeps_distinct_keys_zero_requisite_and_nontrivial_filters() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let group = json!({"logic":"or","conditions":[
        ["ownerTypeId",1], {"type":"filter","logic":"and","conditions":[
            ["ownerTypeId",[3,4]],["typeId","in",[1,6]]
        ]}
    ]});
    let params = ListParams {
        filter: Some(vec![
            json!(["id", ">", 0]),
            json!(["ownerId", "between", [40, 45]]),
            group.clone(),
        ]),
        order: Order(vec![Sort::asc("id")]),
        pagination: Some(Pagination {
            limit: Some(3),
            offset: Some(0),
            page: None,
        }),
        ..select(&[
            "id",
            "ownerTypeId",
            "ownerId",
            "typeId",
            "requisiteId",
            "city",
            "postalCode",
        ])
    };
    let rows = json!([
        {"id":"101","ownerTypeId":1,"ownerId":"42","typeId":1,"requisiteId":"0","city":"",
         "postalCode":"00101","future":{"flag":false,"code":0}},
        {"id":102,"ownerTypeId":"3","ownerId":42,"typeId":1,"requisiteId":21,
         "city":"Example","postalCode":""},
        {"id":103,"ownerTypeId":4,"ownerId":43,"typeId":"6","requisiteId":"23",
         "city":"Test","postalCode":"00404"}
    ]);
    reply(
        &server,
        LIST,
        json!({
            "select":["id","ownerTypeId","ownerId","typeId","requisiteId","city","postalCode"],
            "filter":[["id",">",0],["ownerId","between",[40,45]],group],
            "order":{"id":"asc"},"pagination":{"limit":3,"offset":0}
        }),
        json!({"items":rows}),
    )
    .await;
    let page: Vec<DirectoryAddress> = client.crm().address_list(&params).await.unwrap();
    assert_eq!(page.len(), 3);
    assert_eq!(page[0].id, Some(Id(101)));
    assert_eq!(page[0].owner_type_id, Some(Id(1)));
    assert_eq!(page[0].owner_id, Some(LEAD));
    assert_eq!(page[0].requisite_id, Some(Id(0)));
    assert_eq!(page[0].city.as_deref(), Some(""));
    assert_eq!(page[0].postal_code.as_deref(), Some("00101"));
    assert_eq!(page[1].owner_type_id, Some(Id(3)));
    assert_eq!(page[1].requisite_id, Some(Id(21)));
    assert_eq!(page[2].type_id, Some(Id(6)));
    assert_eq!(page[2].country_code, None);
    assert_eq!(
        serde_json::from_str::<Value>(page[0].raw.get()).unwrap(),
        rows[0]
    );
    assert_eq!(format!("{:?}", page[1]), "DirectoryAddress { .. }");
}

#[tokio::test]
async fn directory_default_projection_page_offset_and_empty_page() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    reply(&server, LIST, json!({}), json!({"items":[{"id":"15"}]})).await;
    let row = crm
        .address_list(&ListParams::default())
        .await
        .unwrap()
        .remove(0);
    assert_eq!(row.id, Some(Id(15)));
    assert_eq!(row.owner_id, None);

    let params = ListParams {
        order: Order(vec![Sort::desc("id")]),
        pagination: Some(Pagination {
            page: Some(2),
            limit: Some(25),
            offset: None,
        }),
        ..select(&["city"])
    };
    reply(
        &server,
        LIST,
        json!({"order":{"id":"desc"},"select":["city"],
        "pagination":{"page":2,"limit":25}}),
        json!({"items":[{"city":""}]}),
    )
    .await;
    let row = crm.address_list(&params).await.unwrap().remove(0);
    assert_eq!(row.id, None);
    assert_eq!(row.city.as_deref(), Some(""));

    let offset = ListParams {
        pagination: Some(Pagination {
            offset: Some(50),
            ..Default::default()
        }),
        ..Default::default()
    };
    reply(
        &server,
        LIST,
        json!({"pagination":{"offset":50}}),
        json!({"items":[]}),
    )
    .await;
    assert!(crm.address_list(&offset).await.unwrap().is_empty());
}

#[tokio::test]
async fn v1_fails_before_parameter_validation_for_each_method() {
    let server = MockServer::start().await;
    let client = client(&server, "/rest/1/test/");
    let api = client.crm().lead_addresses();
    assert!(matches!(
        api.get(Id(0)).await,
        Err(Error::V1Unsupported(GET))
    ));
    assert!(matches!(
        api.set(Id(0), &Default::default()).await,
        Err(Error::V1Unsupported(SET))
    ));
    assert!(matches!(
        api.delete(Id(0)).await,
        Err(Error::V1Unsupported(DELETE))
    ));
    assert!(matches!(
        client.crm().address_list(&select(&["wrong"])).await,
        Err(Error::V1Unsupported(LIST))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn lead_rejects_invalid_ids_keys_and_fields_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().lead_addresses();
    assert!(matches!(api.get(Id(0)).await, Err(Error::Params(_))));
    assert!(matches!(api.delete(Id(0)).await, Err(Error::Params(_))));
    assert!(matches!(
        api.set(Id(0), &clear_city()).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        api.set(LEAD, &Default::default()).await,
        Err(Error::Params(_))
    ));
    for key in [
        "id",
        "leadId",
        "ownerTypeId",
        "ownerId",
        "typeId",
        "requisiteId",
        "contactId",
        "companyId",
        " ID ",
        "",
    ] {
        let mut fields = clear_city();
        fields.extra.insert(key.into(), json!(1));
        assert!(matches!(
            api.set(LEAD, &fields).await,
            Err(Error::Params(_))
        ));
    }
    for (key, v) in [
        ("city", json!(null)),
        ("postalCode", json!(0)),
        ("region", json!(false)),
        ("future", json!("X")),
    ] {
        let mut fields = LeadAddressFields::default();
        fields.extra.insert(key.into(), v);
        assert!(matches!(
            api.set(LEAD, &fields).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn directory_rejects_invalid_projection_order_and_pagination_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    for params in [
        select(&["contactId"]),
        select(&["companyId"]),
        select(&["leadId"]),
        select(&["entityTypeId"]),
        select(&["city", ""]),
        ListParams {
            order: Order(vec![Sort::asc("typeId")]),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::asc("id"), Sort::desc("id")]),
            ..Default::default()
        },
        ListParams {
            pagination: Some(Pagination {
                page: Some(0),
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
    ] {
        assert!(matches!(
            crm.address_list(&params).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn directory_checks_filter_groups_operands_and_conflicting_exact_ids_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for condition in [
        json!("id"),
        json!(["ownerId"]),
        json!(["ownerId", 0]),
        json!(["city", "=", "Example"]),
        json!(["requisiteId", 1]),
        json!(["id", "??", 5]),
        json!(["id", "in", []]),
        json!(["id", "in", 1]),
        json!(["typeId", "=", [1]]),
        json!(["typeId", "between", [1]]),
        json!(["ownerTypeId", "=", 2]),
        json!(["ownerTypeId", "=", "3"]),
        json!(["ownerTypeId", "in", [1, 3, 8]]),
        json!(["ownerId", "=", false]),
        json!({"type":null,"conditions":[["id",1]]}),
        json!({"logic":"xor","conditions":[["id",1]]}),
        json!({"conditions":[]}),
        json!({"logic":"or","conditions":[["id",1],{"conditions":[["companyId",2]]}]}),
        json!({"conditions":[["ownerId","=",42],["ownerId","=",41]]}),
        json!({"conditions":[["id",[101,103]],["id","between",[102,102]]]}),
        json!({"conditions":[["id",[101,103]],["id","!=",101],["id","!=",103]]}),
    ] {
        let params = ListParams {
            filter: Some(vec![condition]),
            ..Default::default()
        };
        assert!(matches!(
            client.crm().address_list(&params).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn get_requires_the_full_lead_shape_and_rejects_foreign_keys() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().lead_addresses();
    let mut missing = empty_address();
    missing.as_object_mut().unwrap().remove("province");
    for result in [
        json!(null),
        json!([]),
        json!({}),
        json!({"items":[]}),
        json!({"item":[]}),
        json!({"item":{}}),
        json!({"item":missing}),
        json!({"item":empty_address(),"result":false}),
        json!({"id":41,"item":empty_address()}),
    ] {
        reply(&server, GET, json!({"id":42}), result).await;
        assert!(matches!(api.get(LEAD).await, Err(Error::Protocol(_))));
    }
    for (key, value) in [
        ("id", json!(42)),
        ("requisiteId", json!(0)),
        ("typeId", json!(1)),
        ("companyId", json!(42)),
        ("leadId", json!(41)),
        ("ownerId", json!(41)),
        ("ownerTypeId", json!(3)),
        ("countryCode", json!(null)),
        ("city", json!(false)),
    ] {
        let mut item = empty_address();
        item[key] = value;
        reply(&server, GET, json!({"id":42}), json!({"item":item})).await;
        assert!(matches!(api.get(LEAD).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn writes_require_a_nested_boolean_and_reject_contradictory_echoes() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().lead_addresses();
    for result in [
        json!(false),
        json!([true]),
        json!({"result":1}),
        json!({"result":null}),
        json!({"item":true}),
        json!({"result":true,"id":"41"}),
        json!({"result":true,"items":[]}),
        json!({"result":false,"ownerTypeId":3}),
    ] {
        reply(
            &server,
            SET,
            json!({"id":42,"fields":{"city":""}}),
            result.clone(),
        )
        .await;
        assert!(matches!(
            api.set(LEAD, &clear_city()).await,
            Err(Error::Protocol(_))
        ));
        reply(&server, DELETE, json!({"id":42}), result).await;
        assert!(matches!(api.delete(LEAD).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn invalid_page_or_one_bad_row_fails_the_entire_list() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    for result in [
        json!([]),
        json!(false),
        json!({}),
        json!({"item":[]}),
        json!({"items":null}),
        json!({"items":{}}),
        json!({"items":[[]]}),
        json!({"items":[],"result":false}),
        json!({"items":[],"item":{}}),
        json!({"items":[{}]}),
        json!({"items":[{"id":1},{"id":0}]}),
        json!({"items":[{"id":null}]}),
        json!({"items":[{"id":1,"city":false}]}),
        json!({"items":[{"id":1,"typeId":0}]}),
        json!({"items":[{"id":1,"ownerId":0}]}),
        json!({"items":[{"id":1,"ownerTypeId":2}]}),
        json!({"items":[{"id":1,"ownerTypeId":1,"requisiteId":9}]}),
    ] {
        reply(&server, LIST, json!({}), result).await;
        assert!(matches!(
            crm.address_list(&Default::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    for key in [
        "id",
        "typeId",
        "ownerTypeId",
        "ownerId",
        "requisiteId",
        "city",
    ] {
        for item in [json!({}), json!({(key):null})] {
            reply(
                &server,
                LIST,
                json!({"select":[key]}),
                json!({"items":[item]}),
            )
            .await;
            assert!(matches!(
                crm.address_list(&select(&[key])).await,
                Err(Error::Protocol(_))
            ));
        }
    }
}

#[tokio::test]
async fn directory_rejects_ids_that_contradict_the_filter_even_on_partial_rows() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (condition, row) in [
        (json!(["id", ">", 100]), json!({"id":100})),
        (json!(["ownerId", "=", 42]), json!({"id":101,"ownerId":41})),
        (
            json!(["typeId", "between", [1, 6]]),
            json!({"id":101,"typeId":9}),
        ),
        (
            json!(["ownerTypeId", [3, 4]]),
            json!({"id":101,"ownerTypeId":1,"requisiteId":0}),
        ),
        (json!(["ownerTypeId", 1]), json!({"id":101,"requisiteId":2})),
        (
            json!({"logic":"or","conditions":[["ownerId",42],["typeId",1]]}),
            json!({"id":101,"ownerId":41,"typeId":6}),
        ),
    ] {
        reply(
            &server,
            LIST,
            json!({"filter":[condition]}),
            json!({"items":[row]}),
        )
        .await;
        let params = ListParams {
            filter: Some(vec![condition]),
            ..Default::default()
        };
        assert!(matches!(
            client.crm().address_list(&params).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn only_reads_retry_an_ambiguous_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().lead_addresses();
    for (route, attempts) in [(GET, 2), (LIST, 2), (SET, 1), (DELETE, 1)] {
        Mock::given(method("POST"))
            .and(path(format!("{V3}{route}")))
            .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
            .expect(attempts)
            .mount(&server)
            .await;
    }
    for (err, attempts) in [
        (api.get(LEAD).await.unwrap_err(), 2),
        (
            client
                .crm()
                .address_list(&Default::default())
                .await
                .unwrap_err(),
            2,
        ),
        (api.set(LEAD, &clear_city()).await.unwrap_err(), 1),
        (api.delete(LEAD).await.unwrap_err(), 1),
    ] {
        let failure = err.api().unwrap();
        assert_eq!(failure.http_status, 502);
        assert_eq!(failure.attempt, attempts);
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 6);
}

#[tokio::test]
async fn access_denied_is_not_an_empty_page() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    Mock::given(path(format!("{V3}{LIST}")))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({
            "error":{"code":"BITRIX_REST_V3_EXCEPTION_ACCESSDENIEDEXCEPTION","message":"Denied"}
        })))
        .expect(1)
        .mount(&server)
        .await;
    let err = client
        .crm()
        .address_list(&ListParams::default())
        .await
        .unwrap_err();
    assert!(err.is_code("BITRIX_REST_V3_EXCEPTION_ACCESSDENIEDEXCEPTION"));
}

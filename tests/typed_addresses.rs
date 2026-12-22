#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::addresses::{
    AddressFields, AddressKey, EntityTypeId, ListParams, Order, Sort, REQUISITE,
};
use bitrix24::{Client, ClientBuilder, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

fn builder(server: &MockServer, v3: bool) -> ClientBuilder {
    let base = if v3 {
        "/rest/api/1/test/"
    } else {
        "/rest/1/test/"
    };
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
        })
}

fn client(server: &MockServer, v3: bool) -> Client {
    builder(server, v3).build().unwrap()
}

const TYPES: &str = "crm.enum.addresstype";
const FIELDS: &str = "crm.address.fields";
const LIST: &str = "crm.address.list";
const ADD: &str = "crm.address.add";
const UPDATE: &str = "crm.address.update";
const DELETE: &str = "crm.address.delete";

fn route(name: &str) -> String {
    format!("/rest/1/test/{name}.json")
}

async fn reply(server: &MockServer, name: &str, body: Value, response: Value) {
    Mock::given(method("POST"))
        .and(path(route(name)))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(response))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn key() -> AddressKey {
    AddressKey::new(Id(6), REQUISITE, Id(42))
}

fn fields() -> AddressFields {
    AddressFields {
        city: Some("Example".into()),
        ..Default::default()
    }
}

fn write_body() -> Value {
    json!({"fields":{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42,"CITY":"Example"}})
}

fn delete_body() -> Value {
    json!({"fields":{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42}})
}

#[tokio::test]
async fn field_map_and_type_array_keep_original_descriptors_and_nullable_codes() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    reply(
        &server,
        FIELDS,
        json!({}),
        json!({"result":{
            "TYPE_ID":{"type":"integer","isRequired":true,"isImmutable":true},
            "CITY":{"type":"string","title":"City","isMultiple":false,"settings":{"x":"marker"}},
            "ANCHOR_ID":{"type":"integer","isReadOnly":true}
        }}),
    )
    .await;
    let map = api.fields().await.unwrap();
    assert_eq!(map["TYPE_ID"].is_required, Some(true));
    assert_eq!(map["TYPE_ID"].is_immutable, Some(true));
    assert_eq!(map["ANCHOR_ID"].is_read_only, Some(true));
    assert_eq!(map["CITY"].field_type.as_deref(), Some("string"));
    assert!(map["CITY"].raw.get().contains("marker"));
    assert!(!format!("{map:?}").contains("marker"));

    reply(
        &server,
        TYPES,
        json!({}),
        json!({"result":[
            {"ID":6,"NAME":"Legal","SYMBOL_CODE":null,"SYMBOL_CODE_SHORT":null,"FUTURE":"marker"},
            {"ID":"11","NAME":"Delivery"}
        ]}),
    )
    .await;
    let types = api.types().await.unwrap();
    assert_eq!(types[0].id, Some(Id(6)));
    assert_eq!(types[0].name.as_deref(), Some("Legal"));
    assert!(types[0].symbol_code.is_none() && types[0].symbol_code_short.is_none());
    assert!(types[0].raw.get().contains("marker"));
    assert!(!format!("{types:?}").contains("marker"));
    assert_eq!(types[1].id, Some(Id(11)));
}

#[tokio::test]
async fn list_keeps_owner_distinct_from_anchor_location_and_unknown_fields() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let record = json!({
        "TYPE_ID":"6","ENTITY_TYPE_ID":"8","ENTITY_ID":42,
        "ADDRESS_1":"Example street","ADDRESS_2":"","CITY":"Example","POSTAL_CODE":"00123",
        "REGION":"Region","PROVINCE":"Province","COUNTRY":"Country","COUNTRY_CODE":null,
        "LOC_ADDR_ID":"91","ANCHOR_TYPE_ID":"4","ANCHOR_ID":23,"FUTURE":{"x":"marker"}
    });
    let mut params = ListParams {
        filter: Some(
            [
                ("=ANCHOR_TYPE_ID".into(), json!(4)),
                ("ANCHOR_ID".into(), json!(23)),
                ("@TYPE_ID".into(), json!([6, 11])),
                ("!%=CITY".into(), json!("Skip%")),
            ]
            .into_iter()
            .collect(),
        ),
        order: Order(vec![Sort::desc("TYPE_ID"), Sort::asc("ENTITY_ID")]),
        ..Default::default()
    };
    let mut body = json!({
        "filter":{"=ANCHOR_TYPE_ID":4,"ANCHOR_ID":23,"@TYPE_ID":[6,11],"!%=CITY":"Skip%"},
        "order":{"TYPE_ID":"DESC","ENTITY_ID":"ASC"}
    });
    let mut rows = vec![record.clone()];
    rows.extend((43..=91).map(|id| json!({"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":id})));
    reply(
        &server,
        LIST,
        body.clone(),
        json!({"result":rows,"next":"50","total":"51"}),
    )
    .await;
    let page = client.addresses().list(&params).await.unwrap();
    assert_eq!((page.next, page.total), (Some(50), Some(51)));
    let row = &page.addresses[0];
    assert_eq!(row.key(), Some(key()));
    assert_eq!(row.anchor_type_id, Some(EntityTypeId::COMPANY));
    assert_eq!(row.anchor_id, Some(Id(23)));
    assert_eq!(row.loc_addr_id, Some(Id(91)));
    assert_eq!(row.address1.as_deref(), Some("Example street"));
    assert_eq!(row.address2.as_deref(), Some(""));
    assert_eq!(row.postal_code.as_deref(), Some("00123"));
    assert!(row.country_code.is_none());
    assert_eq!(
        serde_json::from_str::<Value>(row.raw.get()).unwrap(),
        record
    );
    assert!(!format!("{page:?}").contains("marker"));
    let requests = server.received_requests().await.unwrap();
    let sent = std::str::from_utf8(&requests[0].body).unwrap();
    assert!(sent.contains(r#""order":{"TYPE_ID":"DESC","ENTITY_ID":"ASC"}"#));

    params.start = Some(i64::try_from(page.next.unwrap()).unwrap());
    body["start"] = json!(50);
    reply(
        &server,
        LIST,
        body,
        json!({
            "result":[{"TYPE_ID":"6","ENTITY_TYPE_ID":8,"ENTITY_ID":92}],"total":51
        }),
    )
    .await;
    let last = client.addresses().list(&params).await.unwrap();
    assert_eq!(last.addresses[0].entity_id, Some(Id(92)));
    assert_eq!((last.next, last.total), (None, Some(51)));

    reply(&server, LIST, json!({}), json!({"result":[],"total":0})).await;
    let empty = client
        .addresses()
        .list(&ListParams::default())
        .await
        .unwrap();
    assert!(empty.addresses.is_empty());
    assert_eq!((empty.next, empty.total), (None, Some(0)));
}

#[tokio::test]
async fn lookup_uses_all_three_key_fields_and_requires_a_stored_owner() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let params = ListParams::for_key(key()).unwrap();
    reply(
        &server,
        LIST,
        json!({"filter":{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42}}),
        json!({"result":[{"TYPE_ID":6,"ENTITY_TYPE_ID":"8","ENTITY_ID":"42"}]}),
    )
    .await;
    let page = client.addresses().list(&params).await.unwrap();
    assert_eq!(page.addresses[0].key(), Some(key()));
    let company = AddressKey::new(Id(6), EntityTypeId::COMPANY, Id(23));
    assert!(matches!(
        ListParams::for_key(company),
        Err(Error::Params(_))
    ));
}

#[tokio::test]
async fn list_only_requires_selected_key_parts_and_allows_skipping_count() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let params = ListParams {
        select: Some(vec!["TYPE_ID".into(), "CITY".into()]),
        start: Some(-1),
        ..Default::default()
    };
    let body = json!({"select":["TYPE_ID","CITY"],"start":-1});
    reply(
        &server,
        LIST,
        body.clone(),
        json!({"result":[{"TYPE_ID":"1","CITY":null}]}),
    )
    .await;
    let page = client.addresses().list(&params).await.unwrap();
    assert_eq!((page.next, page.total), (None, None));
    let row = &page.addresses[0];
    assert_eq!(row.type_id, Some(Id(1)));
    assert!(row.key().is_none() && row.city.is_none() && row.entity_id.is_none());
    for row in [
        json!({"CITY":"Example"}),
        json!({"TYPE_ID":null}),
        json!({"TYPE_ID":1,"ENTITY_ID":0}),
    ] {
        reply(&server, LIST, body.clone(), json!({"result":[row]})).await;
        assert!(matches!(
            client.addresses().list(&params).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn writes_put_the_full_key_in_fields_and_return_the_server_boolean() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    let input = AddressFields {
        address1: Some("Example street".into()),
        address2: Some("Office".into()),
        postal_code: Some("00123".into()),
        region: Some("Area".into()),
        province: Some("Province".into()),
        country: Some("Exampleland".into()),
        country_code: Some("EX".into()),
        extra: [
            ("CITY".into(), Value::Null),
            ("LOC_ADDR_ID".into(), json!("91")),
        ]
        .into_iter()
        .collect(),
        ..fields()
    };
    let body = json!({"fields":{
        "TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42,"CITY":"Example",
        "ADDRESS_1":"Example street","ADDRESS_2":"Office","POSTAL_CODE":"00123",
        "REGION":"Area","PROVINCE":"Province","COUNTRY":"Exampleland",
        "COUNTRY_CODE":"EX","LOC_ADDR_ID":"91"
    }});
    reply(&server, ADD, body, json!({"result":true})).await;
    assert!(api.add(key(), &input).await.unwrap());
    let change = AddressFields {
        address2: Some(String::new()),
        ..fields()
    };
    reply(
        &server,
        UPDATE,
        json!({"fields":{
            "TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42,"CITY":"Example","ADDRESS_2":""
        }}),
        json!({"result":true}),
    )
    .await;
    assert!(api.update(key(), &change).await.unwrap());
    reply(&server, DELETE, delete_body(), json!({"result":true})).await;
    assert!(api.delete(key()).await.unwrap());
    for action in [ADD, UPDATE] {
        reply(&server, action, write_body(), json!({"result":false})).await;
    }
    reply(&server, DELETE, delete_body(), json!({"result":false})).await;
    assert!(!api.add(key(), &fields()).await.unwrap());
    assert!(!api.update(key(), &fields()).await.unwrap());
    assert!(!api.delete(key()).await.unwrap());
}

type SetText = fn(&mut AddressFields, String);

const LIMITS: &[(&str, usize, SetText)] = &[
    ("ADDRESS_1", 1024, |f, s| f.address1 = Some(s)),
    ("ADDRESS_2", 1024, |f, s| f.address2 = Some(s)),
    ("CITY", 128, |f, s| f.city = Some(s)),
    ("REGION", 128, |f, s| f.region = Some(s)),
    ("PROVINCE", 128, |f, s| f.province = Some(s)),
    ("COUNTRY", 128, |f, s| f.country = Some(s)),
    ("COUNTRY_CODE", 100, |f, s| f.country_code = Some(s)),
    ("POSTAL_CODE", 16, |f, s| f.postal_code = Some(s)),
];

#[tokio::test]
async fn unicode_at_each_limit_is_sent_intact_after_merging_extra() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    let mut typed = AddressFields::default();
    let mut extra = AddressFields::default();
    let mut body = delete_body();
    for &(name, limit, set) in LIMITS {
        let text = "Я".repeat(limit - 1) + "📍";
        body["fields"][name] = json!(text);
        extra.extra.insert(name.into(), json!(text));
        // The typed value wins even if the shadowed value exceeds the limit.
        typed
            .extra
            .insert(name.into(), json!("x".repeat(limit + 1)));
        set(&mut typed, text);
    }
    for input in [&typed, &extra] {
        reply(&server, ADD, body.clone(), json!({"result":true})).await;
        assert!(api.add(key(), input).await.unwrap());
        reply(&server, UPDATE, body.clone(), json!({"result":true})).await;
        assert!(api.update(key(), input).await.unwrap());
    }
}

#[tokio::test]
async fn one_excess_character_in_typed_or_extra_fails_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    for &(name, limit, set) in LIMITS {
        // Supply a location so even COUNTRY_CODE has an otherwise valid add request.
        let mut typed = AddressFields {
            loc_addr_id: Some(Id(91)),
            ..Default::default()
        };
        let mut extra = typed.clone();
        typed.extra.insert(name.into(), json!("ok"));
        set(&mut typed, "Я".repeat(limit) + " ");
        extra
            .extra
            .insert(name.into(), json!("📍".repeat(limit + 1)));
        for input in [&typed, &extra] {
            for result in [api.add(key(), input).await, api.update(key(), input).await] {
                assert!(matches!(result, Err(Error::Params(message))
                    if message == format!("{name} exceeds {limit} characters")));
            }
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn location_can_supply_text_and_only_creation_accepts_legacy_owners() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    let location = AddressFields {
        loc_addr_id: Some(Id(91)),
        ..Default::default()
    };
    for owner in [
        EntityTypeId::LEAD,
        EntityTypeId::CONTACT,
        EntityTypeId::COMPANY,
    ] {
        let key = AddressKey::new(Id(1), owner, Id(23));
        let body =
            json!({"fields":{"TYPE_ID":1,"ENTITY_TYPE_ID":owner,"ENTITY_ID":23,"LOC_ADDR_ID":91}});
        reply(&server, ADD, body.clone(), json!({"result":true})).await;
        assert!(api.add(key, &location).await.unwrap());
        if owner == EntityTypeId::LEAD {
            reply(&server, UPDATE, body, json!({"result":true})).await;
            assert!(api.update(key, &location).await.unwrap());
            reply(
                &server,
                DELETE,
                json!({"fields":{"TYPE_ID":1,"ENTITY_TYPE_ID":1,"ENTITY_ID":23}}),
                json!({"result":true}),
            )
            .await;
            assert!(api.delete(key).await.unwrap());
        } else {
            assert!(matches!(
                api.update(key, &location).await,
                Err(Error::Params(_))
            ));
            assert!(matches!(api.delete(key).await, Err(Error::Params(_))));
        }
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 5);
}

#[tokio::test]
async fn v3_is_rejected_before_validation_or_http() {
    let server = MockServer::start().await;
    let client = client(&server, true);
    let api = client.addresses();
    let bad_key = AddressKey::new(Id(0), EntityTypeId::DEAL, Id(0));
    let params = ListParams {
        start: Some(-2),
        ..Default::default()
    };
    for (name, error) in [
        (FIELDS, api.fields().await.unwrap_err()),
        (TYPES, api.types().await.unwrap_err()),
        (LIST, api.list(&params).await.unwrap_err()),
        (
            ADD,
            api.add(bad_key, &Default::default()).await.unwrap_err(),
        ),
        (
            UPDATE,
            api.update(bad_key, &Default::default()).await.unwrap_err(),
        ),
        (DELETE, api.delete(bad_key).await.unwrap_err()),
    ] {
        assert!(matches!(error, Error::V3Unsupported(method) if method == name));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_keys_and_address_data_fail_before_http_even_through_extra() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    for key in [
        AddressKey::new(Id(0), REQUISITE, Id(42)),
        AddressKey::new(Id(6), EntityTypeId::new(0), Id(42)),
        AddressKey::new(Id(6), EntityTypeId::DEAL, Id(42)),
        AddressKey::new(Id(6), REQUISITE, Id(0)),
    ] {
        assert!(matches!(
            api.add(key, &fields()).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            api.update(key, &fields()).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(api.delete(key).await, Err(Error::Params(_))));
    }
    for input in [
        AddressFields::default(),
        AddressFields {
            loc_addr_id: Some(Id(0)),
            ..fields()
        },
    ] {
        assert!(matches!(
            api.add(key(), &input).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            api.update(key(), &input).await,
            Err(Error::Params(_))
        ));
    }
    for input in [
        AddressFields {
            city: Some("  ".into()),
            ..Default::default()
        },
        AddressFields {
            country_code: Some("EX".into()),
            ..Default::default()
        },
        AddressFields {
            address1: Some(String::new()),
            loc_addr_id: Some(Id(91)),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            api.add(key(), &input).await,
            Err(Error::Params(_))
        ));
    }
    for (name, value) in [
        ("ID", json!(1)),
        ("TYPE_ID", json!(2)),
        ("ENTITY_TYPE_ID", json!(3)),
        ("ENTITY_ID", Value::Null),
        (" entity_id ", json!(5)),
        ("typeId", json!(6)),
        ("ANCHOR_TYPE_ID", json!(4)),
        ("anchor_id", Value::Null),
        ("ANCHOR_ID", json!(9)),
        ("LOC_ADDR_ID", json!("0")),
        ("LOC_ADDR_ID", json!(1.2)),
        ("LOC_ADDR_ID", json!(false)),
        ("POSTAL_CODE", json!(123)),
        ("POSTAL_CODE", Value::Null),
        ("UNKNOWN", json!("extra")),
        ("COUNTRY_CODE", json!([])),
        ("address_1", json!("A")),
        (" ", json!("X")),
    ] {
        let mut input = fields();
        input.extra.insert(name.into(), value);
        assert!(
            matches!(api.add(key(), &input).await, Err(Error::Params(_))),
            "{name}"
        );
        assert!(
            matches!(api.update(key(), &input).await, Err(Error::Params(_))),
            "{name}"
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn list_rejects_unknown_filters_invalid_offset_and_duplicate_order_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    for params in [
        ListParams {
            filter: Some([("!@TYPE_ID".into(), json!(1))].into_iter().collect()),
            ..Default::default()
        },
        ListParams {
            start: Some(-2),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::asc("CITY"), Sort::desc("CITY")]),
            ..Default::default()
        },
        ListParams {
            filter: Some([("=ENTITTY_ID".into(), json!(1))].into_iter().collect()),
            ..Default::default()
        },
    ] {
        assert!(matches!(
            client.addresses().list(&params).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn malformed_maps_arrays_and_incomplete_default_keys_are_protocol_errors() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    for result in [
        Value::Null,
        json!([]),
        json!({"fields":{"CITY":{"type":"string"}}}),
        json!({"CITY":{}}),
        json!({"CITY":{"type":" "}}),
        json!({"":{"type":"integer"}}),
        json!({"CITY":{"type":"string","isReadOnly":"N"}}),
    ] {
        reply(&server, FIELDS, json!({}), json!({"result":result})).await;
        assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    }
    for result in [
        Value::Null,
        json!({"types":[]}),
        json!([[]]),
        json!([{"ID":0}]),
        json!([{"NAME":"Unknown"}]),
        json!([{"ID":"1","SYMBOL_CODE":false}]),
    ] {
        reply(&server, TYPES, json!({}), json!({"result":result})).await;
        assert!(matches!(api.types().await, Err(Error::Protocol(_))));
    }
    for envelope in [
        json!({}),
        json!({"result":null}),
        json!({"result":{"addresses":[]}}),
        json!({"result":[null]}),
        json!({"result":[[]]}),
        json!({"result":[{"ENTITY_TYPE_ID":8,"ENTITY_ID":42}]}),
        json!({"result":[{"TYPE_ID":6,"ENTITY_ID":42}]}),
        json!({"result":[{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ANCHOR_ID":42}]}),
        json!({"result":[{"TYPE_ID":0,"ENTITY_TYPE_ID":8,"ENTITY_ID":42}]}),
        json!({"result":[{"TYPE_ID":6,"ENTITY_TYPE_ID":2,"ENTITY_ID":42}]}),
        json!({"result":[{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":42,"CITY":7}]}),
        json!({"result":[],"next":-1}),
        json!({"result":[],"total":false}),
    ] {
        reply(&server, LIST, json!({}), envelope).await;
        assert!(matches!(
            api.list(&Default::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    for select in [vec![], vec!["*".to_string()]] {
        let params = ListParams {
            select: Some(select),
            ..Default::default()
        };
        reply(
            &server,
            LIST,
            json!(params),
            json!({"result":[{"CITY":"Example"}]}),
        )
        .await;
        assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn duplicate_identifiers_or_field_names_cannot_hide_conflicts() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    for (name, raw) in [
        (
            FIELDS,
            r#"{"result":{"CITY":{"type":"integer"},"CITY":{"type":"string"}}}"#,
        ),
        (TYPES, r#"{"result":[{"ID":1,"ID":2,"NAME":"Example"}]}"#),
        (
            LIST,
            r#"{"result":[{"TYPE_ID":6,"ENTITY_TYPE_ID":8,"ENTITY_ID":23,"ENTITY_ID":42}]}"#,
        ),
    ] {
        Mock::given(path(route(name)))
            .respond_with(ResponseTemplate::new(200).set_body_raw(raw, "application/json"))
            .expect(1)
            .mount(&server)
            .await;
    }
    assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    assert!(matches!(api.types().await, Err(Error::Protocol(_))));
    assert!(matches!(
        api.list(&Default::default()).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn malformed_or_conflicting_results_do_not_confirm_or_replay_any_write() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    let envelopes = [
        json!({}),
        json!({"result":null}),
        json!({"result":1}),
        json!({"result":"true"}),
        json!({"result":{"result":true}}),
        json!({"result":true,"error":"QUERY_LIMIT_EXCEEDED"}),
    ];
    for envelope in &envelopes {
        for name in [ADD, UPDATE] {
            reply(&server, name, write_body(), envelope.clone()).await;
        }
        reply(&server, DELETE, delete_body(), envelope.clone()).await;
        assert!(matches!(
            api.add(key(), &fields()).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(
            api.update(key(), &fields()).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(api.delete(key()).await, Err(Error::Protocol(_))));
    }
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        3 * envelopes.len()
    );
}

#[tokio::test]
async fn only_reads_retry_an_ambiguous_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    for name in [FIELDS, TYPES, LIST, ADD, UPDATE, DELETE] {
        Mock::given(method("POST"))
            .and(path(route(name)))
            .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
    }
    reply(&server, FIELDS, json!({}), json!({"result":{}})).await;
    reply(&server, TYPES, json!({}), json!({"result":[]})).await;
    reply(&server, LIST, json!({}), json!({"result":[]})).await;
    assert!(api.fields().await.unwrap().is_empty());
    assert!(api.types().await.unwrap().is_empty());
    assert!(api
        .list(&Default::default())
        .await
        .unwrap()
        .addresses
        .is_empty());
    for error in [
        api.add(key(), &fields()).await.unwrap_err(),
        api.update(key(), &fields()).await.unwrap_err(),
        api.delete(key()).await.unwrap_err(),
    ] {
        assert_eq!(error.api().unwrap().http_status, 502);
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 9);
}

#[tokio::test]
async fn no_write_is_replayed_when_the_response_times_out_after_sending() {
    let server = MockServer::start().await;
    let client = builder(&server, false)
        .timeout(Duration::from_millis(500))
        .build()
        .unwrap();
    for (name, body) in [
        (ADD, write_body()),
        (UPDATE, write_body()),
        (DELETE, delete_body()),
    ] {
        Mock::given(method("POST"))
            .and(path(route(name)))
            .and(body_json(body))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(3)))
            .expect(1)
            .mount(&server)
            .await;
    }
    let api = client.addresses();
    let data = fields();
    let (add, update, delete) = tokio::join!(
        api.add(key(), &data),
        api.update(key(), &data),
        api.delete(key()),
    );
    for result in [add, update, delete] {
        assert!(matches!(result, Err(Error::Transport { source, .. }) if source.is_timeout()));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn explicit_limit_rejection_can_retry_and_empty_api_codes_keep_the_reason() {
    let server = MockServer::start().await;
    let client = client(&server, false);
    let api = client.addresses();
    Mock::given(path(route(ADD)))
        .and(body_json(write_body()))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    reply(&server, ADD, write_body(), json!({"result":true})).await;
    assert!(api.add(key(), &fields()).await.unwrap());

    Mock::given(path(route(DELETE)))
        .and(body_json(delete_body()))
        .respond_with(
            ResponseTemplate::new(400)
                .set_body_json(json!({"error":"","error_description":"TypeAddress not found."})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let error = api.delete(key()).await.unwrap_err();
    let info = error.api().unwrap();
    assert!(info.code.is_empty());
    assert_eq!(info.description, "TypeAddress not found.");
}

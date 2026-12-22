#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::product_rows::{
    Decimal, ListParams, Order, Owner, ProductRowFields, SetRow, Sort, SortIndex, YesNo,
};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, body_string, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V1: &str = "/rest/1/test/";
const V3: &str = "/rest/api/1/test/";
const PAYMENT: &str = "getAvailableForPayment";

fn client(server: &MockServer, base: &str) -> Client {
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(1),
        })
        .build()
        .unwrap()
}

fn route(action: &str) -> String {
    format!("{V1}crm.item.productrow.{action}.json")
}

async fn raw_reply(server: &MockServer, action: &str, params: Value, body: &str) {
    Mock::given(method("POST"))
        .and(path(route(action)))
        .and(body_json(params))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body, "application/json"))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn reply(server: &MockServer, action: &str, params: Value, envelope: Value) {
    raw_reply(server, action, params, &envelope.to_string()).await;
}

fn owner() -> Owner {
    Owner::new("T80", Id(21))
}

fn named() -> ProductRowFields {
    ProductRowFields {
        product_name: Some("Service".into()),
        ..Default::default()
    }
}

fn replacement(id: Option<Id>) -> SetRow {
    SetRow {
        id,
        fields: named(),
    }
}

#[tokio::test]
async fn fields_and_get_preserve_unknown_data_and_exact_decimals() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    reply(
        &server,
        "fields",
        json!({}),
        json!({"result":{"fields":{
            "id":{"type":"integer","isReadOnly":true,"isRequired":false},
            "future":{"type":"custom","title":null,"settings":{"name":"private-marker"}}
        }}}),
    )
    .await;
    let fields = api.fields().await.unwrap();
    assert_eq!(fields["id"].is_read_only, Some(true));
    assert_eq!(fields["id"].is_required, Some(false));
    assert_eq!(fields["future"].field_type.as_deref(), Some("custom"));
    assert!(fields["future"].title.is_none());
    assert!(fields["future"].raw.get().contains("private-marker"));
    assert!(!format!("{fields:?}").contains("private-marker"));

    raw_reply(
        &server,
        "get",
        json!({"id":31}),
        r#"{"result":{"productRow":{
            "id":"31","ownerType":"T80","ownerId":21,"productId":"0","productName":"Service",
            "price":999999999999999.12345678901234567890,"priceAccount":"0.00",
            "priceExclusive":-0.50,"priceNetto":9.008e-12,"priceBrutto":"1.2300",
            "quantity":"0.00000000000000001","discountTypeId":"1","discountRate":0,
            "discountSum":"2.40","taxRate":null,"taxIncluded":"N","taxName":"No tax",
            "customized":"Y","measureCode":"796","measureName":"unit","sort":"0",
            "type":4,"storeId":null,"xmlId":"","future":{"private-marker":0.1000000000000000001}
        },"extension":true}}"#,
    )
    .await;
    let row = api.get(Id(31)).await.unwrap();
    assert_eq!(row.id, Some(Id(31)));
    assert_eq!(row.owner_type.as_deref(), Some("T80"));
    assert_eq!(row.owner_id, Some(Id(21)));
    assert_eq!(row.product_id, Some(Id(0)));
    assert_eq!(row.product_name.as_deref(), Some("Service"));
    assert_eq!(
        row.price.unwrap().as_str(),
        "999999999999999.12345678901234567890"
    );
    assert_eq!(row.price_account.unwrap().as_str(), "0.00");
    assert_eq!(row.price_exclusive.unwrap().as_str(), "-0.50");
    assert_eq!(row.price_netto.unwrap().as_str(), "9.008e-12");
    assert_eq!(row.price_brutto.unwrap().as_str(), "1.2300");
    assert_eq!(row.quantity.unwrap().as_str(), "0.00000000000000001");
    assert_eq!(row.discount_type_id, Some(Id(1)));
    assert_eq!(row.discount_rate.unwrap().as_str(), "0");
    assert_eq!(row.discount_sum.unwrap().as_str(), "2.40");
    assert!(row.tax_rate.is_none());
    assert_eq!(row.tax_included, Some(YesNo::No));
    assert_eq!(row.tax_name.as_deref(), Some("No tax"));
    assert_eq!(row.customized, Some(YesNo::Yes));
    assert_eq!(row.measure_code, Some(Id(796)));
    assert_eq!(row.measure_name.as_deref(), Some("unit"));
    assert_eq!(row.sort, Some(SortIndex(0)));
    assert_eq!(row.row_type, Some(Id(4)));
    assert!(row.store_id.is_none());
    assert_eq!(row.xml_id.as_deref(), Some(""));
    assert!(row
        .raw
        .get()
        .contains(r#""private-marker":0.1000000000000000001"#));
}

#[tokio::test]
async fn list_uses_owner_equalities_ordered_sort_and_envelope_pagination() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let mut params = ListParams::new(owner());
    reply(
        &server,
        "list",
        json!({"filter":{"=ownerType":"T80","=ownerId":21}}),
        json!({"result":{"productRows":[{"id":32,"storeId":"14"},{"id":"31"}],"total":9},
               "next":"50","total":51}),
    )
    .await;
    let page = api.list(&params).await.unwrap();
    assert_eq!((page.next, page.total), (Some(50), Some(51)));
    assert_eq!(page.product_rows[0].id, Some(Id(32)));
    assert_eq!(page.product_rows[0].store_id, Some(Id(14)));
    assert_eq!(page.product_rows[1].id, Some(Id(31)));
    assert!(page.product_rows[1].price.is_none());

    params.start = Some(50);
    params.order = Order(vec![Sort::asc("sort"), Sort::desc("id")]);
    params.filter.insert(">id".into(), json!(0));
    params.filter.insert("@id".into(), json!([33, 34]));
    params.filter.insert("!=productId".into(), json!("8"));
    reply(
        &server,
        "list",
        json!({
            "filter":{"=ownerType":"T80","=ownerId":21,">id":0,"@id":[33,34],"!=productId":"8"},
            "order":{"sort":"asc","id":"desc"},"start":50
        }),
        json!({"result":{"productRows":[]},"total":0}),
    )
    .await;
    let page = api.list(&params).await.unwrap();
    assert!(page.product_rows.is_empty());
    assert_eq!((page.next, page.total), (None, Some(0)));
    let requests = server.received_requests().await.unwrap();
    assert!(std::str::from_utf8(&requests[1].body)
        .unwrap()
        .contains(r#""order":{"sort":"asc","id":"desc"}"#));

    reply(
        &server,
        "list",
        json!({"filter":{"=ownerType":"SI","=ownerId":21},"start":-1}),
        json!({"result":{"productRows":[]},"next":0}),
    )
    .await;
    let page = api
        .list(&ListParams {
            start: Some(-1),
            ..ListParams::new(Owner::new("SI", Id(21)))
        })
        .await
        .unwrap();
    assert_eq!((page.next, page.total), (Some(0), None));
}

#[tokio::test]
async fn available_uses_camel_case_and_returns_remaining_quantities_without_paging() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let params = json!({"ownerId":21,"ownerType":"T80"});
    reply(
        &server, PAYMENT, params.clone(),
        json!({"result":{"productRows":[{"id":"31","ownerId":"21","quantity":"0.500","future":"private-marker"}]}}),
    ).await;
    let rows = client
        .product_rows()
        .get_available_for_payment(&owner())
        .await
        .unwrap();
    assert_eq!(rows[0].quantity.as_ref().unwrap().as_str(), "0.500");
    assert!(rows[0].raw.get().contains("private-marker"));
    assert!(!format!("{rows:?}").contains("private-marker"));
    reply(
        &server,
        PAYMENT,
        params,
        json!({"result":{"productRows":[]}}),
    )
    .await;
    assert!(client
        .product_rows()
        .get_available_for_payment(&owner())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn add_and_update_send_decimal_tokens_and_distinguish_omitted_zero_and_null() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let fields = ProductRowFields {
        product_id: Some(Id(7)),
        price: Some("999999999999999.12345678901234567890".parse().unwrap()),
        quantity: Some("0.2500".parse().unwrap()),
        discount_type_id: Some(2),
        discount_rate: Some("5.50".parse().unwrap()),
        tax_rate: Some(Some("0".parse().unwrap())),
        tax_included: Some(YesNo::No),
        tax_name: Some(String::new()),
        measure_code: Some(Id(796)),
        sort: Some(0),
        ..Default::default()
    };
    // Match bytes: converting these prices to serde_json::Value would round them.
    Mock::given(method("POST"))
        .and(path(route("add")))
        .and(body_string(concat!(
            r#"{"fields":{"ownerType":"T80","ownerId":21,"productId":7,"#,
            r#""price":999999999999999.12345678901234567890,"quantity":0.2500,"#,
            r#""discountTypeId":2,"discountRate":5.50,"taxRate":0,"taxIncluded":"N","#,
            r#""taxName":"","measureCode":796,"sort":0}}"#
        )))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"result":{"productRow":{"id":31,"ownerId":"21","ownerType":"T80","taxRate":0,"price":999999999999999.12345678901234567890}}}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&server).await;
    let added = api.add(&owner(), &fields).await.unwrap();
    assert_eq!(added.id, Some(Id(31)));
    assert_eq!(added.tax_rate.unwrap().as_str(), "0");

    let patch = ProductRowFields {
        price: added.price,
        tax_rate: Some(None),
        tax_included: Some(YesNo::Yes),
        discount_type_id: Some(1),
        discount_sum: Some("-0.3000".parse().unwrap()),
        ..Default::default()
    };
    Mock::given(method("POST"))
        .and(path(route("update")))
        .and(body_string(concat!(
            r#"{"id":31,"fields":{"price":999999999999999.12345678901234567890,"#,
            r#""discountTypeId":1,"discountSum":-0.3000,"taxRate":null,"taxIncluded":"Y"}}"#
        )))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(
                json!({"result":{"productRow":{"id":"31","taxRate":null,"future":1}}}),
            ),
        )
        .expect(1)
        .mount(&server)
        .await;
    let updated = api.update(Id(31), &patch).await.unwrap().unwrap();
    assert_eq!(updated.id, Some(Id(31)));
    assert!(updated.tax_rate.is_none());
    assert!(updated.raw.get().contains("future"));

    reply(
        &server,
        "add",
        json!({"fields":{"ownerId":21,"ownerType":"T80","productName":"Service"}}),
        json!({"result":{"productRow":{"id":"32","productId":0}}}),
    )
    .await;
    assert_eq!(api.add(&owner(), &named()).await.unwrap().id, Some(Id(32)));

    reply(
        &server,
        "update",
        json!({"id":31,"fields":{}}),
        json!({"result":null}),
    )
    .await;
    assert!(api
        .update(Id(31), &ProductRowFields::default())
        .await
        .unwrap()
        .is_none());

    reply(&server, "delete", json!({"id":31}), json!({"result":null})).await;
    api.delete(Id(31)).await.unwrap();
}

#[tokio::test]
async fn set_replaces_the_entire_array_and_accepts_explicit_clear() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let params = [
        replacement(Some(Id(31))),
        replacement(None),
        SetRow {
            id: None,
            fields: ProductRowFields {
                product_id: Some(Id(8)),
                price: Some("0.0100".parse().unwrap()),
                tax_rate: Some(None),
                ..Default::default()
            },
        },
    ];
    reply(
        &server,
        "set",
        json!({
            "ownerType":"T80","ownerId":21,"productRows":[
                {"id":31,"productName":"Service"},{"productName":"Service"},
                {"productId":8,"price":0.01,"taxRate":null}
            ]
        }),
        json!({"result":{"productRows":[{"id":"37","ownerId":21},{"id":38},{"id":39}]}}),
    )
    .await;
    let saved = api.set(&owner(), &params).await.unwrap();
    assert_eq!(saved.len(), 3);
    assert_eq!(saved[0].id, Some(Id(37)));
    let requests = server.received_requests().await.unwrap();
    assert!(std::str::from_utf8(&requests[0].body)
        .unwrap()
        .contains(r#""price":0.0100"#));
    reply(
        &server,
        "set",
        json!({"ownerType":"T80","ownerId":21,"productRows":[]}),
        json!({"result":{"productRows":[]}}),
    )
    .await;
    assert!(api.set(&owner(), &[]).await.unwrap().is_empty());
}

#[test]
fn decimal_rejects_invalid_or_composite_tokens_without_echoing_input() {
    for input in [
        "",
        ".",
        "NaN",
        "Infinity",
        "1.",
        "1e",
        "1 2",
        "null",
        "true",
        "[]",
        r#""1.50""#,
        r#"{"price":"private-marker"}"#,
        "1,2",
        "1e+2,0",
    ] {
        let err = input.parse::<Decimal>().unwrap_err();
        assert!(matches!(err, Error::Params(_)));
        assert!(!format!("{err:?}").contains("private-marker"));
    }
    let precise = "-1.45000000000000000000000001e+23";
    assert_eq!(
        serde_json::to_string(&precise.parse::<Decimal>().unwrap()).unwrap(),
        precise
    );
}

#[tokio::test]
async fn version_check_precedes_validation_and_http_on_all_routes() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.product_rows();
    let bad = Owner::new("", Id(0));
    let fields = ProductRowFields::default();
    for (action, error) in [
        ("fields", api.fields().await.unwrap_err()),
        ("get", api.get(Id(0)).await.unwrap_err()),
        (
            "list",
            api.list(&ListParams::new(bad.clone())).await.unwrap_err(),
        ),
        ("add", api.add(&bad, &fields).await.unwrap_err()),
        ("update", api.update(Id(0), &fields).await.unwrap_err()),
        ("delete", api.delete(Id(0)).await.unwrap_err()),
        ("set", api.set(&bad, &[]).await.unwrap_err()),
        (
            PAYMENT,
            api.get_available_for_payment(&bad).await.unwrap_err(),
        ),
    ] {
        assert!(
            matches!(error, Error::V3Unsupported(method) if method == format!("crm.item.productrow.{action}"))
        );
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_arguments_and_invalid_late_replacement_row_never_reach_http() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let missing = ProductRowFields {
        product_id: Some(Id(0)),
        product_name: Some("  ".into()),
        ..Default::default()
    };
    let bad_discount = ProductRowFields {
        discount_type_id: Some(3),
        ..named()
    };
    let repeated = replacement(Some(Id(10)));
    for error in [
        api.get(Id(0)).await.unwrap_err(),
        api.delete(Id(0)).await.unwrap_err(),
        api.update(Id(0), &named()).await.unwrap_err(),
        api.update(Id(3), &bad_discount).await.unwrap_err(),
        api.add(&owner(), &missing).await.unwrap_err(),
        api.add(&Owner::new("D", Id(0)), &named())
            .await
            .unwrap_err(),
        api.get_available_for_payment(&Owner::new("  ", Id(1)))
            .await
            .unwrap_err(),
        api.set(&Owner::new("", Id(21)), &[]).await.unwrap_err(),
        api.set(
            &owner(),
            &[
                replacement(None),
                SetRow {
                    id: None,
                    fields: missing,
                },
            ],
        )
        .await
        .unwrap_err(),
        api.set(&owner(), &[replacement(Some(Id(0)))])
            .await
            .unwrap_err(),
        api.set(&owner(), &[repeated.clone(), repeated])
            .await
            .unwrap_err(),
        api.list(&ListParams::new(Owner::new("D", Id(0))))
            .await
            .unwrap_err(),
        api.list(&ListParams {
            start: Some(-2),
            ..ListParams::new(owner())
        })
        .await
        .unwrap_err(),
        api.list(&ListParams {
            order: Order(vec![Sort::asc("sort"), Sort::desc("sort")]),
            ..ListParams::new(owner())
        })
        .await
        .unwrap_err(),
        api.list(&ListParams {
            order: Order(vec![Sort::asc("price")]),
            ..ListParams::new(owner())
        })
        .await
        .unwrap_err(),
    ] {
        assert!(matches!(error, Error::Params(_)), "{error:?}");
    }
    for (key, value) in [
        ("=ownerId", json!(9)),
        ("=ownerType", json!("D")),
        ("ownerId", json!(21)),
        ("@productId", json!([1])),
        ("=id", json!([2])),
        ("@id", json!([1, false])),
        ("@id", json!(9)),
        (">id", json!("bad")),
        ("price", json!(14)),
    ] {
        let mut params = ListParams::new(owner());
        params.filter.insert(key.into(), value);
        assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_response_shapes_ids_and_values_are_protocol_errors() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    for result in [
        r#"{}"#,
        r#"[{"id":31}]"#,
        r#"{"productRows":[{"id":31}]}"#,
        r#"{"productRow":[]}"#,
        r#"{"productRow":{}}"#,
        r#"{"productRow":{"id":0}}"#,
        r#"{"productRow":{"id":32}}"#,
        r#"{"productRow":{"id":31,"id":32}}"#,
        r#"{"productRow":{"id":31,"price":"private-marker"}}"#,
        r#"{"productRow":{"id":31,"quantity":false}}"#,
        r#"{"productRow":{"id":31,"taxIncluded":true}}"#,
        r#"{"productRow":{"id":31,"discountRate":{}}}"#,
        r#"{"productRow":{"id":31,"customized":{"Y":null}}}"#,
    ] {
        raw_reply(
            &server,
            "get",
            json!({"id":31}),
            &format!(r#"{{"result":{result}}}"#),
        )
        .await;
        let error = api.get(Id(31)).await.unwrap_err();
        assert!(matches!(error, Error::Protocol(_)));
        assert!(!format!("{error:?}").contains("private-marker"));
    }
    for bad in [
        r#"{"result":{"fields":[]}}"#,
        r#"{"result":{"fields":{"id":[]}}}"#,
        r#"{"result":{"fields":{"id":{"type":"integer"},"id":{"type":"string"}}}}"#,
        r#"{"result":{"fields":{"id":{"type":"integer","isRequired":"Y"}}}}"#,
        r#"{"result":{"id":{"type":"integer"}}}"#,
    ] {
        raw_reply(&server, "fields", json!({}), bad).await;
        assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    }
    for bad in [
        json!([]),
        json!({}),
        json!({"productRows":null}),
        json!({"productRows":{}}),
        json!({"productRows":[{}]}),
        json!({"productRows":[{"id":31},{"id":"31"}]}),
        json!({"productRows":[{"id":31,"ownerId":22}]}),
        json!({"productRows":[{"id":31,"ownerType":"D"}]}),
    ] {
        reply(
            &server,
            "list",
            json!({"filter":{"=ownerId":21,"=ownerType":"T80"}}),
            json!({"result":bad}),
        )
        .await;
        assert!(matches!(
            api.list(&ListParams::new(owner())).await,
            Err(Error::Protocol(_))
        ));
    }
    reply(
        &server,
        PAYMENT,
        json!({"ownerId":21,"ownerType":"T80"}),
        json!({"result":{"productRow":{"id":31}}}),
    )
    .await;
    assert!(matches!(
        api.get_available_for_payment(&owner()).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn ambiguous_writes_are_never_confirmed_or_replayed() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    for bad in [
        r#"{"result":{"productRow":{"id":31}},"error":"QUERY_LIMIT_EXCEEDED"}"#,
        r#"{"result":{"productRow":{"id":31},"productRow":{"id":32}}}"#,
        r#"{"result":{"productRow":{"id":31},"productRows":[]}}"#,
        r#"{"result":{"productRow":{"id":31},"error":"failed"}}"#,
        r#"{"result":{"productRow":{"id":31,"error":"failed"}}}"#,
        r#"{"result":{"productRow":{"id":31,"ID":33}}}"#,
        r#"{"result":{"productRow":{"id":31,"ownerType":"D"}}}"#,
        r#"{"result":{"productRow":{"id":0}}}"#,
        r#"{"result":{"productRow":{}}}"#,
    ] {
        raw_reply(
            &server,
            "add",
            json!({"fields":{"ownerType":"T80","ownerId":21,"productName":"Service"}}),
            bad,
        )
        .await;
        assert!(matches!(
            api.add(&owner(), &named()).await,
            Err(Error::Protocol(_))
        ));
    }
    for bad in [json!(null), json!(true), json!({"productRow":{"id":99}})] {
        reply(
            &server,
            "update",
            json!({"id":31,"fields":{"productName":"Service"}}),
            json!({"result":bad}),
        )
        .await;
        assert!(matches!(
            api.update(Id(31), &named()).await,
            Err(Error::Protocol(_))
        ));
    }
    for bad in [
        json!({"productRow":[]}),
        json!({"productRows":[]}),
        json!({"productRows":[{"id":31,"ownerId":25}]}),
    ] {
        reply(
            &server,
            "set",
            json!({"ownerType":"T80","ownerId":21,"productRows":[{"productName":"Service"}]}),
            json!({"result":bad}),
        )
        .await;
        assert!(matches!(
            api.set(&owner(), &[replacement(None)]).await,
            Err(Error::Protocol(_))
        ));
    }
    for bad in [
        json!({}),
        json!({"result":false}),
        json!({"result":true}),
        json!({"result":[]}),
        json!({"result":{}}),
    ] {
        reply(&server, "delete", json!({"id":31}), bad).await;
        assert!(matches!(api.delete(Id(31)).await, Err(Error::Protocol(_))));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 20);
}

#[tokio::test]
async fn only_reads_retry_a_bare_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    for (action, attempts) in [
        ("fields", 2),
        ("get", 2),
        ("list", 2),
        (PAYMENT, 2),
        ("add", 1),
        ("update", 1),
        ("delete", 1),
        ("set", 1),
    ] {
        Mock::given(method("POST"))
            .and(path(route(action)))
            .respond_with(ResponseTemplate::new(502))
            .expect(attempts)
            .mount(&server)
            .await;
    }
    for error in [
        api.fields().await.unwrap_err(),
        api.get(Id(31)).await.unwrap_err(),
        api.list(&ListParams::new(owner())).await.unwrap_err(),
        api.get_available_for_payment(&owner()).await.unwrap_err(),
        api.add(&owner(), &named()).await.unwrap_err(),
        api.update(Id(31), &named()).await.unwrap_err(),
        api.delete(Id(31)).await.unwrap_err(),
        api.set(&owner(), &[replacement(None)]).await.unwrap_err(),
    ] {
        assert_eq!(error.api().unwrap().http_status, 502);
    }
}

#[tokio::test]
async fn api_rejection_is_preserved_and_does_not_trigger_another_write() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    Mock::given(method("POST"))
        .and(path(route("set")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error":"INVALID_ARG_VALUE", "error_description":"private-marker"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let error = client
        .product_rows()
        .set(&owner(), &[replacement(None)])
        .await
        .unwrap_err();
    assert_eq!(error.api().unwrap().code, "INVALID_ARG_VALUE");
    assert_eq!(error.api().unwrap().description, "private-marker");
    assert!(!format!("{error:?}").contains("private-marker"));
}

#[tokio::test]
async fn list_checks_exact_row_and_product_ids_across_wire_types() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let mut params = ListParams::new(owner());
    params.filter.insert("id".into(), json!("031"));
    params.filter.insert("=id".into(), json!(32));
    assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
    assert!(server.received_requests().await.unwrap().is_empty());

    params.filter.insert("=id".into(), json!(31));
    params.filter.insert("=productId".into(), json!(7));
    let query =
        json!({"filter":{"=ownerType":"T80","=ownerId":21,"id":"031","=id":31,"=productId":7}});
    reply(
        &server,
        "list",
        query.clone(),
        json!({"result":{"productRows":[{"id":31,"productId":"07"}]}}),
    )
    .await;
    let page = api.list(&params).await.unwrap();
    assert_eq!(page.product_rows[0].id, Some(Id(31)));
    for row in [
        json!({"id":32,"productId":7}),
        json!({"id":31,"productId":8}),
    ] {
        reply(
            &server,
            "list",
            query.clone(),
            json!({"result":{"productRows":[row]}}),
        )
        .await;
        assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
    }
    params.filter.clear();
    params.filter.insert("@id".into(), json!([31, 32]));
    reply(
        &server,
        "list",
        json!({"filter":{"=ownerType":"T80","=ownerId":21,"@id":[31,32]}}),
        json!({"result":{"productRows":[{"id":"33"}]}}),
    )
    .await;
    assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
}

#[tokio::test]
async fn explicit_limit_rejection_allows_a_retry_with_the_same_payload() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let body = json!({"fields":{"ownerType":"T80","ownerId":21,"productName":"Service"}});
    Mock::given(method("POST"))
        .and(path(route("add")))
        .and(body_json(body.clone()))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    reply(
        &server,
        "add",
        body,
        json!({"result":{"productRow":{"id":31}}}),
    )
    .await;
    let added = client.product_rows().add(&owner(), &named()).await.unwrap();
    assert_eq!(added.id, Some(Id(31)));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests[0].body, requests[1].body);
}

#[tokio::test]
async fn unpaged_methods_reject_cursors_and_inconsistent_counts_even_on_clear() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let clear = json!({"ownerType":"T80","ownerId":21,"productRows":[]});
    let payment = json!({"ownerType":"T80","ownerId":21});
    for envelope in [
        json!({"result":{"productRows":[]},"next":1,"total":1}),
        json!({"result":{"productRows":[]},"next":0}),
        json!({"result":{"productRows":[]},"total":"1"}),
    ] {
        reply(&server, "set", clear.clone(), envelope.clone()).await;
        assert!(matches!(
            api.set(&owner(), &[]).await,
            Err(Error::Protocol(_))
        ));
        reply(&server, PAYMENT, payment.clone(), envelope).await;
        assert!(matches!(
            api.get_available_for_payment(&owner()).await,
            Err(Error::Protocol(_))
        ));
    }
    let set = json!({"ownerType":"T80","ownerId":21,"productRows":[{"productName":"Service"}]});
    for envelope in [
        json!({"result":{"productRows":[{"id":31}]},"next":"1","total":1}),
        json!({"result":{"productRows":[{"id":31}]},"total":0}),
        json!({"result":{"productRows":[{"id":31}]},"total":2}),
    ] {
        reply(&server, "set", set.clone(), envelope.clone()).await;
        assert!(matches!(
            api.set(&owner(), &[replacement(None)]).await,
            Err(Error::Protocol(_))
        ));
        reply(&server, PAYMENT, payment.clone(), envelope).await;
        assert!(matches!(
            api.get_available_for_payment(&owner()).await,
            Err(Error::Protocol(_))
        ));
    }
    reply(
        &server,
        "set",
        clear,
        json!({"result":{"productRows":[]},"total":0}),
    )
    .await;
    assert!(api.set(&owner(), &[]).await.unwrap().is_empty());
    reply(
        &server,
        PAYMENT,
        payment,
        json!({"result":{"productRows":[{"id":31}]},"total":"1"}),
    )
    .await;
    assert_eq!(
        api.get_available_for_payment(&owner()).await.unwrap().len(),
        1
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 14);
}

fn catalog_row(id: Option<Id>, product_id: u64) -> SetRow {
    SetRow {
        id,
        fields: ProductRowFields {
            product_id: Some(Id(product_id)),
            ..Default::default()
        },
    }
}

#[tokio::test]
async fn writes_check_catalog_ids_only_when_echoed() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let row = catalog_row(None, 7);
    let add = json!({"fields":{"ownerType":"T80","ownerId":21,"productId":7}});
    let update = json!({"id":31,"fields":{"productId":7}});
    let set = json!({"ownerType":"T80","ownerId":21,"productRows":[{"productId":7}]});
    for (echo, accepted) in [
        (json!({"id":31,"productId":8}), false),
        (json!({"id":31,"productId":"0"}), false),
        (json!({"id":31,"productId":"07"}), true),
        (json!({"id":31}), true),
        (json!({"id":31,"productId":null}), true),
    ] {
        let single = json!({"result":{"productRow":echo}});
        reply(&server, "add", add.clone(), single.clone()).await;
        let added = api.add(&owner(), &row.fields).await;
        reply(&server, "update", update.clone(), single).await;
        let updated = api.update(Id(31), &row.fields).await;
        reply(
            &server,
            "set",
            set.clone(),
            json!({"result":{"productRows":[echo]}}),
        )
        .await;
        let saved = api.set(&owner(), std::slice::from_ref(&row)).await;
        if accepted {
            assert_eq!(added.unwrap().id, Some(Id(31)));
            assert_eq!(updated.unwrap().unwrap().id, Some(Id(31)));
            assert_eq!(saved.unwrap()[0].id, Some(Id(31)));
        } else {
            assert!(matches!(added, Err(Error::Protocol(_))));
            assert!(matches!(updated, Err(Error::Protocol(_))));
            assert!(matches!(saved, Err(Error::Protocol(_))));
        }
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 15);
}

#[tokio::test]
async fn set_pins_retained_ids_and_matches_reassigned_rows_by_product_counts() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let rows = [
        catalog_row(Some(Id(31)), 7),
        catalog_row(Some(Id(32)), 8),
        catalog_row(None, 7),
        catalog_row(None, 9),
    ];
    let body = json!({"ownerType":"T80","ownerId":21,"productRows":[
        {"id":31,"productId":7},{"id":32,"productId":8},{"productId":7},{"productId":9}
    ]});
    for invalid in [
        // Correct multiset but the retained IDs exchanged products.
        json!([{"id":32,"productId":7},{"id":31,"productId":8},{"id":41,"productId":7},{"id":42,"productId":9}]),
        // All IDs changed. The second 8 cannot stand in for the second 7.
        json!([{"id":40,"productId":7},{"id":41,"productId":8},{"id":42,"productId":8},{"id":43,"productId":9}]),
        // A missing product on retained row 31 cannot mask a mismatch elsewhere.
        json!([{"id":31},{"id":41,"productId":7},{"id":42,"productId":7},{"id":43,"productId":9}]),
        // One omitted product cannot cover both absent occurrences of 7.
        json!([{"id":40},{"id":41,"productId":8},{"id":42,"productId":9},{"id":43,"productId":9}]),
    ] {
        reply(
            &server,
            "set",
            body.clone(),
            json!({"result":{"productRows":invalid}}),
        )
        .await;
        assert!(matches!(
            api.set(&owner(), &rows).await,
            Err(Error::Protocol(_))
        ));
    }
    for valid in [
        json!([{"id":42,"productId":9},{"id":"31","productId":"07"},{"id":41,"productId":7},{"id":40,"productId":8}]),
        json!([{"id":42},{"id":41,"productId":7},{"id":"31"},{"id":40,"productId":8}]),
        json!([{"id":42,"productId":7},{"id":41,"productId":7},{"id":43,"productId":9},{"id":40,"productId":8}]),
    ] {
        reply(
            &server,
            "set",
            body.clone(),
            json!({"result":{"productRows":valid},"total":4}),
        )
        .await;
        let saved = api.set(&owner(), &rows).await.unwrap();
        assert_eq!(saved[0].id, Some(Id(42)));
        assert_eq!(saved[3].id, Some(Id(40)));
    }
}

#[tokio::test]
async fn wrapper_owner_is_checked_even_when_rows_omit_the_owner() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    let deal = Owner::new("D", Id(21));
    let add = json!({"fields":{"ownerType":"D","ownerId":21,"productName":"Service"}});
    let set = json!({"ownerType":"D","ownerId":21,"productRows":[{"productName":"Service"}]});
    for result in [
        json!({"ownerId":22,"productRow":{"id":31}}),
        json!({"ownerType":"Q","productRow":{"id":31}}),
        json!({"ownerType":"Q","productRow":{"id":31,"ownerType":"D","ownerId":21}}),
    ] {
        reply(&server, "add", add.clone(), json!({"result":result})).await;
        assert!(matches!(
            api.add(&deal, &named()).await,
            Err(Error::Protocol(_))
        ));
    }
    reply(
        &server,
        "add",
        add,
        json!({"result":{"ownerId":"021","ownerType":"D","productRow":{"id":31}}}),
    )
    .await;
    let saved = api.add(&deal, &named()).await.unwrap();
    assert!(saved.owner_id.is_none() && saved.owner_type.is_none());
    reply(
        &server,
        "set",
        set.clone(),
        json!({"result":{"ownerId":22,"productRows":[{"id":31}]}}),
    )
    .await;
    assert!(matches!(
        api.set(&deal, &[replacement(None)]).await,
        Err(Error::Protocol(_))
    ));
    reply(
        &server,
        "set",
        set,
        json!({"result":{"ownerType":"D","productRows":[{"id":31}]}}),
    )
    .await;
    assert_eq!(api.set(&deal, &[replacement(None)]).await.unwrap().len(), 1);
}

#[tokio::test]
async fn name_only_creations_are_unbound_but_updates_can_retain_a_catalog_product() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let api = client.product_rows();
    for (echo, accepted) in [
        (json!({"id":31,"productId":8}), false),
        (json!({"id":31,"productId":"0"}), true),
        (json!({"id":31}), true),
    ] {
        let single = json!({"result":{"productRow":echo}});
        reply(
            &server,
            "add",
            json!({"fields":{"ownerType":"T80","ownerId":21,"productName":"Service"}}),
            single.clone(),
        )
        .await;
        let added = api.add(&owner(), &named()).await;
        if accepted {
            assert_eq!(added.unwrap().id, Some(Id(31)));
        } else {
            assert!(matches!(added, Err(Error::Protocol(_))));
        }
        reply(
            &server,
            "update",
            json!({"id":31,"fields":{"productName":"Service"}}),
            single,
        )
        .await;
        assert_eq!(
            api.update(Id(31), &named()).await.unwrap().unwrap().id,
            Some(Id(31))
        );
        for id in [None, Some(Id(31))] {
            let mut input = json!({"productName":"Service"});
            if let Some(id) = id {
                input["id"] = json!(id);
            }
            reply(
                &server,
                "set",
                json!({"ownerType":"T80","ownerId":21,"productRows":[input]}),
                json!({"result":{"productRows":[echo]}}),
            )
            .await;
            let saved = api.set(&owner(), &[replacement(id)]).await;
            if accepted {
                assert_eq!(saved.unwrap()[0].id, Some(Id(31)));
            } else {
                assert!(matches!(saved, Err(Error::Protocol(_))));
            }
        }
    }
}

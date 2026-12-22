#![cfg(feature = "typed")]

use bitrix24::typed::crm::requisites::{banks::BankFields, Owner};
use bitrix24::typed::restv3::{GetParams, ListParams, Order, Pagination, Sort};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use std::time::Duration;
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V3: &str = "/rest/api/1/test/";
const OWNERS: [(Owner, &str); 2] = [(Owner::Company, "company"), (Owner::Contact, "contact")];
const ACTIONS: [&str; 5] = ["get", "list", "add", "update", "delete"];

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

fn name(owner: &str, action: &str) -> String {
    format!("crm.{owner}.requisite.bankrequisite.{action}")
}

async fn respond(server: &MockServer, owner: &str, action: &str, body: Value, result: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}{}", name(owner, action))))
        .and(header("content-type", "application/json"))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn reads_use_bank_id_or_a_flat_parent_filter_for_both_owners() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind) in OWNERS {
        let api = client.crm().requisites(owner);
        let get = GetParams {
            id: Id(9),
            select: Some(vec!["name".into(), "bik".into()]),
        };
        respond(
            &server,
            kind,
            "get",
            json!({"id":9,"select":["name","bik"]}),
            json!({"item":{"name":"Example","bik":"0001","future":42}}),
        )
        .await;
        let item = api.bank_get(&get).await.unwrap();
        assert_eq!(item.id, None);
        assert_eq!(item.requisite_id, None);
        assert_eq!(item.name.as_deref(), Some("Example"));
        assert_eq!(item.bik.as_deref(), Some("0001"));
        assert_eq!(
            bitrix24::unwrap_key(&item.raw, "future").unwrap().get(),
            "42"
        );
        assert!(!format!("{item:?}").contains("Example"));

        let list = ListParams {
            select: Some(vec!["id".into(), "requisiteId".into(), "bankName".into()]),
            order: Order(vec![Sort::desc("name"), Sort::asc("id")]),
            pagination: Some(Pagination {
                limit: Some(5),
                offset: Some(10),
                page: None,
            }),
            ..Default::default()
        };
        respond(&server, kind, "list", json!({
            "filter":["requisiteId","=",37], "select":["id","requisiteId","bankName"],
            "order":{"name":"desc","id":"asc"}, "pagination":{"limit":5,"offset":10}
        }), json!({"items":[{"id":"9","requisiteId":37,"bankName":null},{"id":11,"requisiteId":"37","bankName":"Demo"}]})).await;
        let rows = api.bank_list(Id(37), &list).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, Some(Id(9)));
        assert_eq!(rows[0].bank_name, None);
        assert_eq!(rows[1].requisite_id, Some(Id(37)));
        assert_eq!(rows[1].bank_name.as_deref(), Some("Demo"));
        assert!(list.filter.is_none());
        let requests = server.received_requests().await.unwrap();
        let body = std::str::from_utf8(&requests.last().unwrap().body).unwrap();
        assert!(body.contains(r#""order":{"name":"desc","id":"asc"}"#));
    }
}

#[tokio::test]
async fn writes_use_fields_and_return_items_or_a_boolean_for_both_owners() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind) in OWNERS {
        let api = client.crm().requisites(owner);
        let mut fields = BankFields::new("Primary");
        fields.bank_account_number = Some("00007".into());
        fields.bank_account_currency = Some("RUB".into());
        fields.extra.insert("name".into(), json!("ignored"));
        fields.extra.insert("future".into(), json!("extra"));
        respond(&server, kind, "add", json!({"fields":{
            "name":"Primary","requisiteId":37,"bankAccountNumber":"00007",
            "bankAccountCurrency":"RUB","future":"extra"
        }}), json!({"item":{"id":"9","requisiteId":37,"bankAccountNumber":"00007","future":"returned"}})).await;
        let added = api.bank_add(Id(37), &fields).await.unwrap();
        assert_eq!(added.id, Some(Id(9)));
        assert_eq!(added.requisite_id, Some(Id(37)));
        assert_eq!(added.bank_account_number.as_deref(), Some("00007"));
        assert_eq!(
            bitrix24::unwrap_key(&added.raw, "future").unwrap().get(),
            r#""returned""#
        );

        let mut patch = BankFields {
            bank_address: Some("Example".into()),
            ..Default::default()
        };
        patch.extra.insert("comments".into(), Value::Null);
        respond(
            &server,
            kind,
            "update",
            json!({"id":9,"fields":{"bankAddress":"Example","comments":null}}),
            json!({"item":{"id":9,"requisiteId":37,"bankAddress":"Example","comments":null}}),
        )
        .await;
        let updated = api.bank_update(Id(9), &patch).await.unwrap();
        assert_eq!(updated.bank_address.as_deref(), Some("Example"));
        assert_eq!(updated.comments, None);
        for flag in [true, false] {
            respond(
                &server,
                kind,
                "delete",
                json!({"id":9}),
                json!({"result":flag}),
            )
            .await;
            assert_eq!(api.bank_delete(Id(9)).await.unwrap(), flag);
        }
    }
}

async fn failures(client: &Client, owner: Owner, id: Id) -> [Error; 5] {
    let api = client.crm().requisites(owner);
    let fields = BankFields::new("Example");
    [
        api.bank_get(&GetParams::new(id)).await.unwrap_err(),
        api.bank_list(id, &ListParams::default()).await.unwrap_err(),
        api.bank_add(id, &fields).await.unwrap_err(),
        api.bank_update(id, &fields).await.unwrap_err(),
        api.bank_delete(id).await.unwrap_err(),
    ]
}

#[tokio::test]
async fn v1_and_zero_ids_fail_before_http() {
    let server = MockServer::start().await;
    let v1 = client(&server, "/rest/1/test/");
    let v3 = client(&server, V3);
    for (owner, kind) in OWNERS {
        for (op, err) in ACTIONS.into_iter().zip(failures(&v1, owner, Id(9)).await) {
            assert!(matches!(err, Error::V1Unsupported(method) if method == name(kind, op)));
        }
        for err in failures(&v3, owner, Id(0)).await {
            assert!(matches!(err, Error::Params(_)));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_fields_and_list_options_never_reach_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisites(Owner::Contact);
    for fields in [
        BankFields::default(),
        BankFields::new("  "),
        BankFields::new("x".repeat(256)),
    ] {
        assert!(matches!(
            api.bank_add(Id(37), &fields).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            api.bank_update(Id(9), &fields).await,
            Err(Error::Params(_))
        ));
    }
    for key in ["id", "requisiteId"] {
        let mut fields = BankFields::new("Example");
        fields.extra.insert(key.into(), json!(12));
        assert!(matches!(
            api.bank_add(Id(37), &fields).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            api.bank_update(Id(9), &fields).await,
            Err(Error::Params(_))
        ));
    }
    for params in [
        ListParams {
            filter: Some(vec![json!(["requisiteId", "=", 1])]),
            ..Default::default()
        },
        ListParams {
            select: Some(vec!["companyId".into()]),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::asc("requisiteId")]),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::asc("id"), Sort::desc("id")]),
            ..Default::default()
        },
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
    ] {
        assert!(matches!(
            api.bank_list(Id(37), &params).await,
            Err(Error::Params(_))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn projected_get_allows_an_empty_array_and_an_empty_page_has_no_rows() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisites(Owner::Company);
    respond(
        &server,
        "company",
        "get",
        json!({"id":9,"select":["iban"]}),
        json!({"item":[]}),
    )
    .await;
    let item = api
        .bank_get(&GetParams {
            id: Id(9),
            select: Some(vec!["iban".into()]),
        })
        .await
        .unwrap();
    assert_eq!(item.raw.get(), "[]");
    assert!(item.iban.is_none());
    respond(
        &server,
        "company",
        "list",
        json!({"filter":["requisiteId","=",37]}),
        json!({"items":[]}),
    )
    .await;
    assert!(api
        .bank_list(Id(37), &ListParams::default())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn selected_ids_are_required_even_in_narrow_projections() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisites(Owner::Contact);
    let params = ListParams {
        select: Some(vec!["id".into()]),
        ..Default::default()
    };
    let body = json!({"filter":["requisiteId","=",37],"select":["id"]});
    respond(
        &server,
        "contact",
        "list",
        body.clone(),
        json!({"items":[{"id":9}]}),
    )
    .await;
    let rows = api.bank_list(Id(37), &params).await.unwrap();
    assert_eq!(rows[0].requisite_id, None);
    for row in [json!({}), json!([]), json!({"id":9,"requisiteId":38})] {
        respond(
            &server,
            "contact",
            "list",
            body.clone(),
            json!({"items":[row]}),
        )
        .await;
        assert!(matches!(
            api.bank_list(Id(37), &params).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn malformed_envelopes_rows_and_conflicting_ids_are_protocol_errors() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().requisites(Owner::Contact);
    let fields = BankFields::new("Example");
    for result in [
        json!([{"id":9,"requisiteId":37}]),
        json!({"item":[9,37]}),
        json!({"item":{"id":-1,"requisiteId":37}}),
        json!({"item":{"id":9,"requisiteId":37,"bankAccountNumber":123}}),
        json!({"item":{"id":10,"requisiteId":37}}),
        json!({"item":{"id":9,"requisiteId":0}}),
    ] {
        respond(&server, "contact", "get", json!({"id":9}), result).await;
        assert!(matches!(
            api.bank_get(&GetParams::new(Id(9))).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!({"items":{}}),
        json!({"items":[{"id":1,"requisiteId":37},{"id":2,"requisiteId":38}]}),
        json!({"items":[{"id":0,"requisiteId":37}]}),
        json!({"items":[[9]]}),
    ] {
        respond(
            &server,
            "contact",
            "list",
            json!({"filter":["requisiteId","=",37]}),
            result,
        )
        .await;
        assert!(matches!(
            api.bank_list(Id(37), &ListParams::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!({"id":9}),
        json!({"item":[]}),
        json!({"item":{"id":0,"requisiteId":37}}),
        json!({"item":{"id":9}}),
        json!({"item":{"id":9,"requisiteId":38}}),
    ] {
        respond(
            &server,
            "contact",
            "add",
            json!({"fields":{"requisiteId":37,"name":"Example"}}),
            result,
        )
        .await;
        assert!(matches!(
            api.bank_add(Id(37), &fields).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!({"result":true}),
        json!({"item":{"id":8,"requisiteId":37}}),
        json!({"item":{"id":9,"requisiteId":"0"}}),
    ] {
        respond(
            &server,
            "contact",
            "update",
            json!({"id":9,"fields":{"name":"Example"}}),
            result,
        )
        .await;
        assert!(matches!(
            api.bank_update(Id(9), &fields).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [json!(true), json!([true]), json!({"result":1})] {
        respond(&server, "contact", "delete", json!({"id":9}), result).await;
        assert!(matches!(
            api.bank_delete(Id(9)).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn only_reads_retry_after_a_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind) in OWNERS {
        for op in ACTIONS {
            let attempts = if matches!(op, "get" | "list") { 2 } else { 1 };
            Mock::given(method("POST"))
                .and(path(format!("{V3}{}", name(kind, op))))
                .respond_with(ResponseTemplate::new(502))
                .expect(attempts)
                .mount(&server)
                .await;
        }
        for (op, err) in ACTIONS
            .into_iter()
            .zip(failures(&client, owner, Id(9)).await)
        {
            let api = err.api().unwrap();
            assert_eq!(api.method, name(kind, op));
            assert_eq!(api.http_status, 502);
            assert_eq!(
                api.attempt,
                if matches!(op, "get" | "list") { 2 } else { 1 }
            );
        }
    }
}

#[tokio::test]
async fn selecting_name_disallows_an_empty_country_projection() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (owner, kind) in OWNERS {
        let api = client.crm().requisites(owner);
        for row in [json!([]), json!({}), json!({"name":null})] {
            respond(
                &server,
                kind,
                "get",
                json!({"id":9,"select":["name","bik"]}),
                json!({"item":row}),
            )
            .await;
            let params = GetParams {
                id: Id(9),
                select: Some(vec!["name".into(), "bik".into()]),
            };
            assert!(matches!(
                api.bank_get(&params).await,
                Err(Error::Protocol(_))
            ));
        }
    }
}

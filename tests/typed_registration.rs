#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::registration::{partial_company_id, InnParams};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V3: &str = "/rest/api/1/test/";
const LOOKUP: &str = "requisite.lookup";
const COMPANY: &str = "company.addbyinn";
const REQUISITE: &str = "company.requisite.addbyinn";
// Synthetic, deliberately invalid checksums.
const ORG: &str = "0000000001";
const IP: &str = "000000000001";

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

async fn respond(server: &MockServer, route: &str, body: Value, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}crm.{route}")))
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

fn preview() -> Value {
    json!({"title":"Demo","presetId":2,"requisite":{},"address":null,"existingCompaniesId":[]})
}

fn saved(requisite: Value, created: bool, address_created: bool) -> Value {
    json!({"id":7,"requisiteId":requisite,"created":created,"addressCreated":address_created,"future":"private"})
}

#[tokio::test]
async fn lookup_preserves_directory_fields_and_the_actual_preset() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let mut params = InnParams::new(format!("  {ORG} "));
    params.preset_id = Some(Id(9));
    params.extra.insert("extension".into(), Value::Null);
    let mut item = preview();
    item["requisite"] = json!({
        "presetId":2,"name":"Demo","inn":ORG,"kpp":"000","ogrn":"001",
        "companyTitle":"Short","companyFullName":"Full","companyRegistrationDate":"01/02/2000",
        "directorName":"Placeholder","custom":true
    });
    item["address"] = json!({
        "typeId":6,"address1":"Example","address2":"","city":"Test","postalCode":"001",
        "region":"","province":"","country":"Россия","countryCode":"","custom":42
    });
    item["existingCompaniesId"] = json!([3, "8"]);
    item["future"] = json!({"x":1});
    respond(
        &server,
        LOOKUP,
        json!({"inn":ORG,"presetId":9,"extension":null}),
        success(json!({"item":item})),
    )
    .await;
    let row = client.crm().registration().lookup(&params).await.unwrap();
    assert_eq!(row.title, "Demo");
    assert_eq!(row.preset_id, Id(2));
    assert_eq!(row.existing_companies_id, [Id(3), Id(8)]);
    assert_eq!(row.raw.get(), item.to_string());
    let req = &row.requisite;
    assert_eq!(req.preset_id, Some(Id(2)));
    assert_eq!(req.name.as_deref(), Some("Demo"));
    assert_eq!(req.inn.as_deref(), Some(ORG));
    assert_eq!(req.kpp.as_deref(), Some("000"));
    assert_eq!(req.ogrn.as_deref(), Some("001"));
    assert_eq!(req.company_title.as_deref(), Some("Short"));
    assert_eq!(req.company_full_name.as_deref(), Some("Full"));
    assert_eq!(req.company_registration_date.as_deref(), Some("01/02/2000"));
    assert_eq!(req.director_name.as_deref(), Some("Placeholder"));
    assert_eq!(req.raw.get(), item["requisite"].to_string());
    let address = row.address.as_ref().unwrap();
    assert_eq!(address.type_id, Some(Id(6)));
    assert_eq!(address.address2.as_deref(), Some(""));
    assert_eq!(address.country_code.as_deref(), Some(""));
    assert_eq!(address.raw.get(), item["address"].to_string());
    let debug = format!("{row:?} {req:?} {address:?}");
    for private in [ORG, "Demo", "Placeholder", "Example"] {
        assert!(!debug.contains(private));
    }
}

#[tokio::test]
async fn lookup_retries_502_and_accepts_sparse_ip_without_address_or_matches() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let mut item = preview();
    item["requisite"] = json!({"inn":IP});
    for reply in [ResponseTemplate::new(502), success(json!({"item":item}))] {
        respond(&server, LOOKUP, json!({"inn":IP}), reply).await;
    }
    let row = client
        .crm()
        .registration()
        .lookup(&InnParams::new(IP))
        .await
        .unwrap();
    assert!(row.address.is_none());
    assert!(row.existing_companies_id.is_empty());
    assert!(row.requisite.director_name.is_none());
    assert!(row.requisite.preset_id.is_none());
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn writes_use_flat_bodies_and_distinguish_company_and_requisite_ids() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().registration();
    for created in [false, true] {
        let mut params = InnParams::new(IP);
        let mut body = json!({"inn":IP});
        if created {
            params.preset_id = Some(Id(4));
            params.extra.insert("extension".into(), json!("test"));
            body["presetId"] = json!(4);
            body["extension"] = json!("test");
        }
        let company = saved(json!("12"), created, created);
        respond(&server, COMPANY, body.clone(), success(company.clone())).await;
        let result = api.company_add_by_inn(&params).await.unwrap();
        assert_eq!(result.id, Id(7));
        assert_eq!(result.requisite_id, Some(Id(12)));
        assert_eq!(result.created, created);
        assert_eq!(result.address_created, created);
        assert_eq!(result.raw.get(), company.to_string());
        assert!(!format!("{result:?}").contains("private"));

        body["companyId"] = json!(17);
        let requisite = saved(Value::Null, created, !created);
        respond(&server, REQUISITE, body, success(requisite.clone())).await;
        let result = api.requisite_add_by_inn(Id(17), &params).await.unwrap();
        assert_eq!(result.id, Id(7));
        assert_eq!(result.requisite_id, None);
        assert_eq!(result.created, created);
        assert_eq!(result.address_created, !created);
        assert_eq!(result.raw.get(), requisite.to_string());
    }
}

#[tokio::test]
async fn version_and_inputs_are_checked_before_http() {
    let server = MockServer::start().await;
    let v1 = client(&server, "/rest/1/test/");
    let api = v1.crm().registration();
    let params = InnParams::new(ORG);
    for (error, route) in [
        (api.lookup(&params).await.unwrap_err(), LOOKUP),
        (api.company_add_by_inn(&params).await.unwrap_err(), COMPANY),
        (
            api.requisite_add_by_inn(Id(1), &params).await.unwrap_err(),
            REQUISITE,
        ),
    ] {
        assert!(matches!(error, Error::V1Unsupported(name) if name == format!("crm.{route}")));
    }
    let v3 = client(&server, V3);
    let api = v3.crm().registration();
    assert!(matches!(
        api.requisite_add_by_inn(Id(0), &params).await,
        Err(Error::Params(_))
    ));
    let mut invalid = vec![];
    for inn in [
        "",
        " ",
        "000000001",
        "00000000001",
        "0000000000001",
        "0000 00001",
        "+000000001",
        "00000000٠",
        "000000000x",
    ] {
        invalid.push(InnParams::new(inn));
    }
    let mut zero = params.clone();
    zero.preset_id = Some(Id(0));
    invalid.push(zero);
    for field in ["inn", "presetId", "CompanyID", "fields", "auth"] {
        let mut bad = params.clone();
        bad.extra.insert(field.into(), json!(ORG));
        invalid.push(bad);
    }
    for bad in invalid {
        for error in [
            api.lookup(&bad).await.unwrap_err(),
            api.company_add_by_inn(&bad).await.unwrap_err(),
            api.requisite_add_by_inn(Id(1), &bad).await.unwrap_err(),
        ] {
            assert!(matches!(error, Error::Params(_)));
            assert!(!error.to_string().contains(ORG));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn lookup_rejects_null_in_known_requisite_fields() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().registration();
    let params = InnParams::new(ORG);
    for requisite in [
        json!({"inn":null,"presetId":null}),
        json!({"inn":null}),
        json!({"presetId":null}),
        json!({"name":null}),
        json!({"kpp":null}),
        json!({"ogrn":null}),
        json!({"companyTitle":null}),
        json!({"companyFullName":null}),
        json!({"companyRegistrationDate":null}),
        json!({"directorName":null}),
    ] {
        let mut item = preview();
        item["requisite"] = requisite;
        respond(
            &server,
            LOOKUP,
            json!({"inn":ORG}),
            success(json!({"item":item})),
        )
        .await;
        assert!(matches!(api.lookup(&params).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn lookup_accepts_omitted_fields_and_preserves_unknown_nulls() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().registration();
    for requisite in [json!({}), json!({"name":"","extension":null})] {
        let mut item = preview();
        item["requisite"] = requisite.clone();
        respond(
            &server,
            LOOKUP,
            json!({"inn":ORG}),
            success(json!({"item":item})),
        )
        .await;
        let row = api.lookup(&InnParams::new(ORG)).await.unwrap();
        assert!(row.address.is_none());
        assert!(row.requisite.inn.is_none());
        assert!(row.requisite.preset_id.is_none());
        assert_eq!(row.requisite.name.as_deref(), requisite["name"].as_str());
        assert_eq!(row.requisite.raw.get(), requisite.to_string());
    }
}

#[tokio::test]
async fn lookup_rejects_invalid_shapes_and_identifiers() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().registration();
    let mut invalid = vec![preview(), json!({"item":[]}), json!({"items":[preview()]})];
    for name in [
        "title",
        "presetId",
        "requisite",
        "address",
        "existingCompaniesId",
    ] {
        let mut item = preview();
        item.as_object_mut().unwrap().remove(name);
        invalid.push(json!({"item":item}));
    }
    for (key, value) in [
        ("title", Value::Null),
        ("presetId", json!(0)),
        ("requisite", json!([])),
        ("requisite", json!({"inn":IP})),
        ("requisite", json!({"presetId":3})),
        ("requisite", json!({"directorName":42})),
        ("address", json!([])),
        ("address", json!({"typeId":6})),
        (
            "address",
            json!({"typeId":1,"address1":"","address2":"","city":"","postalCode":"","region":"","province":"","country":"","countryCode":""}),
        ),
        ("existingCompaniesId", Value::Null),
        ("existingCompaniesId", json!([0])),
        ("existingCompaniesId", json!([9, 3])),
    ] {
        let mut item = preview();
        item[key] = value;
        invalid.push(json!({"item":item}));
    }
    for result in invalid {
        respond(&server, LOOKUP, json!({"inn":ORG}), success(result)).await;
        assert!(matches!(
            api.lookup(&InnParams::new(ORG)).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn writes_require_distinct_results_and_explicit_booleans() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().registration();
    let params = InnParams::new(ORG);
    for (route, requisite_id) in [(COMPANY, json!(5)), (REQUISITE, Value::Null)] {
        let valid = saved(requisite_id.clone(), true, false);
        let mut invalid = vec![json!({"item":valid}), json!([7, requisite_id, true, false])];
        for key in ["id", "requisiteId", "created", "addressCreated"] {
            let mut result = valid.clone();
            result.as_object_mut().unwrap().remove(key);
            invalid.push(result);
        }
        for (name, value) in [
            ("id", json!(0)),
            ("requisiteId", json!(0)),
            ("created", json!(1)),
            ("addressCreated", Value::Null),
        ] {
            let mut result = valid.clone();
            result[name] = value;
            invalid.push(result);
        }
        let mut body = json!({"inn":ORG});
        if route == COMPANY {
            invalid.push(saved(Value::Null, true, false));
            invalid.push(saved(json!(5), false, true));
        } else {
            body["companyId"] = json!(1);
            invalid.push(saved(json!(5), true, false));
        }
        let repeated = ResponseTemplate::new(200).set_body_raw(
            format!(r#"{{"result":{{"id":1,"id":2,"requisiteId":{requisite_id},"created":true,"addressCreated":false}}}}"#),
            "application/json",
        );
        for response in invalid.into_iter().map(success).chain([repeated]) {
            respond(&server, route, body.clone(), response).await;
            let result = if route == COMPANY {
                api.company_add_by_inn(&params).await
            } else {
                api.requisite_add_by_inn(Id(1), &params).await
            };
            assert!(matches!(result, Err(Error::Protocol(_))));
        }
    }
}

#[tokio::test]
async fn directory_and_permission_errors_keep_api_details() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().registration();
    let mut params = InnParams::new(ORG);
    params.preset_id = Some(Id(3));
    for (route, status, code) in [
        (LOOKUP, 400, "DIRECTORY_COUNTRY_NOT_SUPPORTED"),
        (LOOKUP, 404, "ORGANIZATION_NOT_FOUND"),
        (COMPANY, 400, "COMPANY_EXISTS_NOT_ACCESSIBLE"),
        (
            REQUISITE,
            400,
            "BITRIX_REST_V3_EXCEPTION_ENTITYNOTFOUNDEXCEPTION",
        ),
    ] {
        let mut body = json!({"inn":ORG,"presetId":3});
        if route == REQUISITE {
            body["companyId"] = json!(1);
        }
        let response =
            json!({"error":{"code":code,"message":"restricted","details":{"companyId":1}}});
        respond(
            &server,
            route,
            body,
            ResponseTemplate::new(status).set_body_json(&response),
        )
        .await;
        let error = match route {
            LOOKUP => api.lookup(&params).await.unwrap_err(),
            COMPANY => api.company_add_by_inn(&params).await.unwrap_err(),
            _ => api.requisite_add_by_inn(Id(1), &params).await.unwrap_err(),
        };
        assert!(error.is_code(code));
        assert_eq!(error.api().unwrap().raw_body, response.to_string());
        assert_eq!(partial_company_id(&error), None);
    }
}

#[tokio::test]
async fn partial_writes_use_only_structured_company_id_and_never_complete_automatically() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().registration();
    let params = InnParams::new(ORG);
    for (details, expected) in [
        (
            json!({"companyId":17,"completeWith":format!("crm.{0}.addByInn", "company.requisite")}),
            Some(Id(17)),
        ),
        (json!({"companyId":0}), None),
        (json!({}), None),
        (json!([17]), None),
    ] {
        let response =
            json!({"error":{"code":"PARTIALLY_APPLIED","message":"company 999","details":details}});
        for route in [COMPANY, REQUISITE] {
            let mut body = json!({"inn":ORG});
            if route == REQUISITE {
                body["companyId"] = json!(17);
            }
            respond(
                &server,
                route,
                body,
                ResponseTemplate::new(400).set_body_json(&response),
            )
            .await;
            let error = if route == COMPANY {
                api.company_add_by_inn(&params).await.unwrap_err()
            } else {
                api.requisite_add_by_inn(Id(17), &params).await.unwrap_err()
            };
            assert!(error.is_code("PARTIALLY_APPLIED"));
            assert_eq!(partial_company_id(&error), expected);
            assert_eq!(error.api().unwrap().raw_body, response.to_string());
        }
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 8);
}

#[tokio::test]
async fn neither_write_replays_a_code_less_502() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let api = client.crm().registration();
    let params = InnParams::new(ORG);
    respond(
        &server,
        COMPANY,
        json!({"inn":ORG}),
        ResponseTemplate::new(502),
    )
    .await;
    respond(
        &server,
        REQUISITE,
        json!({"companyId":1,"inn":ORG}),
        ResponseTemplate::new(502),
    )
    .await;
    for error in [
        api.company_add_by_inn(&params).await.unwrap_err(),
        api.requisite_add_by_inn(Id(1), &params).await.unwrap_err(),
    ] {
        assert_eq!(error.api().unwrap().http_status, 502);
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn disabled_preset_preserves_field_validation_without_printing_private_data() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let mut params = InnParams::new(ORG);
    params.preset_id = Some(Id(3));
    let code = "BITRIX_REST_V3_EXCEPTION_VALIDATION_REQUESTVALIDATIONEXCEPTION";
    let response = json!({"error":{
        "code":code, "message":format!("Cannot register {ORG}"),
        "validation":[{"field":"presetId","message":"Disabled preset"}]
    }});
    respond(
        &server,
        COMPANY,
        json!({"inn":ORG,"presetId":3}),
        ResponseTemplate::new(400).set_body_json(response),
    )
    .await;
    let error = client
        .crm()
        .registration()
        .company_add_by_inn(&params)
        .await
        .unwrap_err();
    assert!(error.is_code(code));
    let validation = &error.api().unwrap().validation;
    assert_eq!(validation.len(), 1);
    assert_eq!(validation[0].field, "presetId");
    assert_eq!(validation[0].message, "Disabled preset");
    assert!(!format!("{error} {error:?}").contains(ORG));
}

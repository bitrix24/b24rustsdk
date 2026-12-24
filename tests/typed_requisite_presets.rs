#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::requisites::{presets::FieldKind, Owner};
use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V3: &str = "/rest/api/1/test/";
const OWNERS: [Owner; 2] = [Owner::Company, Owner::Contact];

fn client(server: &MockServer, base: &str) -> Client {
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .no_proxy()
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
    format!("crm.{kind}.requisite.preset.{action}")
}

async fn reply(server: &MockServer, owner: Owner, action: &str, body: Value, envelope: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}{}", name(owner, action))))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn preset(owner: Owner) -> Value {
    json!({
        "id":"7","name":"Example","isDefault":owner == Owner::Company,"sort":510,
        "fields":[
            {"name":"inn","kind":"requisiteField","title":"","inShortList":true,"sort":10},
            {"name":"","kind":"address","title":"","inShortList":false,"sort":20},
            {"name":"UF_DEMO","kind":"userField","title":"Label","inShortList":false,"sort":20,
             "settings":{"default":"private-marker"}}
        ],
        "future":["private-marker",null]
    })
}

#[tokio::test]
async fn get_uses_only_numeric_id_and_preserves_owner_default_field_order_and_extensions() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for owner in OWNERS {
        let row = preset(owner);
        reply(
            &server,
            owner,
            "get",
            json!({"id":7}),
            json!({"result":{"item":row}}),
        )
        .await;
        let item = client
            .crm()
            .requisites(owner)
            .preset_get(Id(7))
            .await
            .unwrap();
        assert_eq!(item.id, Id(7));
        assert_eq!(item.name, "Example");
        assert_eq!(item.is_default, owner == Owner::Company);
        assert_eq!(item.sort, 510);
        assert_eq!(item.country_id, None);
        assert_eq!(item.fields.len(), 3);
        assert_eq!(item.fields[0].kind, FieldKind::RequisiteField);
        assert_eq!(item.fields[0].name, "inn");
        assert!(item.fields[0].in_short_list);
        assert_eq!(item.fields[1].kind, FieldKind::Address);
        assert!(item.fields[1].name.is_empty() && item.fields[1].title.is_empty());
        assert!(!item.fields[1].in_short_list);
        let custom = &item.fields[2];
        assert_eq!(custom.kind, FieldKind::UserField);
        assert_eq!(custom.title, "Label");
        assert_eq!(custom.sort, 20);
        assert_eq!(custom.extra["settings"]["default"], "private-marker");
        assert_eq!(item.extra.len(), 1);
        assert_eq!(item.extra["future"], json!(["private-marker", null]));
        assert_eq!(serde_json::from_str::<Value>(item.raw.get()).unwrap(), row);
        assert_eq!(
            serde_json::from_str::<Value>(custom.raw.get()).unwrap(),
            row["fields"][2]
        );
        assert!(!format!("{item:?} {custom:?}").contains("private-marker"));
    }
}

#[tokio::test]
async fn list_preserves_sort_priority_and_returns_all_presets_in_one_request() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let params = ListParams {
        order: Order(vec![Sort::desc("sort"), Sort::asc("id")]),
        ..Default::default()
    };
    for owner in OWNERS {
        let api = client.crm().requisites(owner);
        let mut first = preset(owner);
        first["countryId"] = json!("2");
        let second = json!({
            "id":1, "name":"Personal", "countryId":1, "sort":0,
            "isDefault":owner == Owner::Contact, "fields":[]
        });
        reply(
            &server,
            owner,
            "list",
            json!({"order":{"sort":"desc","id":"asc"}}),
            json!({"result":{"items":[first,second]}}),
        )
        .await;
        let rows = api.preset_list(&params).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].id, rows[0].country_id), (Id(7), Some(Id(2))));
        assert_eq!(rows[0].is_default, owner == Owner::Company);
        assert_eq!(rows[0].fields[1].kind, FieldKind::Address);
        assert_eq!((rows[1].id, rows[1].country_id), (Id(1), Some(Id(1))));
        assert_eq!(rows[1].sort, 0);
        assert!(rows[1].fields.is_empty());
        let requests = server.received_requests().await.unwrap();
        let sent = std::str::from_utf8(&requests.last().unwrap().body).unwrap();
        assert!(sent.contains(r#""order":{"sort":"desc","id":"asc"}"#));
        reply(
            &server,
            owner,
            "list",
            json!({}),
            json!({"result":{"items":[]}}),
        )
        .await;
        assert!(api
            .preset_list(&Default::default())
            .await
            .unwrap()
            .is_empty());
    }
}

#[tokio::test]
async fn v1_fails_before_validation_and_unsupported_list_parameters_never_reach_http() {
    let server = MockServer::start().await;
    let v1 = client(&server, "/rest/1/test/");
    let v3 = client(&server, V3);
    let invalid = [
        ListParams {
            filter: Some(vec![json!(["id", "=", 7])]),
            ..Default::default()
        },
        ListParams {
            filter: Some(vec![]),
            ..Default::default()
        },
        ListParams {
            select: Some(vec!["id".into()]),
            ..Default::default()
        },
        ListParams {
            select: Some(vec![]),
            ..Default::default()
        },
        ListParams {
            pagination: Some(Pagination::default()),
            ..Default::default()
        },
        ListParams {
            pagination: Some(Pagination {
                limit: Some(10),
                ..Default::default()
            }),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::asc("name")]),
            ..Default::default()
        },
        ListParams {
            order: Order(vec![Sort::desc("id"), Sort::asc("id")]),
            ..Default::default()
        },
    ];
    for owner in OWNERS {
        let legacy = v1.crm().requisites(owner);
        for (action, error) in [
            ("get", legacy.preset_get(Id(0)).await.unwrap_err()),
            ("list", legacy.preset_list(&invalid[0]).await.unwrap_err()),
        ] {
            assert!(matches!(error, Error::V1Unsupported(method) if method == name(owner,action)));
        }
        let api = v3.crm().requisites(owner);
        assert!(matches!(api.preset_get(Id(0)).await, Err(Error::Params(_))));
        for params in &invalid {
            assert!(matches!(
                api.preset_list(params).await,
                Err(Error::Params(_))
            ));
        }
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn malformed_envelopes_and_wrong_ids_fail_for_both_owners() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for owner in OWNERS {
        let api = client.crm().requisites(owner);
        let mut item = preset(owner);
        item["id"] = json!(9);
        for result in [
            Value::Null,
            json!([preset(owner)]),
            preset(owner),
            json!({"item":[]}),
            json!({"item":null}),
            json!({"item":item}),
        ] {
            reply(
                &server,
                owner,
                "get",
                json!({"id":7}),
                json!({"result":result}),
            )
            .await;
            assert!(matches!(
                api.preset_get(Id(7)).await,
                Err(Error::Protocol(_))
            ));
        }
        item["countryId"] = json!(0);
        for result in [
            Value::Null,
            json!([]),
            json!([[]]),
            json!({"items":{}}),
            json!({"items":[[]]}),
            json!({"items":[null]}),
            json!({"items":[preset(owner)]}),
            json!({"items":[item]}),
        ] {
            reply(&server, owner, "list", json!({}), json!({"result":result})).await;
            assert!(matches!(
                api.preset_list(&Default::default()).await,
                Err(Error::Protocol(_))
            ));
        }
    }
}

#[tokio::test]
async fn an_unknown_field_kind_keeps_the_preset_readable() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for owner in OWNERS {
        let mut row = preset(owner);
        row["countryId"] = json!(1);
        row["fields"][0]["kind"] = json!("signature");
        reply(
            &server,
            owner,
            "get",
            json!({"id":7}),
            json!({"result":{"item":row}}),
        )
        .await;
        let preset = client
            .crm()
            .requisites(owner)
            .preset_get(Id(7))
            .await
            .unwrap();
        assert_eq!(preset.fields[0].kind, FieldKind::Unknown);
        assert!(preset.fields[0].raw.get().contains("signature"));
        assert_eq!(preset.fields[1].kind, FieldKind::Address);
    }
}

#[tokio::test]
async fn malformed_composition_rejects_the_entire_response() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for owner in OWNERS {
        let api = client.crm().requisites(owner);
        let mut valid = preset(owner);
        valid["countryId"] = json!(1);
        for (path, invalid) in [
            ("/id", json!(0)),
            ("/id", json!("bad")),
            ("/isDefault", json!("Y")),
            ("/sort", json!(false)),
            ("/fields", Value::Null),
            ("/fields", json!({})),
            ("/fields/0", json!({})),
            ("/fields/0", json!(["inn", "requisiteField", "", true, 10])),
            ("/fields/0/kind", json!({"address":null})),
            ("/fields/0/kind", json!(7)),
            ("/fields/0/name", json!("")),
            ("/fields/1/name", json!("city")),
            ("/fields/1/inShortList", json!(1)),
            ("/fields/2/sort", json!(3.5)),
        ] {
            let mut row = valid.clone();
            *row.pointer_mut(path).unwrap() = invalid;
            reply(
                &server,
                owner,
                "get",
                json!({"id":7}),
                json!({"result":{"item":row}}),
            )
            .await;
            assert!(
                matches!(api.preset_get(Id(7)).await, Err(Error::Protocol(_))),
                "{path}"
            );
            reply(
                &server,
                owner,
                "list",
                json!({}),
                json!({"result":{"items":[valid,row]}}),
            )
            .await;
            assert!(
                matches!(
                    api.preset_list(&Default::default()).await,
                    Err(Error::Protocol(_))
                ),
                "{path}"
            );
        }
    }
}

#[tokio::test]
async fn both_reads_retry_a_gateway_failure_but_preserve_api_rejections() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for owner in OWNERS {
        let api = client.crm().requisites(owner);
        for (action, body, result) in [
            ("get", json!({"id":7}), json!({"item":preset(owner)})),
            ("list", json!({}), json!({"items":[]})),
        ] {
            Mock::given(method("POST"))
                .and(path(format!("{V3}{}", name(owner, action))))
                .and(body_json(body.clone()))
                .respond_with(ResponseTemplate::new(502).set_body_string("Bad Gateway"))
                .up_to_n_times(1)
                .expect(1)
                .mount(&server)
                .await;
            reply(
                &server,
                owner,
                action,
                body.clone(),
                json!({"result":result}),
            )
            .await;
            let denied = json!({
                "error":{"code":"BITRIX_REST_V3_EXCEPTION_ACCESSDENIEDEXCEPTION","message":"Denied"}
            });
            Mock::given(method("POST"))
                .and(path(format!("{V3}{}", name(owner, action))))
                .and(body_json(body))
                .respond_with(ResponseTemplate::new(403).set_body_json(denied))
                .expect(1)
                .mount(&server)
                .await;
        }
        assert_eq!(api.preset_get(Id(7)).await.unwrap().id, Id(7));
        assert!(api
            .preset_list(&Default::default())
            .await
            .unwrap()
            .is_empty());
        for error in [
            api.preset_get(Id(7)).await.unwrap_err(),
            api.preset_list(&Default::default()).await.unwrap_err(),
        ] {
            assert!(error.is_code("BITRIX_REST_V3_EXCEPTION_ACCESSDENIEDEXCEPTION"));
            assert_eq!(error.api().unwrap().attempt, 1);
        }
    }
}

mod v1 {
    use super::{client, V3};
    use bitrix24::typed::requisite_presets::{
        ListParams, Order, PresetFields, Sort, SortIndex, YesNo, REQUISITE,
    };
    use bitrix24::{Error, Id};
    use serde_json::{json, Value};
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const ID: Id = Id(41);
    const PRIVATE: &str = "private-marker";

    async fn expect(server: &MockServer, action: &str, body: Value, response: ResponseTemplate) {
        Mock::given(method("POST"))
            .and(path(format!(
                "/rest/1/test/crm.requisite.preset.{action}.json"
            )))
            .and(body_json(body))
            .respond_with(response)
            .up_to_n_times(1)
            .expect(1)
            .mount(server)
            .await;
    }

    async fn reply(server: &MockServer, action: &str, body: Value, result: Value) {
        expect(
            server,
            action,
            body,
            ResponseTemplate::new(200).set_body_json(json!({"result":result})),
        )
        .await;
    }

    fn patch() -> PresetFields {
        PresetFields {
            name: Some("Example".into()),
            ..Default::default()
        }
    }

    #[tokio::test]
    async fn direct_field_map_and_preset_preserve_v1_types_and_raw() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        let api = client.requisite_presets();
        reply(&server, "fields", json!({}), json!({
        "ID":{"type":"integer","isReadOnly":true},
        "COUNTRY_ID":{"type":"integer","isImmutable":true,"isRequired":true},
        "ACTIVE":{"type":"char","isDynamic":false,"isMultiple":false,"title":PRIVATE,"future":123}
    })).await;
        let fields = api.fields().await.unwrap();
        assert_eq!(fields["ID"].is_read_only, Some(true));
        assert_eq!(fields["COUNTRY_ID"].is_immutable, Some(true));
        assert_eq!(fields["COUNTRY_ID"].is_required, Some(true));
        assert_eq!(fields["ACTIVE"].field_type.as_deref(), Some("char"));
        assert_eq!(fields["ACTIVE"].is_multiple, Some(false));
        assert_eq!(fields["ACTIVE"].is_dynamic, Some(false));
        assert!(fields["ACTIVE"].raw.get().contains("future"));
        assert!(!format!("{fields:?}").contains(PRIVATE));

        let row = json!({
            "ID":"41","ENTITY_TYPE_ID":"8","COUNTRY_ID":1,"ACTIVE":"N","SORT":"0",
            "DATE_CREATE":"2025-01-02T03:04:05+03:00","DATE_MODIFY":"","CREATED_BY_ID":"7",
            "MODIFY_BY_ID":null,"XML_ID":"0001","NAME":PRIVATE,"FUTURE":{"key":42}
        });
        reply(&server, "get", json!({"id":41}), row.clone()).await;
        let item = api.get(ID).await.unwrap();
        assert_eq!(item.id, Some(ID));
        assert_eq!(item.entity_type_id, Some(REQUISITE));
        assert_eq!(item.country_id, Some(Id(1)));
        assert_eq!(item.active, Some(YesNo::No));
        assert_eq!(item.sort, Some(SortIndex(0)));
        assert_eq!(item.created_by_id, Some(Id(7)));
        assert_eq!(item.date_modify.as_deref(), Some(""));
        assert!(item.modify_by_id.is_none());
        assert_eq!(item.xml_id.as_deref(), Some("0001"));
        assert_eq!(serde_json::from_str::<Value>(item.raw.get()).unwrap(), row);
        assert!(!format!("{item:?}").contains(PRIVATE));
    }

    #[tokio::test]
    async fn list_preserves_projection_order_filters_and_outer_offsets() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        let api = client.requisite_presets();
        let mut params = ListParams {
            select: Some(vec!["NAME".into(), "SORT".into()]),
            filter: Some(
                [
                    ("@COUNTRY_ID".into(), json!([1, 4])),
                    ("=ACTIVE".into(), json!("N")),
                    ("!=%NAME".into(), json!("old%")),
                ]
                .into_iter()
                .collect(),
            ),
            order: Order(vec![Sort::desc("SORT"), Sort::asc("ID")]),
            start: Some(0),
        };
        let mut body = json!({"select":["NAME","SORT"],"order":{"SORT":"DESC","ID":"ASC"},
        "filter":{"@COUNTRY_ID":[1,4],"=ACTIVE":"N","!=%NAME":"old%"},"start":0});
        let page = json!({"result":[{"NAME":PRIVATE,"SORT":10},{"NAME":"Second","SORT":0}],"next":"50","total":"51"});
        expect(
            &server,
            "list",
            body.clone(),
            ResponseTemplate::new(200).set_body_json(page),
        )
        .await;
        let page = api.list(&params).await.unwrap();
        assert_eq!((page.next, page.total), (Some(50), Some(51)));
        assert_eq!(page.presets[0].name.as_deref(), Some(PRIVATE));
        assert!(page.presets[0].id.is_none());
        assert_eq!(page.presets[1].sort, Some(SortIndex(0)));
        assert!(!format!("{page:?}").contains(PRIVATE));
        let requests = server.received_requests().await.unwrap();
        assert!(std::str::from_utf8(&requests[0].body)
            .unwrap()
            .contains(r#""order":{"SORT":"DESC","ID":"ASC"}"#));
        params.start = page.next;
        body["start"] = json!(50);
        reply(&server, "list", body, json!([{"NAME":"Last","SORT":null}])).await;
        let last = api.list(&params).await.unwrap();
        assert_eq!((last.total, last.next), (None, None));
        assert!(last.presets[0].sort.is_none());

        expect(
            &server,
            "list",
            json!({"select":[]}),
            ResponseTemplate::new(200).set_body_json(json!({"result":[],"total":0,"next":0})),
        )
        .await;
        let empty = api
            .list(&ListParams {
                select: Some(vec![]),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!((empty.next, empty.total), (Some(0), Some(0)));
        assert!(empty.presets.is_empty());
    }

    #[tokio::test]
    async fn countries_use_portal_ids_and_iso_codes_in_server_order() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        reply(
            &server,
            "countries",
            json!({}),
            json!([
                {"ID":"46","CODE":"DE","TITLE":"Германия","future":PRIVATE},
                {"ID":1,"CODE":"RU","TITLE":"Россия"}
            ]),
        )
        .await;
        let rows = client.requisite_presets().countries().await.unwrap();
        assert_eq!(rows[0].id, Some(Id(46)));
        assert_eq!(rows[0].code.as_deref(), Some("DE"));
        assert_eq!(rows[1].title.as_deref(), Some("Россия"));
        assert!(rows[0].raw.get().contains(PRIVATE));
        assert!(!format!("{rows:?}").contains(PRIVATE));
    }

    #[tokio::test]
    async fn writes_use_only_documented_fields_and_return_scalar_id_or_boolean() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        let api = client.requisite_presets();
        let mut fields = PresetFields::new(Id(1), "Example");
        fields.active = Some(YesNo::No);
        fields.sort = Some(0);
        fields.xml_id = Some("0001".into());
        fields.extra.insert("NAME".into(), json!("shadowed"));
        reply(
            &server,
            "add",
            json!({"fields":{"ENTITY_TYPE_ID":8,"COUNTRY_ID":1,"NAME":"Example",
        "XML_ID":"0001","SORT":0,"ACTIVE":"N"}}),
            json!("41"),
        )
        .await;
        let id = api.add(&fields).await.unwrap();
        assert_eq!(id, ID);
        let mut changes = patch();
        changes.sort = Some(0);
        changes.active = Some(YesNo::Yes);
        for status in [false, true] {
            reply(
                &server,
                "update",
                json!({"id":41,"fields":{"NAME":"Example","ACTIVE":"Y","SORT":0}}),
                json!(status),
            )
            .await;
            assert_eq!(api.update(id, &changes).await.unwrap(), status);
            reply(&server, "delete", json!({"id":41}), json!(status)).await;
            assert_eq!(api.delete(id).await.unwrap(), status);
        }
    }

    #[tokio::test]
    async fn wrong_version_precedes_validation_for_every_route() {
        let server = MockServer::start().await;
        let client = client(&server, V3);
        let api = client.requisite_presets();
        for (action, error) in [
            ("fields", api.fields().await.unwrap_err()),
            ("get", api.get(Id(0)).await.unwrap_err()),
            ("list", api.list(&ListParams::default()).await.unwrap_err()),
            ("countries", api.countries().await.unwrap_err()),
            ("add", api.add(&Default::default()).await.unwrap_err()),
            (
                "update",
                api.update(Id(0), &Default::default()).await.unwrap_err(),
            ),
            ("delete", api.delete(Id(0)).await.unwrap_err()),
        ] {
            assert!(
                matches!(error, Error::V3Unsupported(name) if name==format!("crm.requisite.preset.{action}"))
            );
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn exact_list_filter_checks_returned_ids_without_expanding_projections() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        let api = client.requisite_presets();
        for (key, value, matching) in [
            ("=ID", json!(41), json!("041")),
            ("ID", json!("041"), json!(41)),
        ] {
            let mut params = ListParams {
                filter: Some([(key.into(), value)].into_iter().collect()),
                ..Default::default()
            };
            reply(&server, "list", json!(params), json!([{"ID":42}])).await;
            assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
            reply(&server, "list", json!(params), json!([{"ID":matching}])).await;
            assert_eq!(api.list(&params).await.unwrap().presets[0].id, Some(ID));
            params.select = Some(vec!["NAME".into()]);
            reply(&server, "list", json!(params), json!([{"NAME":"Example"}])).await;
            assert!(api.list(&params).await.unwrap().presets[0].id.is_none());
            reply(
                &server,
                "list",
                json!(params),
                json!([{"NAME":"Example","ID":"42"}]),
            )
            .await;
            assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
        }
        let params = ListParams {
            filter: Some(
                [("@ID".into(), json!(["041", 42])), (">ID".into(), json!(0))]
                    .into_iter()
                    .collect(),
            ),
            ..Default::default()
        };
        reply(
            &server,
            "list",
            json!(params),
            json!([{"ID":41},{"ID":"42"}]),
        )
        .await;
        assert_eq!(api.list(&params).await.unwrap().presets.len(), 2);
    }

    #[tokio::test]
    async fn invalid_ids_fields_and_queries_do_not_send_http() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        let api = client.requisite_presets();
        for error in [
            api.get(Id(0)).await.unwrap_err(),
            api.delete(Id(0)).await.unwrap_err(),
            api.update(Id(0), &patch()).await.unwrap_err(),
            api.add(&patch()).await.unwrap_err(),
            api.add(&PresetFields::new(Id(0), "Example"))
                .await
                .unwrap_err(),
            api.add(&PresetFields::new(Id(1), " ")).await.unwrap_err(),
            api.update(ID, &PresetFields::new(Id(1), "Example"))
                .await
                .unwrap_err(),
            api.update(
                ID,
                &PresetFields {
                    sort: Some(0),
                    ..Default::default()
                },
            )
            .await
            .unwrap_err(),
        ] {
            assert!(matches!(error, Error::Params(_)));
        }
        let mut wrong_type = PresetFields::new(Id(1), "Example");
        wrong_type.entity_type_id = Some(bitrix24::typed::requisite_presets::EntityTypeId::CONTACT);
        assert!(matches!(api.add(&wrong_type).await, Err(Error::Params(_))));
        for (key, value) in [
            ("ID", json!(1)),
            ("id", json!(1)),
            ("DATE_CREATE", json!("")),
            ("COUNTRY_ID", json!(1)),
            ("ENTITY_TYPE_ID", json!(8)),
            ("ACTIVE", json!(false)),
            ("SORT", json!("0")),
            ("XML_ID", json!("#CRM_REQUISITE_PRESET_DEF_PRIVATE")),
        ] {
            let mut change = patch();
            change.extra.insert(key.into(), value);
            assert!(matches!(
                api.update(ID, &change).await,
                Err(Error::Params(_))
            ));
        }
        for params in [
            ListParams {
                filter: Some([("@ID".into(), json!([{}]))].into_iter().collect()),
                ..Default::default()
            },
            ListParams {
                filter: Some([("!@ID".into(), json!([41, false]))].into_iter().collect()),
                ..Default::default()
            },
            ListParams {
                filter: Some(
                    [("ID".into(), json!("041")), ("=ID".into(), json!(42))]
                        .into_iter()
                        .collect(),
                ),
                ..Default::default()
            },
            ListParams {
                select: Some(vec!["bad".into()]),
                ..Default::default()
            },
            ListParams {
                order: Order(vec![Sort::asc("ID"), Sort::desc("ID")]),
                ..Default::default()
            },
            ListParams {
                order: Order(vec![Sort::desc("BAD")]),
                ..Default::default()
            },
            ListParams {
                filter: Some([("@ID".into(), json!(1))].into_iter().collect()),
                ..Default::default()
            },
            ListParams {
                filter: Some([("=BAD".into(), json!(0))].into_iter().collect()),
                ..Default::default()
            },
        ] {
            assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn invalid_wrappers_and_conflicting_identity_are_protocol_errors() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        let api = client.requisite_presets();
        for result in [
            json!([]),
            json!({"fields":{"ID":{"type":"integer"}}}),
            json!({"NAME":{}}),
            json!({"ID":[]}),
        ] {
            reply(&server, "fields", json!({}), result).await;
            assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
        }
        for result in [
            json!([]),
            json!({}),
            json!({"item":{"ID":41}}),
            json!({"ID":42}),
            json!({"ID":"0"}),
            json!({"ID":41,"id":42}),
            json!({"ID":41,"COUNTRY_ID":0}),
            json!({"ID":41,"ENTITY_TYPE_ID":4}),
            json!({"ID":41,"ACTIVE":false}),
        ] {
            reply(&server, "get", json!({"id":41}), result).await;
            assert!(matches!(api.get(ID).await, Err(Error::Protocol(_))));
        }
        for (action, raw) in [
            (
                "fields",
                r#"{"result":{"NAME":{"type":"string"},"NAME":{"type":"char"}}}"#,
            ),
            ("get", r#"{"result":{"ID":42,"ID":41}}"#),
        ] {
            let body = if action == "get" {
                json!({"id":41})
            } else {
                json!({})
            };
            expect(
                &server,
                action,
                body,
                ResponseTemplate::new(200).set_body_raw(raw, "application/json"),
            )
            .await;
            let error = if action == "get" {
                api.get(ID).await.unwrap_err()
            } else {
                api.fields().await.unwrap_err()
            };
            assert!(matches!(error, Error::Protocol(_)));
        }
        for result in [
            json!({"items":[]}),
            json!([[]]),
            json!([{"ID":"41"},{"ID":41}]),
            json!([{"NAME":"x"}]),
            json!([{"ID":0}]),
        ] {
            reply(&server, "list", json!({}), result).await;
            assert!(matches!(
                api.list(&Default::default()).await,
                Err(Error::Protocol(_))
            ));
        }
        for (key, row) in [
            ("ID", json!({})),
            ("*", json!({})),
            ("NAME", json!({"ID":0})),
            ("NAME", json!({"item":{"NAME":"x"}})),
        ] {
            reply(&server, "list", json!({"select":[key]}), json!([row])).await;
            let params = ListParams {
                select: Some(vec![key.into()]),
                ..Default::default()
            };
            assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
        }
        for result in [
            json!({}),
            json!([{}]),
            json!([{"ID":0,"CODE":"RU","TITLE":"A"}]),
            json!([{"ID":1,"CODE":"RUS","TITLE":"A"}]),
            json!([{"ID":1,"CODE":"RU","TITLE":"A"},{"ID":"1","CODE":"DE","TITLE":"B"}]),
            json!([{"ID":1,"CODE":"RU","TITLE":"A"},{"ID":2,"CODE":"RU","TITLE":"B"}]),
        ] {
            reply(&server, "countries", json!({}), result).await;
            assert!(matches!(api.countries().await, Err(Error::Protocol(_))));
        }
    }

    #[tokio::test]
    async fn malformed_write_results_do_not_confirm_or_replay() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        let api = client.requisite_presets();
        for result in [
            json!(0),
            json!("0"),
            json!({"ID":41}),
            json!(true),
            json!([41]),
        ] {
            reply(
                &server,
                "add",
                json!({"fields":{"ENTITY_TYPE_ID":8,"COUNTRY_ID":1,"NAME":"Example"}}),
                result,
            )
            .await;
            assert!(matches!(
                api.add(&PresetFields::new(Id(1), "Example")).await,
                Err(Error::Protocol(_))
            ));
        }
        for result in [
            json!(0),
            json!("false"),
            Value::Null,
            json!({"result":true}),
        ] {
            reply(
                &server,
                "update",
                json!({"id":41,"fields":{"NAME":"Example"}}),
                result.clone(),
            )
            .await;
            assert!(matches!(
                api.update(ID, &patch()).await,
                Err(Error::Protocol(_))
            ));
            reply(&server, "delete", json!({"id":41}), result).await;
            assert!(matches!(api.delete(ID).await, Err(Error::Protocol(_))));
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 13);
    }

    #[tokio::test]
    async fn only_reads_replay_after_ambiguous_gateway_errors() {
        let server = MockServer::start().await;
        let client = client(&server, "/rest/1/test/");
        let api = client.requisite_presets();
        for (action, body, result) in [
            ("fields", json!({}), json!({"NAME":{"type":"string"}})),
            ("get", json!({"id":41}), json!({"ID":41})),
            ("list", json!({}), json!([])),
            ("countries", json!({}), json!([])),
        ] {
            expect(&server, action, body.clone(), ResponseTemplate::new(502)).await;
            reply(&server, action, body, result).await;
        }
        api.fields().await.unwrap();
        api.get(ID).await.unwrap();
        api.list(&Default::default()).await.unwrap();
        api.countries().await.unwrap();
        for (action, body) in [
            (
                "add",
                json!({"fields":{"ENTITY_TYPE_ID":8,"COUNTRY_ID":1,"NAME":"Example"}}),
            ),
            ("update", json!({"id":41,"fields":{"NAME":"Example"}})),
            ("delete", json!({"id":41})),
        ] {
            expect(&server, action, body, ResponseTemplate::new(502)).await;
        }
        for error in [
            api.add(&PresetFields::new(Id(1), "Example"))
                .await
                .unwrap_err(),
            api.update(ID, &patch()).await.unwrap_err(),
            api.delete(ID).await.unwrap_err(),
        ] {
            assert!(matches!(error,Error::Api(e) if e.http_status==502 && e.attempt==1));
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 11);
    }
}

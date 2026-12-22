#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::restv3::{Direction, GetParams, ListParams, Order, Pagination, Sort};
use bitrix24::typed::{crm, tasks, user};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V1: &str = "/rest/1/test/";
const V3: &str = "/rest/api/1/test/";

fn client(server: &MockServer, base: &str) -> Client {
    Client::builder(format!("{}{base}", server.uri()))
        .allow_http_loopback()
        .retry(Retry {
            max_attempts: 2,
            base_delay: Duration::from_millis(1),
            max_delay: Duration::from_millis(1),
        })
        .build()
        .unwrap()
}

async fn expect_post(server: &MockServer, endpoint: &str, body: Value, envelope: Value) {
    Mock::given(method("POST"))
        .and(path(endpoint))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn v3(server: &MockServer, name: &str, body: Value, result: Value) {
    expect_post(
        server,
        &format!("{V3}{name}"),
        body,
        json!({"result":result}),
    )
    .await;
}

fn task_add() -> tasks::AddParams {
    tasks::AddParams {
        title: "Review".into(),
        creator_id: Id(29),
        responsible_id: Id(42),
        fields: Default::default(),
    }
}

#[tokio::test]
async fn mismatched_endpoints_reject_every_method_before_http() {
    let server = MockServer::start().await;
    let v1 = client(&server, V1);
    let v3 = client(&server, V3);
    let get = GetParams::new(Id(1));
    let list = ListParams::default();

    macro_rules! requires_v3 {
        ($call:expr, $name:literal) => {
            assert!(matches!($call.await, Err(Error::V1Unsupported($name))));
        };
    }
    let users = v3.user();
    assert!(matches!(
        users.profile().await,
        Err(Error::V3Unsupported("profile"))
    ));
    assert!(matches!(
        users.current().await,
        Err(Error::V3Unsupported("user.current"))
    ));
    assert!(matches!(
        users.get(&Default::default()).await,
        Err(Error::V3Unsupported("user.get"))
    ));

    let crm = v1.crm();
    requires_v3!(crm.deal_get(&get), "crm.deal.get");
    requires_v3!(crm.deal_list(&list), "crm.deal.list");
    requires_v3!(crm.deal_add(&Default::default()), "crm.deal.add");
    requires_v3!(crm.contact_get(&get), "crm.contact.get");
    requires_v3!(crm.contact_list(&list), "crm.contact.list");
    requires_v3!(crm.contact_add(&Default::default()), "crm.contact.add");
    requires_v3!(
        crm.contact_update(Id(1), &Default::default()),
        "crm.contact.update"
    );
    requires_v3!(crm.company_get(&get), "crm.company.get");
    requires_v3!(crm.company_list(&list), "crm.company.list");
    requires_v3!(crm.company_add(&Default::default()), "crm.company.add");
    requires_v3!(
        crm.company_update(Id(1), &Default::default()),
        "crm.company.update"
    );
    let tasks = v1.tasks();
    requires_v3!(tasks.get(&get), "tasks.task.get");
    requires_v3!(tasks.list(&list), "tasks.task.list");
    requires_v3!(tasks.add(&task_add()), "tasks.task.add");
    requires_v3!(
        tasks.update(Id(1), &Default::default()),
        "tasks.task.update"
    );
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn user_reads_use_v1_names_and_preserve_empty_profiles_and_paging() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let users = client.user();
    for result in [json!({"ID":"52","ADMIN":true,"TIME_ZONE":null}), json!([])] {
        expect_post(
            &server,
            &format!("{V1}profile.json"),
            json!({}),
            json!({"result":result}),
        )
        .await;
    }
    let profile = users.profile().await.unwrap().unwrap();
    assert_eq!(profile.id, Some(Id(52)));
    assert_eq!(profile.admin, Some(true));
    assert!(profile.time_zone.is_none());
    assert!(users.profile().await.unwrap().is_none());

    expect_post(
        &server,
        &format!("{V1}user.current.json"),
        json!({}),
        json!({"result":{"ACTIVE":false,"UF_DEPARTMENT":["8",9],"UF_USR_TAG":"engineer"}}),
    )
    .await;
    let me = users.current().await.unwrap();
    assert_eq!(me.active, Some(false));
    assert_eq!(me.department_ids, Some(vec![Id(8), Id(9)]));
    assert!(me.raw.get().contains("engineer"));
    assert!(!format!("{me:?}").contains("engineer"));

    let path = format!("{V1}user.get.json");
    expect_post(
        &server,
        &path,
        json!({"filter":{"ACTIVE":false}, "select":["ID","LAST_NAME"], "sort":"LAST_NAME",
               "order":"DESC", "ADMIN_MODE":false,"IMAGE_RESIZE":"small","start":0}),
        json!({"result":[{"ID":"52","LAST_NAME":"Fox","UF_USR_1":8}], "next":"50","total":51}),
    )
    .await;
    let page = users
        .get(&user::GetParams {
            filter: Some([("ACTIVE".into(), json!(false))].into_iter().collect()),
            select: Some(vec!["ID".into(), "LAST_NAME".into()]),
            sort: Some("LAST_NAME".into()),
            order: Some(Direction::Desc),
            admin_mode: Some(false),
            image_resize: Some(user::ImageResize::Small),
            start: Some(0),
        })
        .await
        .unwrap();
    assert_eq!((page.next, page.total), (Some(50), Some(51)));
    assert_eq!(page.users[0].last_name.as_deref(), Some("Fox"));
    assert!(page.users[0].raw.get().contains("UF_USR_1"));

    expect_post(
        &server,
        &path,
        json!({"start":-1}),
        json!({"result":[], "total":0}),
    )
    .await;
    let empty = users
        .get(&user::GetParams {
            start: Some(-1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(empty.users.is_empty());
    assert_eq!((empty.next, empty.total), (None, Some(0)));
}

#[tokio::test]
async fn ordered_list_serializes_in_priority_order_and_rejects_duplicate_fields() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let mut params = ListParams {
        select: Some(vec!["id".into(), "title".into()]),
        filter: Some(vec![json!(["id", ">", 5])]),
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        pagination: Some(Pagination {
            page: Some(2),
            limit: Some(10),
            ..Default::default()
        }),
    };

    // Inspect the serializer directly as well: JSON object equality ignores key order.
    let encoded = serde_json::to_string(&params).unwrap();
    assert!(encoded.contains(r#""order":{"title":"ASC","id":"DESC"}"#));
    v3(&server, "tasks.task.list",
        json!({"select":["id","title"], "filter":[["id",">",5]], "order":{"title":"ASC","id":"DESC"},
               "pagination":{"page":2,"limit":10}}),
        json!({"items":[{"id":9,"title":"Review"},{"id":"8"}]})).await;
    let items = client.tasks().list(&params).await.unwrap();
    assert_eq!(items[0].id, Some(Id(9)));
    assert_eq!(items[1].id, Some(Id(8)));
    let sent = server.received_requests().await.unwrap();
    let payload = std::str::from_utf8(&sent[0].body).unwrap();
    assert!(payload.contains(r#""order":{"title":"ASC","id":"DESC"}"#));
    params.order.0.push(Sort::asc("id"));
    assert!(matches!(
        client.crm().deal_list(&params).await,
        Err(Error::Params(_))
    ));
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

async fn check_get_identity(
    server: &MockServer,
    endpoint: &str,
    get: impl AsyncFn(&GetParams) -> bitrix24::Result<Option<Id>>,
) {
    assert!(matches!(
        get(&GetParams::new(Id(0))).await,
        Err(Error::Params(_))
    ));
    for (select, needs_id) in [
        (None, true),
        (Some(vec!["createdTime".into(), "id".into()]), true),
        (Some(vec!["createdTime".into()]), false),
        (Some(vec![]), false),
    ] {
        let params = GetParams { id: Id(42), select };
        let fetch = async |item: Value| {
            v3(server, endpoint, json!(params), json!({"item":item})).await;
            get(&params).await
        };

        for id in [json!(42), json!("42")] {
            assert_eq!(fetch(json!({"id":id})).await.unwrap(), Some(Id(42)));
        }
        for id in [json!(99), json!("99"), json!(0), json!("0"), json!("bad")] {
            assert!(
                matches!(fetch(json!({"id":id})).await, Err(Error::Protocol(_))),
                "{endpoint} {params:?} accepted {id}"
            );
        }
        let missing = fetch(json!({})).await;
        if needs_id {
            assert!(matches!(missing, Err(Error::Protocol(_))));
            assert!(matches!(
                fetch(json!({"id":null})).await,
                Err(Error::Protocol(_))
            ));
        } else {
            assert_eq!(missing.unwrap(), None);
        }
    }
}

#[tokio::test]
async fn v3_get_checks_identity_for_default_and_explicit_projections() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    let tasks = client.tasks();
    check_get_identity(&server, "crm.deal.get", async |p| {
        crm.deal_get(p).await.map(|row| row.id)
    })
    .await;
    check_get_identity(&server, "crm.contact.get", async |p| {
        crm.contact_get(p).await.map(|row| row.id)
    })
    .await;
    check_get_identity(&server, "crm.company.get", async |p| {
        crm.company_get(p).await.map(|row| row.id)
    })
    .await;
    check_get_identity(&server, "tasks.task.get", async |p| {
        tasks.get(p).await.map(|row| row.id)
    })
    .await;
}

#[tokio::test]
async fn deals_keep_projection_and_send_only_supplied_fields() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    v3(
        &server,
        "crm.deal.get",
        json!({"id":42,"select":["title","opened","UF_CRM_123"]}),
        json!({"item":{"title":"Example","opened":false,"UF_CRM_123":["custom"]}}),
    )
    .await;
    let deal = crm
        .deal_get(&GetParams {
            id: Id(42),
            select: Some(vec!["title".into(), "opened".into(), "UF_CRM_123".into()]),
        })
        .await
        .unwrap();
    assert_eq!(deal.id, None);
    assert_eq!(deal.opened, Some(false));
    assert_eq!(deal.title.as_deref(), Some("Example"));
    assert_eq!(
        bitrix24::unwrap_key(&deal.raw, "UF_CRM_123").unwrap().get(),
        r#"["custom"]"#
    );

    v3(
        &server,
        "crm.deal.list",
        json!({"select":[]}),
        json!({"items":[[]]}),
    )
    .await;
    let rows = crm
        .deal_list(&ListParams {
            select: Some(vec![]),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(rows[0].raw.get(), "[]");
    assert!(rows[0].title.is_none());

    v3(
        &server,
        "crm.deal.add",
        json!({"fields":{
            "UF_CRM_123":9007199254740993u64, "title":"", "categoryId":0,
            "stageId":"NEW", "assignedById":42, "opened":false
        }}),
        json!({"id":"65"}),
    )
    .await;
    let fields = crm::DealFields {
        title: Some(String::new()),
        category_id: Some(Id(0)),
        stage_id: Some("NEW".into()),
        assigned_by_id: Some(Id(42)),
        opened: Some(false),
        extra: [
            ("title".into(), json!("ignored")),
            ("UF_CRM_123".into(), json!(9007199254740993u64)),
        ]
        .into_iter()
        .collect(),
    };
    assert_eq!(crm.deal_add(&fields).await.unwrap(), Id(65));
    assert_eq!(fields.extra["title"], "ignored");
}

#[tokio::test]
async fn contacts_support_offset_paging_values_and_explicit_clears() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    v3(
        &server,
        "crm.contact.get",
        json!({"id":42}),
        json!({"item":{
            "id":42,"name":"Ada","phone":[{"id":"7","valueTypeId":"MOBILE","value":"123"}]
        }}),
    )
    .await;
    let contact = crm.contact_get(&GetParams::new(Id(42))).await.unwrap();
    assert_eq!(contact.id, Some(Id(42)));
    assert_eq!(contact.name.as_deref(), Some("Ada"));
    let phone = &contact.phone.as_ref().unwrap()[0];
    assert_eq!(phone.id, Some(Id(7)));
    assert_eq!(phone.value_type_id.as_deref(), Some("MOBILE"));
    assert_eq!(phone.value.as_deref(), Some("123"));

    v3(&server, "crm.contact.list", json!({
        "filter":[["opened",false]], "order":{"lastName":"ASC","id":"DESC"},
        "pagination":{"limit":10,"offset":20}
    }), json!({"items":[{"id":"42","companyId":null,"companiesId":[]},{"id":43,"companiesId":[3,"4"]}]})).await;
    let page = crm
        .contact_list(&ListParams {
            filter: Some(vec![json!(["opened", false])]),
            order: Order(vec![Sort::asc("lastName"), Sort::desc("id")]),
            pagination: Some(Pagination {
                limit: Some(10),
                offset: Some(20),
                ..Default::default()
            }),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(page[0].company_id, None);
    assert_eq!(page[0].companies_id, Some(vec![]));
    assert_eq!(page[1].companies_id, Some(vec![Id(3), Id(4)]));

    v3(&server, "crm.contact.add", json!({"fields":{
        "lastName":"Fox", "phone":[{"value":"123"}], "im":[{"value":"fox","valueTypeId":"OTHER"}]
    }}), json!({"id":42})).await;
    let id = crm
        .contact_add(&crm::ContactFields {
            last_name: Some("Fox".into()),
            phone: Some(vec![crm::FieldValueInput {
                value: "123".into(),
                value_type_id: None,
            }]),
            im: Some(vec![crm::FieldValueInput {
                value: "fox".into(),
                value_type_id: Some("OTHER".into()),
            }]),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(id, Id(42));

    v3(
        &server,
        "crm.contact.update",
        json!({"id":42,"fields":{
            "companiesId":[], "name":"", "opened":false, "phone":[], "photo":null
        }}),
        json!({"result":true}),
    )
    .await;
    let updated = crm
        .contact_update(
            id,
            &crm::ContactFields {
                name: Some(String::new()),
                opened: Some(false),
                companies_id: Some(vec![]),
                phone: Some(vec![]),
                extra: [
                    ("photo".into(), Value::Null),
                    ("opened".into(), json!(true)),
                ]
                .into_iter()
                .collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(updated);
}

#[tokio::test]
async fn companies_preserve_nullable_fields_and_false_update_result() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let crm = client.crm();
    v3(
        &server,
        "crm.company.get",
        json!({"id":42}),
        json!({"item":{"id":"42","title":"Example","contactsId":["7",8],"hasPhone":true,"revenue":null}}),
    )
    .await;
    let company = crm.company_get(&GetParams::new(Id(42))).await.unwrap();
    assert_eq!(company.id, Some(Id(42)));
    assert_eq!(company.contacts_id, Some(vec![Id(7), Id(8)]));
    assert_eq!(company.revenue, None);
    assert_eq!(company.has_phone, Some(true));

    v3(
        &server,
        "crm.company.list",
        json!({}),
        json!({"items":[{"id":"42","revenue":2.5}]}),
    )
    .await;
    let rows = crm.company_list(&Default::default()).await.unwrap();
    assert_eq!(rows[0].id, Some(Id(42)));
    assert_eq!(rows[0].revenue, Some(2.5));

    v3(
        &server,
        "crm.company.add",
        json!({"fields":{
            "title":"Example", "assignedById":9007199254740993u64, "revenue":0.0, "industryId":"IT"
        }}),
        json!({"id":"42"}),
    )
    .await;
    let id = crm
        .company_add(&crm::CompanyFields {
            title: Some("Example".into()),
            assigned_by_id: Some(Id(9007199254740993)),
            revenue: Some(0.0),
            industry_id: Some("IT".into()),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(id, Id(42));
    v3(
        &server,
        "crm.company.update",
        json!({"id":42,"fields":{
            "comments":"", "email":[], "contactsId":[], "logo":null
        }}),
        json!({"result":false}),
    )
    .await;
    let updated = crm
        .company_update(
            id,
            &crm::CompanyFields {
                comments: Some(String::new()),
                email: Some(vec![]),
                contacts_id: Some(vec![]),
                extra: [("logo".into(), Value::Null)].into_iter().collect(),
                ..Default::default()
            },
        )
        .await
        .unwrap();
    assert!(!updated);
}

#[tokio::test]
async fn tasks_keep_related_objects_and_merge_required_and_optional_fields() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let tasks = client.tasks();
    v3(
        &server,
        "tasks.task.get",
        json!({"id":42,"select":["title","responsible.name"]}),
        json!({"item":{"title":"Review","responsible":{"name":"Alex"},"deadline":null}}),
    )
    .await;
    let task = tasks
        .get(&GetParams {
            id: Id(42),
            select: Some(vec!["title".into(), "responsible.name".into()]),
        })
        .await
        .unwrap();
    assert_eq!(task.id, None);
    assert_eq!(task.deadline, None);
    assert_eq!(
        bitrix24::unwrap_key(&task.raw, "responsible")
            .unwrap()
            .get(),
        r#"{"name":"Alex"}"#
    );

    v3(
        &server,
        "tasks.task.add",
        json!({"fields":{
            "title":"Review","creatorId":29,"responsibleId":42,
            "requireResult":false,"crmItemIds":["D_17"],"estimatedTime":0,"fileIds":[6]
        }}),
        json!({"item":{"id":"81","title":"Review","requireResult":false}}),
    )
    .await;
    let add = tasks::AddParams {
        fields: tasks::TaskFields {
            require_result: Some(false),
            crm_item_ids: Some(vec!["D_17".into()]),
            file_ids: Some(vec![Id(6)]),
            extra: [
                ("title".into(), json!("ignored")),
                ("estimatedTime".into(), json!(0)),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        },
        ..task_add()
    };
    let task = tasks.add(&add).await.unwrap();
    assert_eq!(task.id, Some(Id(81)));
    assert!(task.raw.get().contains("requireResult"));
    assert_eq!(add.fields.extra["title"], "ignored");

    v3(
        &server,
        "tasks.task.update",
        json!({"id":81,"fields":{
            "title":"Done","responsibleId":3,"description":"","deadline":null,
            "groupId":0,"needsControl":false,"crmItemIds":[]
        }}),
        json!({"result":true}),
    )
    .await;
    let updated = tasks
        .update(
            Id(81),
            &tasks::UpdateParams {
                title: Some("Done".into()),
                responsible_id: Some(Id(3)),
                fields: tasks::TaskFields {
                    description: Some(String::new()),
                    group_id: Some(Id(0)),
                    needs_control: Some(false),
                    crm_item_ids: Some(vec![]),
                    extra: [
                        ("deadline".into(), Value::Null),
                        ("needsControl".into(), json!(true)),
                    ]
                    .into_iter()
                    .collect(),
                    ..Default::default()
                },
            },
        )
        .await
        .unwrap();
    assert!(updated);
}

#[tokio::test]
async fn malformed_user_payloads_are_not_empty_results() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let users = client.user();
    for result in [json!([1]), Value::Null, json!(false)] {
        expect_post(
            &server,
            &format!("{V1}profile.json"),
            json!({}),
            json!({"result":result}),
        )
        .await;
        assert!(users.profile().await.is_err());
    }
    for result in [
        json!([null]),
        json!([[]]),
        json!({}),
        json!("invalid-field-marker"),
    ] {
        expect_post(
            &server,
            &format!("{V1}user.get.json"),
            json!({}),
            json!({"result":result}),
        )
        .await;
        let error = users.get(&Default::default()).await.unwrap_err();
        assert!(!format!("{error:?}").contains("invalid-field-marker"));
    }
}

#[tokio::test]
async fn invalid_v3_envelopes_rows_and_creation_ids_fail_closed() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let tasks = client.tasks();
    let crm = client.crm();
    for result in [
        json!({"task":{"id":42}}),
        json!({"item":null}),
        json!({"item":[]}),
        json!({"item":{"id":"invalid-field-marker"}}),
    ] {
        v3(&server, "tasks.task.get", json!({"id":42}), result).await;
        let error = tasks.get(&GetParams::new(Id(42))).await.unwrap_err();
        assert!(matches!(error, Error::Protocol(_)));
        assert!(!format!("{error:?}").contains("invalid-field-marker"));
    }
    for result in [
        json!({}),
        json!({"items":null}),
        json!({"items":[null]}),
        json!({"items":[[1]]}),
    ] {
        v3(&server, "crm.deal.list", json!({}), result).await;
        assert!(crm.deal_list(&Default::default()).await.is_err());
    }
    for result in [json!({"id":0}), json!({"item":{"id":1}}), json!(1)] {
        v3(&server, "crm.deal.add", json!({"fields":{}}), result).await;
        assert!(crm.deal_add(&Default::default()).await.is_err());
    }
    for result in [
        json!({"id":1}),
        json!({"item":{"id":"0"}}),
        json!({"item":{"title":"Review"}}),
    ] {
        v3(
            &server,
            "tasks.task.add",
            json!({"fields":{"title":"Review","creatorId":29,"responsibleId":42}}),
            result,
        )
        .await;
        assert!(tasks.add(&task_add()).await.is_err());
    }
    for result in [
        json!(true),
        json!({}),
        json!({"result":null}),
        json!({"result":"true"}),
    ] {
        v3(
            &server,
            "tasks.task.update",
            json!({"id":42,"fields":{}}),
            result,
        )
        .await;
        assert!(tasks.update(Id(42), &Default::default()).await.is_err());
    }
}

#[tokio::test]
async fn reads_retry_ambiguous_failures_with_the_existing_client_budget() {
    let server = MockServer::start().await;
    let users = client(&server, V1);
    let v3 = client(&server, V3);
    for route in [
        format!("{V1}user.current.json"),
        format!("{V3}crm.contact.get"),
        format!("{V3}tasks.task.list"),
    ] {
        Mock::given(path(route))
            .respond_with(ResponseTemplate::new(502))
            .expect(2)
            .mount(&server)
            .await;
    }
    assert!(users.user().current().await.is_err());
    assert!(v3.crm().contact_get(&GetParams::new(Id(1))).await.is_err());
    assert!(v3.tasks().list(&Default::default()).await.is_err());
}

#[tokio::test]
async fn no_write_is_replayed_after_an_ambiguous_failure() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for name in [
        "crm.deal.add",
        "crm.contact.add",
        "crm.contact.update",
        "crm.company.add",
        "crm.company.update",
        "tasks.task.add",
        "tasks.task.update",
    ] {
        Mock::given(path(format!("{V3}{name}")))
            .respond_with(ResponseTemplate::new(502))
            .expect(1)
            .mount(&server)
            .await;
    }
    let crm = client.crm();
    assert!(crm.deal_add(&Default::default()).await.is_err());
    assert!(crm.contact_add(&Default::default()).await.is_err());
    assert!(crm
        .contact_update(Id(1), &Default::default())
        .await
        .is_err());
    assert!(crm.company_add(&Default::default()).await.is_err());
    assert!(crm
        .company_update(Id(1), &Default::default())
        .await
        .is_err());
    assert!(client.tasks().add(&task_add()).await.is_err());
    assert!(client
        .tasks()
        .update(Id(1), &Default::default())
        .await
        .is_err());
}

#[tokio::test]
async fn writes_keep_safe_limit_retries_and_portal_errors() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    Mock::given(path(format!("{V3}crm.deal.add")))
        .and(body_json(json!({"fields":{}})))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    v3(
        &server,
        "crm.deal.add",
        json!({"fields":{}}),
        json!({"id":7}),
    )
    .await;
    assert_eq!(
        client.crm().deal_add(&Default::default()).await.unwrap(),
        Id(7)
    );

    Mock::given(path(format!("{V3}tasks.task.update")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({"error":{
            "code":"VALIDATION","message":"Invalid","validation":[{"field":"title","message":"Required"}]
        }})))
        .expect(1)
        .mount(&server).await;
    let err = client
        .tasks()
        .update(Id(1), &Default::default())
        .await
        .unwrap_err();
    assert!(err.is_code("VALIDATION"));
    let api = err.api().unwrap();
    assert_eq!(api.http_status, 400);
    assert_eq!(api.validation[0].field, "title");
}

#[tokio::test]
async fn invalid_revenue_never_clears_a_company_field() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let fields = crm::CompanyFields {
        revenue: Some(f64::NAN),
        ..Default::default()
    };
    assert!(matches!(
        client.crm().company_add(&fields).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        client.crm().company_update(Id(42), &fields).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[test]
fn reject_positional_crm_field_values() {
    use bitrix24::typed::crm::Contact;
    assert!(serde_json::from_str::<Contact>(r#"{"id":2,"phone":[[7,"MOBILE","123"]]}"#).is_err());
    assert!(serde_json::from_str::<Contact>(
        r#"{"id":2,"phone":[{"id":7,"valueTypeId":"MOBILE","value":"123"}]}"#
    )
    .is_ok());
}

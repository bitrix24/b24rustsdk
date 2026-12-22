#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::restv3::Direction;
use bitrix24::typed::{department, user};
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

async fn reply(server: &MockServer, name: &str, params: Value, envelope: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{V1}{name}.json")))
        .and(body_json(params))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

#[tokio::test]
async fn directory_methods_reject_v3_before_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let users = client.user();
    let departments = client.department();
    macro_rules! requires_v1 {
        ($call:expr, $name:literal) => {
            assert!(matches!($call.await, Err(Error::V3Unsupported($name))));
        };
    }
    requires_v1!(users.search(&Default::default()), "user.search");
    requires_v1!(users.fields(), "user.fields");
    requires_v1!(users.admin(), "user.admin");
    requires_v1!(departments.get(&Default::default()), "department.get");
    requires_v1!(departments.fields(), "department.fields");
    requires_v1!(
        departments.add(&department::AddParams::new("Design", Id(1))),
        "department.add"
    );
    requires_v1!(
        departments.update(Id(2), &Default::default()),
        "department.update"
    );
    requires_v1!(departments.delete(Id(2)), "department.delete");
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn user_search_preserves_projection_metadata_and_raw_data() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    reply(
        &server,
        "user.search",
        json!({
            "FILTER":{"FIND":"Fox"}, "sort":"LAST_NAME", "order":"DESC",
            "select":["ID", "LAST_NAME", "ACTIVE", "UF_*"], "ADMIN_MODE":false,
            "IMAGE_RESIZE":"medium", "start":0
        }),
        json!({
            "result":[
                {"ID":"41","LAST_NAME":"Fox","ACTIVE":false,"UF_DEPARTMENT":["5",7],
                 "UF_USR_EXTRA":{"text":"private-marker"}},
                {"ID":42,"LAST_NAME":null,"UF_DEPARTMENT":[]}
            ],
            "next":"50","total":62
        }),
    )
    .await;
    let page = client
        .user()
        .search(&user::SearchParams {
            sort: Some("LAST_NAME".into()),
            order: Some(Direction::Desc),
            select: Some(vec![
                "ID".into(),
                "LAST_NAME".into(),
                "ACTIVE".into(),
                "UF_*".into(),
            ]),
            admin_mode: Some(false),
            image_resize: Some(user::ImageResize::Medium),
            start: Some(0),
            ..user::SearchParams::find("Fox")
        })
        .await
        .unwrap();
    assert_eq!((page.next, page.total), (Some(50), Some(62)));
    let first = &page.users[0];
    assert_eq!(first.id, Some(Id(41)));
    assert_eq!(first.active, Some(false));
    assert_eq!(first.department_ids, Some(vec![Id(5), Id(7)]));
    assert!(first.raw.get().contains("private-marker"));
    assert!(!format!("{page:?}").contains("private-marker"));
    assert_eq!(page.users[1].id, Some(Id(42)));
    assert_eq!(page.users[1].last_name, None);
    assert_eq!(page.users[1].department_ids, Some(vec![]));
}

#[tokio::test]
async fn user_search_by_fields_uses_uppercase_filter_and_inherited_conditions() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    reply(
        &server,
        "user.search",
        json!({
            "FILTER":{"NAME":"Sam","LAST_NAME":"Fox","SECOND_NAME":"A","WORK_POSITION":"Writer",
                      "UF_DEPARTMENT_NAME":"Docs","USER_TYPE":"employee","ACTIVE":true},
            "start":-1
        }),
        json!({"result":[], "total":"0"}),
    )
    .await;
    let fields = user::SearchFields {
        name: Some("Sam".into()),
        last_name: Some("Fox".into()),
        second_name: Some("A".into()),
        work_position: Some("Writer".into()),
        department_name: Some("Docs".into()),
        user_type: Some(user::UserType::Employee),
        extra: [
            ("NAME".into(), json!("ignored")),
            ("ACTIVE".into(), json!(true)),
        ]
        .into_iter()
        .collect(),
    };
    let page = client
        .user()
        .search(&user::SearchParams {
            filter: Some(user::SearchFilter::Fields(fields)),
            start: Some(-1),
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(page.users.is_empty());
    assert_eq!((page.next, page.total), (None, Some(0)));
}

#[tokio::test]
async fn extra_filters_cannot_mix_find_with_individual_fields() {
    let server = MockServer::start().await;
    let params = user::SearchParams {
        filter: Some(user::SearchFilter::Fields(user::SearchFields {
            name: Some("Sam".into()),
            extra: [("FIND".into(), json!("Fox"))].into_iter().collect(),
            ..Default::default()
        })),
        ..Default::default()
    };
    assert!(matches!(
        client(&server, V1).user().search(&params).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        client(&server, V3).user().search(&params).await,
        Err(Error::V3Unsupported("user.search"))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn field_dictionaries_keep_unknown_codes_and_admin_is_a_boolean() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    reply(
        &server,
        "user.fields",
        json!({}),
        json!({"result":{"ID":"ID","UF_USR_123":"Team","TIME_ZONE":"TIME_ZONE"}}),
    )
    .await;
    let fields = client.user().fields().await.unwrap();
    assert_eq!(fields["UF_USR_123"], "Team");
    assert_eq!(fields["TIME_ZONE"], "TIME_ZONE");
    assert!(!fields.contains_key("EMAIL"));

    reply(
        &server,
        "department.fields",
        json!({}),
        json!({"result":{"UF_HEAD":"Руководитель", "NAME":"Название"}}),
    )
    .await;
    let fields = client.department().fields().await.unwrap();
    assert_eq!(fields["UF_HEAD"], "Руководитель");
    assert_eq!(fields["NAME"], "Название");

    for admin in [false, true] {
        reply(&server, "user.admin", json!({}), json!({"result":admin})).await;
        assert_eq!(client.user().admin().await.unwrap(), admin);
    }
}

#[tokio::test]
async fn department_get_distinguishes_filters_sort_and_page_offsets() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let departments = client.department();
    reply(
        &server,
        "department.get",
        json!({
            "ID":8,"NAME":"Docs","PARENT":1,"UF_HEAD":9,"SORT":100,
            "sort":"UF_HEAD","order":"ASC","start":50
        }),
        json!({
            "result":[{"ID":"8","NAME":"Docs","SORT":500,"PARENT":1,"UF_HEAD":"9",
                       "UF_EXTRA":{"v":"private-marker"}}],
            "total":"101","next":100
        }),
    )
    .await;
    let params = department::GetParams {
        id: Some(Id(8)),
        name: Some("Docs".into()),
        parent_id: Some(Id(1)),
        head_id: Some(Id(9)),
        sort_filter: Some(100),
        sort: Some(department::SortField::UfHead),
        order: Some(Direction::Asc),
        start: Some(50),
    };
    let page = departments.get(&params).await.unwrap();
    assert_eq!((page.next, page.total), (Some(100), Some(101)));
    let row = &page.departments[0];
    assert_eq!(row.id, Some(Id(8)));
    assert_eq!(row.name.as_deref(), Some("Docs"));
    assert_eq!(row.sort, Some(500));
    assert_eq!(row.parent_id, Some(Id(1)));
    assert_eq!(row.head_id, Some(Id(9)));
    assert_eq!(
        bitrix24::unwrap_key(&row.raw, "UF_EXTRA").unwrap().get(),
        r#"{"v":"private-marker"}"#
    );
    assert!(!format!("{page:?}").contains("private-marker"));

    reply(
        &server,
        "department.get",
        json!({"start":100}),
        json!({"result":[]}),
    )
    .await;
    let empty = departments
        .get(&department::GetParams {
            start: page.next,
            ..Default::default()
        })
        .await
        .unwrap();
    assert!(empty.departments.is_empty());
    assert_eq!((empty.next, empty.total), (None, None));
}

#[tokio::test]
async fn root_and_unassigned_head_preserve_absence_null_and_zero() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    reply(
        &server,
        "department.get",
        json!({"PARENT":0}),
        json!({"result":[{"ID":1,"NAME":"Root","UF_HEAD":"0"}], "total":1}),
    )
    .await;
    let root = client
        .department()
        .get(&department::GetParams {
            parent_id: Some(Id(0)),
            ..Default::default()
        })
        .await
        .unwrap();
    assert_eq!(root.departments[0].parent_id, None);
    assert_eq!(root.departments[0].head_id, Some(Id(0)));

    reply(
        &server,
        "department.get",
        json!({}),
        json!({
            "result":[{"ID":2,"PARENT":"1","NAME":null},{"UF_HEAD":null,"SORT":0}],
            "next":"0"
        }),
    )
    .await;
    let page = client.department().get(&Default::default()).await.unwrap();
    assert_eq!((page.next, page.total), (Some(0), None));
    assert_eq!(page.departments[0].parent_id, Some(Id(1)));
    assert_eq!(page.departments[0].name, None);
    assert_eq!(page.departments[0].head_id, None);
    assert_eq!(page.departments[1].id, None);
    assert_eq!(page.departments[1].head_id, None);
    assert_eq!(page.departments[1].sort, Some(0));
}

#[tokio::test]
async fn department_writes_use_flat_parameters_and_scalar_results() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let departments = client.department();
    reply(
        &server,
        "department.add",
        json!({"NAME":"Docs","PARENT":1}),
        json!({"result":8}),
    )
    .await;
    let id = departments
        .add(&department::AddParams::new("Docs", Id(1)))
        .await
        .unwrap();
    assert_eq!(id, Id(8));
    reply(
        &server,
        "department.add",
        json!({"NAME":"API","PARENT":8,"SORT":0,"UF_HEAD":3}),
        json!({"result":"9007199254740993"}),
    )
    .await;
    let child = departments
        .add(&department::AddParams {
            sort: Some(0),
            head_id: Some(Id(3)),
            ..department::AddParams::new("API", id)
        })
        .await
        .unwrap();
    assert_eq!(child, Id(9007199254740993));

    reply(
        &server,
        "department.update",
        json!({"ID":9007199254740993u64,"UF_HEAD":0}),
        json!({"result":true}),
    )
    .await;
    assert!(departments
        .update(
            child,
            &department::UpdateParams {
                head_id: Some(Id(0)),
                ..Default::default()
            }
        )
        .await
        .unwrap());
    reply(
        &server,
        "department.update",
        json!({"ID":8,"NAME":"Guides","PARENT":2,"SORT":0}),
        json!({"result":false}),
    )
    .await;
    assert!(!departments
        .update(
            id,
            &department::UpdateParams {
                name: Some("Guides".into()),
                parent_id: Some(Id(2)),
                sort: Some(0),
                ..Default::default()
            }
        )
        .await
        .unwrap());

    for deleted in [true, false] {
        reply(
            &server,
            "department.delete",
            json!({"ID":8}),
            json!({"result":deleted}),
        )
        .await;
        assert_eq!(departments.delete(id).await.unwrap(), deleted);
    }
}

#[tokio::test]
async fn invalid_pages_and_field_labels_fail_without_exposing_values() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    for envelope in [
        json!({"result":{}}),
        json!({"result":[null]}),
        json!({"result":[[]]}),
        json!({"result":[{"ID":"private-marker"}]}),
        json!({"result":[], "next":null}),
        json!({"result":[], "total":-1}),
    ] {
        reply(&server, "user.search", json!({}), envelope.clone()).await;
        let error = client.user().search(&Default::default()).await.unwrap_err();
        assert!(!format!("{error:?}").contains("private-marker"));
        reply(&server, "department.get", json!({}), envelope).await;
        let error = client
            .department()
            .get(&Default::default())
            .await
            .unwrap_err();
        assert!(!format!("{error:?}").contains("private-marker"));
    }
    for result in [json!([]), json!({"ID":{"name":"ID"}}), Value::Null] {
        reply(&server, "user.fields", json!({}), json!({"result":result})).await;
        assert!(client.user().fields().await.is_err());
        reply(
            &server,
            "department.fields",
            json!({}),
            json!({"result":result}),
        )
        .await;
        assert!(client.department().fields().await.is_err());
    }
}

#[tokio::test]
async fn invalid_creation_ids_and_non_boolean_flags_are_rejected() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let departments = client.department();
    for result in [
        json!(0),
        json!("0"),
        json!(-1),
        json!({"id":2}),
        json!(true),
        Value::Null,
    ] {
        reply(
            &server,
            "department.add",
            json!({"NAME":"Docs","PARENT":1}),
            json!({"result":result}),
        )
        .await;
        assert!(departments
            .add(&department::AddParams::new("Docs", Id(1)))
            .await
            .is_err());
    }
    for result in [json!(0), json!("true"), json!({"result":true}), Value::Null] {
        reply(&server, "user.admin", json!({}), json!({"result":result})).await;
        assert!(client.user().admin().await.is_err());
        reply(
            &server,
            "department.update",
            json!({"ID":2}),
            json!({"result":result}),
        )
        .await;
        assert!(departments
            .update(Id(2), &Default::default())
            .await
            .is_err());
        reply(
            &server,
            "department.delete",
            json!({"ID":2}),
            json!({"result":result}),
        )
        .await;
        assert!(departments.delete(Id(2)).await.is_err());
    }
}

#[tokio::test]
async fn only_reads_are_retried_after_a_bare_gateway_failure() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    for (name, attempts) in [
        ("user.search", 2),
        ("user.fields", 2),
        ("user.admin", 2),
        ("department.get", 2),
        ("department.fields", 2),
        ("department.add", 1),
        ("department.update", 1),
        ("department.delete", 1),
    ] {
        Mock::given(path(format!("{V1}{name}.json")))
            .respond_with(ResponseTemplate::new(502))
            .expect(attempts)
            .mount(&server)
            .await;
    }
    let users = client.user();
    assert!(users.search(&Default::default()).await.is_err());
    assert!(users.fields().await.is_err());
    assert!(users.admin().await.is_err());
    let departments = client.department();
    assert!(departments.get(&Default::default()).await.is_err());
    assert!(departments.fields().await.is_err());
    assert!(departments
        .add(&department::AddParams::new("Docs", Id(1)))
        .await
        .is_err());
    assert!(departments
        .update(Id(2), &Default::default())
        .await
        .is_err());
    assert!(departments.delete(Id(2)).await.is_err());
}

#[tokio::test]
async fn writes_retry_a_limit_refusal_and_preserve_portal_errors() {
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let departments = client.department();
    let body = json!({"NAME":"Docs","PARENT":1});
    Mock::given(path(format!("{V1}department.add.json")))
        .and(body_json(body.clone()))
        .respond_with(
            ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        )
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    reply(&server, "department.add", body, json!({"result":"3"})).await;
    let id = departments
        .add(&department::AddParams::new("Docs", Id(1)))
        .await
        .unwrap();
    assert_eq!(id, Id(3));

    Mock::given(path(format!("{V1}department.update.json")))
        .respond_with(ResponseTemplate::new(400).set_body_json(json!({
            "error":"510","error_description":"private-marker"
        })))
        .expect(1)
        .mount(&server)
        .await;
    let error = departments
        .update(id, &Default::default())
        .await
        .unwrap_err();
    assert!(error.is_code("510"));
    assert_eq!(error.api().unwrap().http_status, 400);
    assert!(!format!("{error:?}").contains("private-marker"));
}

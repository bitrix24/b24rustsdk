//! Wire contracts shared with the pinned Go probes in tools/parity.
use crate::{
    typed::{
        crm,
        restv3::{GetParams, ListParams, Order, Pagination, Sort},
        tasks, user,
    },
    Client, Id, Retry,
};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::Duration;
use wiremock::{
    matchers::{method, path},
    Mock, MockServer, ResponseTemplate,
};

#[derive(Deserialize)]
struct Case {
    main: bool,
    path: String,
    params: Value,
    result: Value,
    value: String,
    error: Value,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Scenario {
    Success,
    ApiError,
    Gateway,
}

pub(crate) fn retry() -> Retry {
    Retry {
        max_attempts: 2,
        base_delay: Duration::ZERO,
        max_delay: Duration::ZERO,
    }
}

async fn invoke(v1: &Client, v3: &Client) -> Vec<crate::Result<String>> {
    let mut values = Vec::new();
    macro_rules! record {
        ($outcome:expr $(,)?) => {
            values.push($outcome.map(|v| v.to_string()))
        };
    }
    let (u, c, t) = (v1.user(), v3.crm(), v3.tasks());
    let id = Id(42);
    let cols = Some(vec!["id".to_string(), "title".to_string()]);
    let get = GetParams {
        id,
        select: cols.clone(),
    };
    let list = ListParams {
        select: cols,
        order: Order(vec![Sort::asc("title"), Sort::desc("id")]),
        filter: Some(vec![json!(["id", ">", 1])]),
        pagination: Some(Pagination {
            page: Some(1),
            limit: Some(10),
            offset: None,
        }),
    };
    let cf = crm::ContactFields {
        name: Some("check".into()),
        opened: Some(false),
        companies_id: Some(vec![]),
        ..Default::default()
    };
    let co = crm::CompanyFields {
        title: Some("check".into()),
        opened: Some(false),
        contacts_id: Some(vec![]),
        ..Default::default()
    };
    let fields = tasks::TaskFields {
        file_ids: Some(vec![]),
        needs_control: Some(false),
        extra: json!({"needsControl":true,"deadline":null})
            .as_object()
            .unwrap()
            .clone(),
        ..Default::default()
    };
    record!(u.profile().await.map(|p| p.unwrap().id.unwrap()));
    record!(u.current().await.map(|p| {
        assert!(p.raw.get().contains("UF_TEST"));
        p.id.unwrap()
    }));
    record!(u
        .get(&user::GetParams {
            select: Some(vec!["ID".into(), "NAME".into()]),
            admin_mode: Some(false),
            ..Default::default()
        })
        .await
        .map(|r| r.users[0].id.unwrap()),);
    record!(c.deal_get(&get).await.map(|p| {
        assert!(p.raw.get().contains("UF_TEST"));
        p.id.unwrap()
    }));
    record!(c.deal_list(&list).await.map(|p| p[0].id.unwrap()));
    record!(
        c.deal_add(&crm::DealFields {
            title: Some("check".into()),
            category_id: Some(Id(0)),
            opened: Some(false),
            extra: json!({"title":"overridden"}).as_object().unwrap().clone(),
            ..Default::default()
        })
        .await,
    );
    record!(c
        .contact_get(&GetParams::new(id))
        .await
        .map(|p| p.id.unwrap()),);
    record!(c
        .contact_list(&ListParams {
            select: Some(vec![]),
            ..Default::default()
        })
        .await
        .map(|p| p[0].id.unwrap()),);
    record!(c.contact_add(&cf).await);
    record!(c.contact_update(id, &cf).await);
    record!(c
        .company_get(&GetParams::new(id))
        .await
        .map(|p| p.id.unwrap()),);
    record!(c.company_list(&list).await.map(|p| p[0].id.unwrap()));
    record!(c.company_add(&co).await);
    record!(c.company_update(id, &co).await);
    record!(t.get(&get).await.map(|p| p.id.unwrap()));
    record!(t.list(&list).await.map(|p| p[0].id.unwrap()));
    record!(t
        .add(&tasks::AddParams {
            title: "check".into(),
            creator_id: Id(2),
            responsible_id: Id(3),
            fields: fields.clone(),
        })
        .await
        .map(|p| p.id.unwrap()),);
    record!(
        t.update(
            id,
            &tasks::UpdateParams {
                title: Some("check".into()),
                fields,
                ..Default::default()
            },
        )
        .await,
    );
    values
}

pub(crate) async fn check(server: &MockServer, v1: &Client, v3: &Client, oauth: bool) {
    let mut cases: Vec<Case> =
        serde_json::from_str(include_str!("../tools/parity/contracts.json")).unwrap();
    assert_eq!(cases.len(), 18);
    assert_eq!(cases.iter().filter(|c| c.main).count(), 8);
    if oauth {
        for case in &mut cases {
            case.path = case.path.replace("/1/test/", "/");
            case.params["auth"] = json!("access0");
        }
    }
    for scenario in [Scenario::Success, Scenario::ApiError, Scenario::Gateway] {
        server.reset().await;
        for case in &cases {
            let mock = || Mock::given(method("POST")).and(path(case.path.clone()));
            if scenario == Scenario::Gateway {
                mock()
                    .respond_with(ResponseTemplate::new(502))
                    .up_to_n_times(1)
                    .expect(1)
                    .mount(server)
                    .await;
                if is_write(case) {
                    continue;
                }
            }
            let response = match scenario {
                Scenario::ApiError => ResponseTemplate::new(400).set_body_json(&case.error),
                _ => ResponseTemplate::new(200).set_body_json(json!({"result":case.result})),
            };
            mock().respond_with(response).expect(1).mount(server).await;
        }
        let results = invoke(v1, v3).await;
        assert_eq!(results.len(), cases.len());
        let requests = server.received_requests().await.unwrap();
        let mut received = requests.iter();
        for (case, result) in cases.iter().zip(results) {
            let attempts = if scenario == Scenario::Gateway && !is_write(case) {
                2
            } else {
                1
            };
            for _ in 0..attempts {
                let request = received.next().expect("missing typed request");
                assert_eq!(request.url.path(), case.path);
                assert!(request.url.query().is_none());
                let params: Value = request.body_json().unwrap();
                assert_eq!(params, case.params, "{}", case.path);
                if let Some(order) = params.get("order") {
                    let keys: Vec<_> = order
                        .as_object()
                        .unwrap()
                        .keys()
                        .map(String::as_str)
                        .collect();
                    assert_eq!(keys, ["title", "id"]);
                }
            }
            match scenario {
                Scenario::ApiError => assert!(result.unwrap_err().is_code("FAIL_TEST")),
                Scenario::Gateway if is_write(case) => {
                    assert_eq!(result.unwrap_err().api().unwrap().http_status, 502)
                }
                _ => assert_eq!(result.unwrap(), case.value, "{}", case.path),
            }
        }
        assert!(received.next().is_none());
        server.verify().await;
    }
}

fn is_write(case: &Case) -> bool {
    case.path.ends_with(".add") || case.path.ends_with(".update")
}

#[tokio::test]
async fn webhook_contracts_match_go() {
    let server = MockServer::start().await;
    let client = |base: &str| {
        Client::builder(format!("{}{base}", server.uri()))
            .http_builder(reqwest::Client::builder().no_proxy())
            .allow_http_loopback()
            .retry(retry())
            .build()
            .unwrap()
    };
    check(
        &server,
        &client("/rest/1/test/"),
        &client("/rest/api/1/test/"),
        false,
    )
    .await;
}

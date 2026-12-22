use super::*;
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ADD: &str = "crm.documentgenerator.template.add";
const NAME: &str = "b24rs-test-json";

const MODES: [&str; 2] = ["json", "multipart-base64"];
const CREATED: &str = r#"{"result":{"template":{"id":41}}}"#;

async fn probe(
    (mode, add): (&str, &str),
    read: Option<Value>,
    delete: Option<Value>,
    list: Value,
    verify_file: impl AsyncFnOnce(Option<&str>) -> Result<()>,
) -> Result<()> {
    let server = MockServer::start().await;
    let client = single_attempt(
        Client::builder(format!("{}/rest/1/test/", server.uri()))
            .allow_http_loopback()
            .http_builder(reqwest::Client::builder().no_proxy()),
    )?;
    let route = format!("/rest/1/test/{ADD}.json");
    Mock::given(method("POST"))
        .and(path(&route))
        .respond_with(ResponseTemplate::new(200).set_body_raw(add.to_owned(), "application/json"))
        .expect(1)
        .mount(&server)
        .await;
    let mut expected = vec![route];
    for (action, params, reply) in [
        ("get", json!({"id":41}), read),
        ("delete", json!({"id":41}), delete),
        (
            "list",
            json!({"select":["id"],"filter":{"=name":NAME}}),
            Some(list),
        ),
    ] {
        if let Some(envelope) = reply {
            let route = format!("/rest/1/test/crm.documentgenerator.template.{action}.json");
            Mock::given(method("POST"))
                .and(path(&route))
                .and(body_json(params))
                .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
                .expect(1)
                .mount(&server)
                .await;
            expected.push(route);
        }
    }
    let created = create(&client, mode, NAME, Id(17), "U7", b"PK").await;
    let result = finish(&client, created, NAME, verify_file).await;
    let requests = server.received_requests().await.unwrap();
    assert!(
        requests.iter().map(|r| r.url.path()).eq(&expected),
        "{mode}"
    );
    if mode == "json" {
        assert_eq!(
            requests[0].body_json::<Value>().unwrap(),
            json!({"fields":{
                "name":NAME,"active":"N","region":"ru","numeratorId":17,
                "users":["U7"],"entityTypeId":["2"],"file":[FILE,"UEs="]
            }})
        );
    } else {
        let body = std::str::from_utf8(&requests[0].body).unwrap();
        assert!(body.contains("fields[file][1]") && body.contains("UEs="));
    }
    result
}

fn owned() -> Value {
    json!({"result":{"template":{"id":"41","name":NAME,"active":"N"}}})
}

#[tokio::test]
async fn only_explicit_null_and_an_empty_list_confirm_cleanup() {
    let empty = json!({"result":{"templates":[]}});
    for reply in [
        json!({}),
        json!({"result":true}),
        json!({"error":"QUERY_LIMIT_EXCEEDED"}),
    ] {
        assert!(probe(
            ("json", CREATED),
            Some(owned()),
            Some(reply),
            empty.clone(),
            async |_| Ok(())
        )
        .await
        .is_err());
    }
    let deleted = json!({"result":null});
    for mode in MODES {
        probe(
            (mode, CREATED),
            Some(owned()),
            Some(deleted.clone()),
            empty.clone(),
            async |_| Ok(()),
        )
        .await
        .unwrap();
    }
    for list in [
        json!({"result":{"templates":{"41":{"id":41}}}}),
        json!({"result":{"templates":[]}, "next":50}),
        json!({"result":{"templates":{}}, "total":1}),
        json!({"error":"ACCESS_DENIED"}),
    ] {
        assert!(probe(
            ("json", CREATED),
            Some(owned()),
            Some(deleted.clone()),
            list,
            async |_| Ok(())
        )
        .await
        .is_err());
    }
}

#[tokio::test]
async fn failed_file_check_still_deletes_once_and_checks_absence() {
    let result = probe(
        ("json", CREATED),
        Some(owned()),
        Some(json!({"result":null})),
        json!({"result":{"templates":{}}}),
        async |url| verify(url, b"PK").await,
    )
    .await;
    assert!(matches!(
        result,
        Err(Error::Protocol("no machine download URL"))
    ));
}

#[tokio::test]
async fn unconfirmed_ownership_never_triggers_delete() {
    let empty = json!({"result":{"templates":[]}});
    for read in [
        json!({"result":{"template":{"id":42,"name":NAME,"active":"N"}}}),
        json!({"result":{"template":{"id":41,"name":"other","active":"N"}}}),
        json!({"result":{"template":{"id":41,"name":NAME,"active":"Y"}}}),
        json!({"error":"ACCESS_DENIED"}),
    ] {
        assert!(probe(
            ("json", CREATED),
            Some(read),
            None,
            empty.clone(),
            async |_| panic!()
        )
        .await
        .is_err());
    }
    let found = json!({"result":{"templates":{"41":{"id":41}}}});
    assert!(probe(
        ("json", r#"{"error":"QUERY_LIMIT_EXCEEDED"}"#),
        None,
        None,
        found,
        async |_| panic!()
    )
    .await
    .is_err());
}

#[tokio::test]
async fn ambiguous_creation_only_checks_the_list() {
    for mode in MODES {
        for envelope in [
            r#"{"result":{"id":42,"template":{"id":41}}}"#,
            r#"{"result":[{"id":41}]}"#,
            r#"{"result":{"template":{"id":42},"template":{"id":41}}}"#,
            r#"{"result":{"template":{"id":42,"id":41}}}"#,
            r#"{"result":{"templates":[],"template":{"id":41}}}"#,
            r#"{"result":{"template":{"id":0}}}"#,
            r#"{"result":{"template":{"id":41,"name":"other"}}}"#,
            r#"{"result":{"template":{"id":41,"active":"Y"}}}"#,
        ] {
            let result = probe(
                (mode, envelope),
                None,
                None,
                json!({"result":{"templates":[]}}),
                async |_| panic!("unconfirmed template"),
            )
            .await;
            assert!(matches!(result, Err(Error::Protocol(_))), "{mode}");
        }
    }
}

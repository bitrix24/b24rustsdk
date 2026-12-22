#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::restv3::{ListParams, Order, Pagination, Sort};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const V3: &str = "/rest/api/1/test/";
const DELETE: &str = "tasks.task.delete";
const LIST: &str = "tasks.task.result.list";
const ADD: &str = "tasks.task.result.add";
const FROM_CHAT: &str = "tasks.task.result.addfromchatmessage";
const UPDATE: &str = "tasks.task.result.update";
const REMOVE: &str = "tasks.task.result.delete";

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

async fn respond(server: &MockServer, name: &str, body: Value, result: Value) {
    Mock::given(method("POST"))
        .and(path(format!("{V3}{name}")))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":result})))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn failures(client: &Client, id: Id) -> [(&'static str, Error); 6] {
    let tasks = client.tasks();
    [
        (DELETE, tasks.delete(id).await.unwrap_err()),
        (
            LIST,
            tasks
                .result_list(id, &ListParams::default())
                .await
                .unwrap_err(),
        ),
        (ADD, tasks.result_add(id, "Done").await.unwrap_err()),
        (
            FROM_CHAT,
            tasks.result_add_from_chat_message(id).await.unwrap_err(),
        ),
        (
            UPDATE,
            tasks.result_update(id, "Revised").await.unwrap_err(),
        ),
        (REMOVE, tasks.result_delete(id).await.unwrap_err()),
    ]
}

#[tokio::test]
async fn v1_rejects_each_action_before_http() {
    let server = MockServer::start().await;
    for (method, err) in failures(&client(&server, "/rest/1/test/"), Id(7)).await {
        assert!(matches!(err, Error::V1Unsupported(name) if name == method));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_inputs_never_reach_http() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for (_, err) in failures(&client, Id(0)).await {
        assert!(matches!(err, Error::Params(_)));
    }
    let tasks = client.tasks();
    assert!(matches!(
        tasks.result_add(Id(51), "").await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        tasks.result_update(Id(17), "").await,
        Err(Error::Params(_))
    ));
    let params = ListParams {
        filter: Some(vec![json!(["taskId", "in", [51, 52]])]),
        ..Default::default()
    };
    assert!(matches!(
        tasks.result_list(Id(51), &params).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn delete_uses_id_and_preserves_both_boolean_values() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for flag in [true, false] {
        respond(&server, DELETE, json!({"id":51}), json!({"result":flag})).await;
        respond(&server, REMOVE, json!({"id":17}), json!({"result":flag})).await;
        assert_eq!(client.tasks().delete(Id(51)).await.unwrap(), flag);
        assert_eq!(client.tasks().result_delete(Id(17)).await.unwrap(), flag);
    }
}

#[tokio::test]
async fn deletion_rejects_flat_flags_arrays_and_non_booleans() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for result in [
        json!(true),
        json!([true]),
        json!({}),
        json!({"result":null}),
        json!({"result":1}),
        json!({"result":"false"}),
    ] {
        respond(&server, DELETE, json!({"id":51}), result.clone()).await;
        respond(&server, REMOVE, json!({"id":17}), result).await;
        assert!(matches!(
            client.tasks().delete(Id(51)).await,
            Err(Error::Protocol(_))
        ));
        assert!(matches!(
            client.tasks().result_delete(Id(17)).await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn result_writes_use_distinct_identifiers_and_decode_items() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let tasks = client.tasks();
    respond(
        &server,
        ADD,
        json!({"fields":{"taskId":51,"text":"Example text"}}),
        json!({"item":{
            "id":"17","taskId":51,"text":"Example text","authorId":9,
            "createdAt":"2026-04-30T10:15:00+03:00","updatedAt":"2026-04-30T10:15:00+03:00",
            "status":"open","fileIds":[],"rights":{"edit":true,"remove":false},"messageId":null,
            "extra":"synthetic-marker"
        }}),
    )
    .await;
    let result = tasks.result_add(Id(51), "Example text").await.unwrap();
    assert_eq!(result.id, Some(Id(17)));
    assert_eq!(result.task_id, Some(Id(51)));
    assert_eq!(result.text.as_deref(), Some("Example text"));
    assert_eq!(result.author_id, Some(Id(9)));
    assert_eq!(result.status.as_deref(), Some("open"));
    assert_eq!(
        result.created_at.as_deref(),
        Some("2026-04-30T10:15:00+03:00")
    );
    assert_eq!(result.updated_at, result.created_at);
    assert_eq!(result.file_ids, Some(vec![]));
    assert_eq!(result.message_id, None);
    let rights = result.rights.as_ref().unwrap();
    assert_eq!(rights.edit, Some(true));
    assert_eq!(rights.remove, Some(false));
    assert!(result.raw.get().contains("synthetic-marker"));
    assert!(!format!("{result:?}").contains("synthetic-marker"));
    assert!(!format!("{result:?}").contains("Example text"));

    respond(
        &server,
        FROM_CHAT,
        json!({"fields":{"messageId":335}}),
        json!({"item":{"id":18,"taskId":51,"messageId":"335","fileIds":null}}),
    )
    .await;
    let from_chat = tasks.result_add_from_chat_message(Id(335)).await.unwrap();
    assert_eq!(from_chat.id, Some(Id(18)));
    assert_eq!(from_chat.message_id, Some(Id(335)));
    assert_eq!(from_chat.file_ids, None);

    respond(
        &server,
        UPDATE,
        json!({"id":18,"fields":{"text":"Revised"}}),
        json!({"item":{"id":"18","taskId":51,"text":"Revised","messageId":335,"fileIds":[7,"8"]}}),
    )
    .await;
    let edited = tasks.result_update(Id(18), "Revised").await.unwrap();
    assert_eq!(edited.id, Some(Id(18)));
    assert_eq!(edited.text.as_deref(), Some("Revised"));
    assert_eq!(edited.message_id, Some(Id(335)));
    assert_eq!(edited.file_ids, Some(vec![Id(7), Id(8)]));
}

#[tokio::test]
async fn result_list_scopes_a_page_to_one_task_and_keeps_the_projection() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let params = ListParams {
        select: Some(vec!["author".into(), "status".into()]),
        filter: Some(vec![json!(["messageId", 335])]),
        order: Order(vec![Sort::desc("createdAt")]),
        pagination: Some(Pagination {
            limit: Some(10),
            offset: Some(0),
            ..Default::default()
        }),
    };
    respond(
        &server,
        LIST,
        json!({
            "filter":[["taskId",51],["messageId",335]], "select":["author","status"],
            "order":{"createdAt":"DESC"},"pagination":{"limit":10,"offset":0}
        }),
        json!({"items":[{"id":"18","author":{"name":"Synthetic author"},"status":"closed"}]}),
    )
    .await;
    let page = client.tasks().result_list(Id(51), &params).await.unwrap();
    assert_eq!(params.filter, Some(vec![json!(["messageId", 335])]));
    assert_eq!(page.len(), 1);
    let row = &page[0];
    assert_eq!(row.id, Some(Id(18)));
    assert_eq!(row.task_id, None);
    assert_eq!(row.text, None);
    assert_eq!(row.status.as_deref(), Some("closed"));
    assert!(row.raw.get().contains("Synthetic author"));
    assert!(!format!("{row:?}").contains("Synthetic author"));

    respond(
        &server,
        LIST,
        json!({"filter":[["taskId",51]]}),
        json!({"items":[]}),
    )
    .await;
    assert!(client
        .tasks()
        .result_list(Id(51), &ListParams::default())
        .await
        .unwrap()
        .is_empty());
}

#[tokio::test]
async fn malformed_or_mismatched_result_items_fail_closed() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let tasks = client.tasks();
    for result in [
        json!({"result":true}),
        json!([{"id":17}]),
        json!({"item":null}),
        json!({"item":[17]}),
        json!({"item":{}}),
        json!({"item":{"id":0}}),
        json!({"item":{"id":"invalid-marker"}}),
        json!({"item":{"id":17,"taskId":52}}),
        json!({"item":{"id":17,"rights":[true,false]}}),
        json!({"item":{"id":17,"fileIds":false}}),
    ] {
        respond(
            &server,
            ADD,
            json!({"fields":{"taskId":51,"text":"Done"}}),
            result,
        )
        .await;
        let err = tasks.result_add(Id(51), "Done").await.unwrap_err();
        assert!(matches!(err, Error::Protocol(_)));
        assert!(!format!("{err} {err:?}").contains("invalid-marker"));
    }
    respond(
        &server,
        FROM_CHAT,
        json!({"fields":{"messageId":335}}),
        json!({"item":{"id":17,"messageId":336}}),
    )
    .await;
    assert!(matches!(
        tasks.result_add_from_chat_message(Id(335)).await,
        Err(Error::Protocol(_))
    ));
    respond(
        &server,
        UPDATE,
        json!({"id":17,"fields":{"text":"Done"}}),
        json!({"item":{"id":18}}),
    )
    .await;
    assert!(matches!(
        tasks.result_update(Id(17), "Done").await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn list_never_returns_a_partial_or_unscoped_page() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for result in [
        json!([]),
        json!({}),
        json!({"items":null}),
        json!({"items":false}),
        json!({"items":[{}]}),
        json!({"items":[{"id":"0"}]}),
        json!({"items":[{"id":1}, {"id":2,"taskId":52}]}),
    ] {
        respond(&server, LIST, json!({"filter":[["taskId",51]]}), result).await;
        assert!(matches!(
            client
                .tasks()
                .result_list(Id(51), &ListParams::default())
                .await,
            Err(Error::Protocol(_))
        ));
    }
}

#[tokio::test]
async fn only_list_retries_a_gateway_failure() {
    let server = MockServer::start().await;
    for name in [DELETE, ADD, FROM_CHAT, UPDATE, REMOVE, LIST] {
        Mock::given(method("POST"))
            .and(path(format!("{V3}{name}")))
            .respond_with(ResponseTemplate::new(502))
            .expect(if name == LIST { 2 } else { 1 })
            .mount(&server)
            .await;
    }
    for (_, err) in failures(&client(&server, V3), Id(7)).await {
        assert_eq!(err.api().unwrap().http_status, 502);
    }
}

#[tokio::test]
async fn update_retains_v3_validation_details_without_logging_them() {
    let server = MockServer::start().await;
    let envelope = json!({"error":{
        "code":"VALIDATION","message":"synthetic-marker",
        "validation":[{"field":"text","message":"synthetic-marker"}]
    }});
    Mock::given(method("POST"))
        .and(path(format!("{V3}{UPDATE}")))
        .and(body_json(json!({"id":17,"fields":{"text":"Done"}})))
        .respond_with(ResponseTemplate::new(400).set_body_json(envelope))
        .expect(1)
        .mount(&server)
        .await;
    let err = client(&server, V3)
        .tasks()
        .result_update(Id(17), "Done")
        .await
        .unwrap_err();
    assert!(err.is_code("VALIDATION"));
    assert_eq!(err.api().unwrap().validation[0].field, "text");
    assert!(!format!("{err} {err:?}").contains("synthetic-marker"));
}

#[tokio::test]
async fn conflicting_success_and_limit_error_never_replays_a_chat_result() {
    let server = MockServer::start().await;
    let envelope = json!({
        "result":{"item":{"id":18,"messageId":335}},
        "error":"QUERY_LIMIT_EXCEEDED"
    });
    Mock::given(method("POST"))
        .and(path(format!("{V3}{FROM_CHAT}")))
        .and(body_json(json!({"fields":{"messageId":335}})))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .expect(1)
        .mount(&server)
        .await;
    let err = client(&server, V3)
        .tasks()
        .result_add_from_chat_message(Id(335))
        .await
        .unwrap_err();
    assert!(matches!(err, Error::Protocol(_)));
}

#[tokio::test]
async fn nested_result_filters_cannot_override_the_task() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    let params = ListParams {
        filter: Some(vec![
            json!({"logic":"or","conditions":[["taskId",52], ["id",17]]}),
        ]),
        ..Default::default()
    };
    assert!(matches!(
        client.tasks().result_list(Id(51), &params).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn creating_from_chat_requires_a_confirmed_source_message() {
    let server = MockServer::start().await;
    let client = client(&server, V3);
    for item in [json!({"id":18,"messageId":null}), json!({"id":18})] {
        respond(
            &server,
            FROM_CHAT,
            json!({"fields":{"messageId":335}}),
            json!({"item": item}),
        )
        .await;
        assert!(matches!(
            client.tasks().result_add_from_chat_message(Id(335)).await,
            Err(Error::Protocol(_))
        ));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

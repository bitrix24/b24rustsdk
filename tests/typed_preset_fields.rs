#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::preset_fields::{FieldValues, PresetFieldKey, SortIndex, YesNo};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const PRESET: Id = Id(27);

fn key() -> PresetFieldKey {
    PresetFieldKey::new(PRESET, Id(3))
}

fn client(server: &MockServer, v3: bool) -> Client {
    let prefix = if v3 { "rest/api" } else { "rest" };
    Client::builder(format!("{}/{prefix}/1/test/", server.uri()))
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

fn preset() -> Value {
    json!({"preset":{"ID":27}})
}

fn keyed() -> Value {
    json!({"preset":{"ID":27},"ID":3})
}

async fn respond(server: &MockServer, action: &str, params: Value, reply: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(format!(
            "/rest/1/test/crm.requisite.preset.field.{action}.json"
        )))
        .and(body_json(params))
        .respond_with(reply)
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn ok(server: &MockServer, action: &str, params: Value, result: Value) {
    respond(
        server,
        action,
        params,
        ResponseTemplate::new(200).set_body_json(json!({"result":result})),
    )
    .await;
}

async fn raw(server: &MockServer, action: &str, params: Value, data: &str) {
    respond(
        server,
        action,
        params,
        ResponseTemplate::new(200).set_body_raw(data, "application/json"),
    )
    .await;
}

#[tokio::test]
async fn descriptions_and_available_codes_are_distinct_unwrapped_results() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    ok(&s, "fields", json!({}), json!({
        "ID":{"type":"integer","isReadOnly":true},
        "FIELD_NAME":{"type":"string","isRequired":true,"isDynamic":false,"future":"private-marker"},
        "FIELD_TITLE":{"type":"string","isRequired":false},
        "IN_SHORT_LIST":{"type":"char","isMultiple":false},
        "SORT":{"type":"integer","isImmutable":false}
    })).await;
    let fields = api.fields().await.unwrap();
    assert_eq!(fields["ID"].is_read_only, Some(true));
    assert_eq!(fields["FIELD_NAME"].is_required, Some(true));
    assert_eq!(fields["FIELD_NAME"].is_dynamic, Some(false));
    assert_eq!(fields["FIELD_TITLE"].is_required, Some(false));
    assert_eq!(fields["IN_SHORT_LIST"].field_type.as_deref(), Some("char"));
    assert_eq!(fields["SORT"].is_immutable, Some(false));
    assert!(fields["FIELD_NAME"].raw.get().contains("private-marker"));
    assert!(!format!("{fields:?}").contains("private-marker"));

    ok(
        &s,
        "availabletoadd",
        preset(),
        json!(["UF_CRM_PRIVATE", "RQ_ADDR"]),
    )
    .await;
    let codes = api.available_to_add(PRESET).await.unwrap();
    assert_eq!(codes.codes, ["UF_CRM_PRIVATE", "RQ_ADDR"]);
    assert!(codes.raw.get().contains("UF_CRM_PRIVATE"));
    assert!(!format!("{codes:?}").contains("PRIVATE"));
    ok(&s, "availabletoadd", preset(), json!([])).await;
    assert!(api.available_to_add(PRESET).await.unwrap().codes.is_empty());
}

#[tokio::test]
async fn get_and_list_keep_empty_titles_zero_sort_and_wire_order() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    ok(
        &s,
        "get",
        keyed(),
        json!({"ID":"3","FIELD_NAME":"RQ_INN","FIELD_TITLE":"private-marker",
        "IN_SHORT_LIST":"N","SORT":"0","EXTRA":{"shown":false}}),
    )
    .await;
    let row = api.get(key()).await.unwrap();
    assert_eq!(row.id, Some(Id(3)));
    assert_eq!(row.field_name.as_deref(), Some("RQ_INN"));
    assert_eq!(row.field_title.as_deref(), Some("private-marker"));
    assert_eq!(row.in_short_list, Some(YesNo::No));
    assert_eq!(row.sort, Some(SortIndex(0)));
    assert!(row.raw.get().contains("shown"));
    assert!(!format!("{row:?}").contains("private-marker"));

    let a = json!({"ID":8,"FIELD_NAME":"UF_CRM_42","FIELD_TITLE":"","IN_SHORT_LIST":"Y","SORT":0});
    let b = json!({"ID":"3","FIELD_NAME":"RQ_ADDR","FIELD_TITLE":null});
    for result in [json!([a, b]), json!({"10":a,"0":b})] {
        ok(&s, "list", preset(), result).await;
        let rows = api.list(PRESET).await.unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].id, Some(Id(8)));
        assert_eq!(rows[0].field_title.as_deref(), Some(""));
        assert_eq!(rows[0].sort, Some(SortIndex(0)));
        assert_eq!(rows[0].in_short_list, Some(YesNo::Yes));
        assert_eq!(rows[1].id, Some(Id(3)));
        assert_eq!(rows[1].field_title, None);
        assert_eq!(rows[1].sort, None);
        assert!(rows[1].raw.get().contains("null"));
    }
    for empty in [json!([]), json!({})] {
        ok(&s, "list", preset(), empty).await;
        assert!(api.list(PRESET).await.unwrap().is_empty());
    }
}

#[tokio::test]
async fn writes_keep_the_parent_separate_and_preserve_false() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    let mut fields = FieldValues::new("UF_CRM_PRIVATE");
    assert!(!format!("{fields:?}").contains("PRIVATE"));
    for result in [json!("3"), json!(3)] {
        ok(
            &s,
            "add",
            json!({"preset":{"ID":27},"fields":{"FIELD_NAME":"UF_CRM_PRIVATE"}}),
            result,
        )
        .await;
        assert_eq!(api.add(PRESET, &fields).await.unwrap(), Id(3));
    }
    fields.field_title = Some(String::new());
    fields.sort = Some(0);
    fields.in_short_list = Some(YesNo::No);
    for flag in [false, true] {
        ok(
            &s,
            "update",
            json!({"preset":{"ID":27},"ID":3,"fields":{
                "FIELD_NAME":"UF_CRM_PRIVATE","FIELD_TITLE":"","SORT":0,"IN_SHORT_LIST":"N"
            }}),
            json!(flag),
        )
        .await;
        assert_eq!(api.update(key(), &fields).await.unwrap(), flag);
        ok(&s, "delete", keyed(), json!(flag)).await;
        assert_eq!(api.delete(key()).await.unwrap(), flag);
    }
}

#[tokio::test]
async fn crm_code_limit_applies_only_to_writes_and_includes_the_prefix() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    let limit = format!("UF_CRM_{}", "A".repeat(43));
    let longer = format!("{limit}B");
    assert_eq!((limit.len(), longer.len()), (50, 51));

    let invalid = FieldValues::new(&longer);
    assert!(matches!(
        api.add(PRESET, &invalid).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(
        api.update(key(), &invalid).await,
        Err(Error::Params(_))
    ));
    assert!(s.received_requests().await.unwrap().is_empty());

    for code in [limit, format!("UF_LEGACY_{}", "X".repeat(51))] {
        let fields = FieldValues::new(&code);
        let mut body = preset();
        body["fields"] = json!({"FIELD_NAME":code});
        ok(&s, "add", body.clone(), json!(3)).await;
        assert_eq!(api.add(PRESET, &fields).await.unwrap(), Id(3));
        body["ID"] = json!(3);
        ok(&s, "update", body, json!(true)).await;
        assert!(api.update(key(), &fields).await.unwrap());
    }

    let row = json!({"ID":3, "FIELD_NAME":longer});
    ok(&s, "get", keyed(), row.clone()).await;
    ok(&s, "list", preset(), json!([row])).await;
    ok(&s, "availabletoadd", preset(), json!([longer])).await;
    let expected = Some(longer.as_str());
    assert_eq!(
        api.get(key()).await.unwrap().field_name.as_deref(),
        expected
    );
    assert_eq!(
        api.list(PRESET).await.unwrap()[0].field_name.as_deref(),
        expected
    );
    assert_eq!(api.available_to_add(PRESET).await.unwrap().codes, [longer]);
}

#[tokio::test]
async fn v3_and_invalid_inputs_never_send() {
    let s = MockServer::start().await;
    let v3 = client(&s, true);
    let api = v3.preset_fields();
    let bad = PresetFieldKey::new(Id(0), Id(0));
    let empty = FieldValues::new("");
    for error in [
        api.fields().await.unwrap_err(),
        api.available_to_add(Id(0)).await.unwrap_err(),
        api.get(bad).await.unwrap_err(),
        api.list(Id(0)).await.unwrap_err(),
        api.add(Id(0), &empty).await.unwrap_err(),
        api.update(bad, &empty).await.unwrap_err(),
        api.delete(bad).await.unwrap_err(),
    ] {
        assert!(matches!(error, Error::V3Unsupported(_)));
    }
    let c = client(&s, false);
    let api = c.preset_fields();
    let fields = FieldValues::new("RQ_NAME");
    assert!(matches!(
        api.available_to_add(Id(0)).await,
        Err(Error::Params(_))
    ));
    assert!(matches!(api.list(Id(0)).await, Err(Error::Params(_))));
    assert!(matches!(
        api.add(Id(0), &fields).await,
        Err(Error::Params(_))
    ));
    for k in [
        PresetFieldKey::new(Id(0), Id(3)),
        PresetFieldKey::new(PRESET, Id(0)),
    ] {
        assert!(matches!(api.get(k).await, Err(Error::Params(_))));
        assert!(matches!(
            api.update(k, &fields).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(api.delete(k).await, Err(Error::Params(_))));
    }
    for code in [
        "",
        "  ",
        "ID",
        "RQ_",
        "UF_",
        " RQ_INN",
        "UF_PRIVATE X",
        "RQ_INN\n",
    ] {
        let invalid = FieldValues::new(code);
        assert!(matches!(
            api.add(PRESET, &invalid).await,
            Err(Error::Params(_))
        ));
        assert!(matches!(
            api.update(key(), &invalid).await,
            Err(Error::Params(_))
        ));
    }
    assert!(s.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_metadata_and_code_collections_fail_closed() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    for body in [
        r#"{"result":[]}"#,
        r#"{"result":{"fields":{"ID":{"type":"integer"}}}}"#,
        r#"{"result":{"ID":{"type":"integer"},"ID":{"type":"string"}}}"#,
        r#"{"result":{"FIELD_TITLE":{"type":""}}}"#,
        r#"{"result":{"SORT":{"type":"integer","isRequired":0}}}"#,
    ] {
        raw(&s, "fields", json!({}), body).await;
        assert!(matches!(api.fields().await, Err(Error::Protocol(_))));
    }
    for data in [
        json!({}),
        json!(null),
        json!({"fields":[]}),
        json!([{"FIELD_NAME":"RQ_NAME"}]),
        json!([""]),
        json!([false]),
        json!(["RQ_INN", "RQ_INN"]),
    ] {
        ok(&s, "availabletoadd", preset(), data).await;
        assert!(matches!(
            api.available_to_add(PRESET).await,
            Err(Error::Protocol(_))
        ));
    }
    raw(&s, "availabletoadd", preset(), r#"{"result":[],"next":0}"#).await;
    assert!(matches!(
        api.available_to_add(PRESET).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn conflicting_ids_and_wrong_wrappers_are_not_fields() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    for body in [
        r#"{"result":{"ID":4,"FIELD_NAME":"RQ_INN"}}"#,
        r#"{"result":{"ID":"0","FIELD_NAME":"RQ_INN"}}"#,
        r#"{"result":{"ID":4,"ID":3,"FIELD_NAME":"RQ_INN"}}"#,
        r#"{"result":{"ID":3,"id":4,"FIELD_NAME":"RQ_INN"}}"#,
        r#"{"result":{"ID":3,"PRESET_ID":28,"FIELD_NAME":"RQ_INN"}}"#,
        r#"{"result":{"ID":3,"FIELD_NAME":""}}"#,
        r#"{"result":{"ID":3,"FIELD_NAME":"RQ_INN","IN_SHORT_LIST":false}}"#,
        r#"{"result":{"FIELD_NAME":"RQ_INN"}}"#,
        r#"{"result":{"field":{"ID":3,"FIELD_NAME":"RQ_INN"}}}"#,
        r#"{"result":[3,"RQ_INN"]}"#,
        r#"{"result":null}"#,
    ] {
        raw(&s, "get", keyed(), body).await;
        assert!(matches!(api.get(key()).await, Err(Error::Protocol(_))));
    }
    for body in [
        r#"{"result":{"items":[]}}"#,
        r#"{"result":[{"ID":1,"FIELD_NAME":"RQ_ADDR"},{"ID":"1","FIELD_NAME":"RQ_NAME"}]}"#,
        r#"{"result":{"2":{"ID":3,"FIELD_NAME":"RQ_ADDR"},"2":{"ID":4,"FIELD_NAME":"RQ_NAME"}}}"#,
        r#"{"result":{"x":{"ID":3,"FIELD_NAME":"RQ_ADDR"}}}"#,
        r#"{"result":{"0":{"FIELD_NAME":"RQ_ADDR"}}}"#,
        r#"{"result":[{"ID":0,"FIELD_NAME":"RQ_INN"}]}"#,
        r#"{"result":[{"ID":3,"FIELD_NAME":"RQ_INN","SORT":false}]}"#,
        r#"{"result":[false]}"#,
        r#"{"result":[],"total":1}"#,
        r#"{"result":[],"next":50}"#,
    ] {
        raw(&s, "list", preset(), body).await;
        assert!(matches!(api.list(PRESET).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn writes_require_exact_scalar_shapes() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    let fields = FieldValues::new("RQ_INN");
    let add = json!({"preset":{"ID":27},"fields":{"FIELD_NAME":"RQ_INN"}});
    let update = json!({"preset":{"ID":27},"ID":3,"fields":{"FIELD_NAME":"RQ_INN"}});
    for result in [
        json!(0),
        json!("0"),
        json!(null),
        json!(true),
        json!({"ID":3}),
        json!([3]),
    ] {
        ok(&s, "add", add.clone(), result).await;
        assert!(matches!(
            api.add(PRESET, &fields).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!(1),
        json!("false"),
        json!(null),
        json!({"result":true}),
    ] {
        ok(&s, "update", update.clone(), result.clone()).await;
        assert!(matches!(
            api.update(key(), &fields).await,
            Err(Error::Protocol(_))
        ));
        ok(&s, "delete", keyed(), result).await;
        assert!(matches!(api.delete(key()).await, Err(Error::Protocol(_))));
    }
    raw(
        &s,
        "add",
        add,
        r#"{"result":3,"error":"QUERY_LIMIT_EXCEEDED"}"#,
    )
    .await;
    assert!(matches!(
        api.add(PRESET, &fields).await,
        Err(Error::Protocol(_))
    ));
    assert_eq!(s.received_requests().await.unwrap().len(), 15);
}

#[tokio::test]
async fn only_read_calls_replay_an_ambiguous_failure() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    let fields = FieldValues::new("RQ_ADDR");
    let add = json!({"preset":{"ID":27},"fields":{"FIELD_NAME":"RQ_ADDR"}});
    let update = json!({"preset":{"ID":27},"ID":3,"fields":{"FIELD_NAME":"RQ_ADDR"}});
    for (action, body) in [
        ("fields", json!({})),
        ("availabletoadd", preset()),
        ("get", keyed()),
        ("list", preset()),
        ("add", add),
        ("update", update),
        ("delete", keyed()),
    ] {
        respond(&s, action, body, ResponseTemplate::new(502)).await;
    }
    ok(&s, "fields", json!({}), json!({})).await;
    ok(&s, "availabletoadd", preset(), json!([])).await;
    ok(&s, "get", keyed(), json!({"ID":3,"FIELD_NAME":"RQ_ADDR"})).await;
    ok(&s, "list", preset(), json!([])).await;
    api.fields().await.unwrap();
    api.available_to_add(PRESET).await.unwrap();
    api.get(key()).await.unwrap();
    api.list(PRESET).await.unwrap();
    for err in [
        api.add(PRESET, &fields).await.unwrap_err(),
        api.update(key(), &fields).await.unwrap_err(),
        api.delete(key()).await.unwrap_err(),
    ] {
        let info = err.api().unwrap();
        assert_eq!((info.http_status, info.attempt), (502, 1));
    }
    assert_eq!(s.received_requests().await.unwrap().len(), 11);
}

#[tokio::test]
async fn explicit_limiting_and_empty_api_codes_retain_the_client_policy() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.preset_fields();
    let body = json!({"preset":{"ID":27},"fields":{"FIELD_NAME":"RQ_INN"}});
    respond(
        &s,
        "add",
        body.clone(),
        ResponseTemplate::new(503).set_body_json(json!({"error":"QUERY_LIMIT_EXCEEDED"})),
    )
    .await;
    ok(&s, "add", body, json!(3)).await;
    assert_eq!(
        api.add(PRESET, &FieldValues::new("RQ_INN")).await.unwrap(),
        Id(3)
    );
    respond(
        &s,
        "delete",
        keyed(),
        ResponseTemplate::new(400)
            .set_body_json(json!({"error":"","error_description":"private-marker"})),
    )
    .await;
    let error = api.delete(key()).await.unwrap_err();
    let info = error.api().unwrap();
    assert_eq!(info.code, "");
    assert_eq!(info.description, "private-marker");
    assert!(!format!("{error:?} {error}").contains("private-marker"));
    assert_eq!(s.received_requests().await.unwrap().len(), 3);
}

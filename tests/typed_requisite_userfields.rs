#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::requisite_userfields::{
    EnumValue, FieldValues, Filter, FilterMode, Label, ListParams, Order, Sort, SortIndex, YesNo,
};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ID: Id = Id(17);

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

async fn respond(s: &MockServer, action: &str, body: Value, response: ResponseTemplate) {
    Mock::given(method("POST"))
        .and(path(format!(
            "/rest/1/test/crm.requisite.userfield.{action}.json"
        )))
        .and(body_json(body))
        .respond_with(response)
        .up_to_n_times(1)
        .expect(1)
        .mount(s)
        .await;
}

async fn ok(s: &MockServer, action: &str, body: Value, result: Value) {
    respond(
        s,
        action,
        body,
        ResponseTemplate::new(200).set_body_json(json!({"result":result})),
    )
    .await;
}

fn keyed() -> Value {
    json!({"id":17})
}

fn patch() -> FieldValues {
    FieldValues {
        mandatory: Some(YesNo::No),
        ..Default::default()
    }
}

#[tokio::test]
async fn create_validates_final_size_but_leaves_prefix_and_case_to_rest() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    for prefix in ["", "uf_", "UF_", "UF_CRM_", "uf_Crm_"] {
        let name = format!("{prefix}{}1_a", "Z".repeat(40));
        let fields = FieldValues::new(&name, "future_type");
        ok(
            &s,
            "add",
            json!({"fields":{"FIELD_NAME":name,"USER_TYPE_ID":"future_type"}}),
            json!("017"),
        )
        .await;
        assert_eq!(api.add(&fields).await.unwrap(), ID);
        assert!(matches!(
            api.add(&FieldValues::new(format!("{name}X"), "string"))
                .await,
            Err(Error::Params(_))
        ));
    }
    assert_eq!(s.received_requests().await.unwrap().len(), 5);
}

#[tokio::test]
async fn writes_keep_flags_translations_zeroes_unknown_settings_and_enum_operations() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    let mut first = EnumValue::new("private-marker");
    first.def = Some(YesNo::Yes);
    first.sort = Some(0);
    first.xml_id = Some("ext-1".into());
    first.extra.insert("EXT".into(), json!(false));
    let mut fields = FieldValues::new("grade", "enumeration");
    fields.label = Some("Grade".into());
    fields.edit_form_label = Some(Label::Localized([("ru".into(), "Вид".into())].into()));
    fields.list_column_label = Some(Label::Text("Type".into()));
    fields.sort = Some(0);
    fields.multiple = Some(YesNo::Yes);
    fields.mandatory = Some(YesNo::No);
    fields.show_filter = Some(YesNo::Yes);
    fields.show_in_list = Some(YesNo::No);
    fields.edit_in_list = Some(YesNo::No);
    fields.is_searchable = Some(YesNo::Yes);
    fields.settings = Some(
        [
            ("DISPLAY".into(), json!("UI")),
            ("CUSTOM".into(), json!([false, 0, null])),
        ]
        .into_iter()
        .collect(),
    );
    fields.list = Some(vec![first.clone(), EnumValue::new("Other")]);
    fields.extra.insert("SORT".into(), json!(12));
    fields
        .extra
        .insert("future".into(), json!({"active":false}));
    ok(&s, "add", json!({"fields":{
        "FIELD_NAME":"grade","USER_TYPE_ID":"enumeration","LABEL":"Grade",
        "EDIT_FORM_LABEL":{"ru":"Вид"},"LIST_COLUMN_LABEL":"Type","SORT":0,
        "MULTIPLE":"Y","MANDATORY":"N","SHOW_FILTER":"Y","SHOW_IN_LIST":"N",
        "EDIT_IN_LIST":"N","IS_SEARCHABLE":"Y",
        "SETTINGS":{"DISPLAY":"UI","CUSTOM":[false,0,null]},"future":{"active":false},
        "LIST":[{"VALUE":"private-marker","DEF":"Y","SORT":0,"XML_ID":"ext-1","EXT":false},{"VALUE":"Other"}]
    }}), json!(17)).await;
    assert_eq!(api.add(&fields).await.unwrap(), ID);
    assert!(
        !format!("{fields:?} {first:?} {:?}", fields.edit_form_label).contains("private-marker")
    );

    first.id = Some(Id(4));
    first.def = Some(YesNo::No);
    let update = FieldValues {
        list: Some(vec![first, EnumValue::remove(Id(5)), EnumValue::new("New")]),
        show_filter: Some(YesNo::No),
        ..Default::default()
    };
    ok(
        &s,
        "update",
        json!({"id":17,"fields":{"SHOW_FILTER":"N","LIST":[
            {"ID":4,"VALUE":"private-marker","DEF":"N","SORT":0,"XML_ID":"ext-1","EXT":false},
            {"ID":5,"DEL":"Y"},{"VALUE":"New"}
        ]}}),
        json!(false),
    )
    .await;
    assert!(!api.update(ID, &update).await.unwrap());
    ok(&s, "delete", keyed(), json!(false)).await;
    assert!(!api.delete(ID).await.unwrap());
}

#[tokio::test]
async fn get_preserves_stored_modes_locales_and_raw_at_both_levels() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    let row = json!({
        "ID":"017","ENTITY_ID":"CRM_REQUISITE","FIELD_NAME":"UF_CRM_GRADE","USER_TYPE_ID":"enumeration",
        "SORT":"0","XML_ID":null,"MULTIPLE":"N","SHOW_FILTER":"E","EDIT_FORM_LABEL":{"ru":"private-marker"},
        "LIST":[{"ID":"4","SORT":"0","DEF":"N","VALUE":"private-marker","CUSTOM":{"x":0}}],
        "SETTINGS":{"CUSTOM":false,"DEFAULT_VALUE":0},"OTHER":null
    });
    ok(&s, "get", keyed(), row.clone()).await;
    let field = api.get(ID).await.unwrap();
    assert_eq!(
        (field.id, field.sort, field.multiple),
        (Some(ID), Some(SortIndex(0)), Some(YesNo::No))
    );
    assert!(field.xml_id.is_none() && field.mandatory.is_none());
    assert_eq!(field.show_filter.as_deref(), Some("E"));
    assert_eq!(field.settings.as_ref().unwrap()["CUSTOM"], false);
    assert_eq!(
        field.edit_form_label,
        Some(Label::Localized(
            [("ru".into(), "private-marker".into())].into()
        ))
    );
    let option = &field.list.as_ref().unwrap()[0];
    assert_eq!(
        (option.id, option.sort, option.def),
        (Some(Id(4)), Some(SortIndex(0)), Some(YesNo::No))
    );
    assert_eq!(option.xml_id, None);
    assert_eq!(
        serde_json::from_str::<Value>(option.raw.get()).unwrap(),
        row["LIST"][0]
    );
    assert_eq!(serde_json::from_str::<Value>(field.raw.get()).unwrap(), row);
    assert!(!format!("{field:?} {option:?} {:?}", field.edit_form_label).contains("private-marker"));
}

#[tokio::test]
async fn list_is_unpaginated_and_distinguishes_absence_empty_lists_and_zero_total() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    let params = ListParams {
        order: Order(vec![Sort::desc("SORT"), Sort::asc("ID")]),
        filter: Some(Filter {
            id: Some(ID),
            field_name: Some("UF_CRM_GRADE".into()),
            lang: Some("ru".into()),
            user_type_id: Some("enumeration".into()),
            xml_id: Some("private-marker".into()),
            sort: Some(0),
            mandatory: Some(YesNo::No),
            show_filter: Some(FilterMode::Mask),
            ..Default::default()
        }),
    };
    let body = json!({"order":{"SORT":"DESC","ID":"ASC"},"filter":{
        "ID":17,"FIELD_NAME":"UF_CRM_GRADE","LANG":"ru","USER_TYPE_ID":"enumeration",
        "SORT":0,"MANDATORY":"N","SHOW_FILTER":"E","XML_ID":"private-marker"
    }});
    let result = json!([{"ID":"017","EDIT_FORM_LABEL":"Вид","HELP_MESSAGE":null,
        "LIST":[{"ID":4,"VALUE":"private-marker","XML_ID":"ext-1"}]}]);
    respond(
        &s,
        "list",
        body,
        ResponseTemplate::new(200).set_body_json(json!({"result":result,"total":"1"})),
    )
    .await;
    let list = api.list(&params).await.unwrap();
    assert_eq!(list.total, Some(1));
    let field = &list.fields[0];
    assert_eq!(field.edit_form_label, Some(Label::Text("Вид".into())));
    assert!(field.help_message.is_none());
    assert_eq!(
        field.list.as_ref().unwrap()[0].xml_id.as_deref(),
        Some("ext-1")
    );
    assert!(!format!("{list:?} {params:?} {:?}", params.filter).contains("private-marker"));
    let requests = s.received_requests().await.unwrap();
    assert!(std::str::from_utf8(&requests[0].body)
        .unwrap()
        .contains(r#""order":{"SORT":"DESC","ID":"ASC"}"#));

    ok(
        &s,
        "list",
        json!({}),
        json!([{"ID":2,"LIST":[]},{"ID":"1"}]),
    )
    .await;
    let list = api.list(&ListParams::default()).await.unwrap();
    assert!(list.total.is_none());
    assert_eq!(list.fields[0].id, Some(Id(2)));
    assert!(list.fields[0].list.as_ref().unwrap().is_empty());
    assert!(list.fields[1].list.is_none());
    respond(
        &s,
        "list",
        json!({}),
        ResponseTemplate::new(200).set_body_json(json!({"result":[],"total":0})),
    )
    .await;
    let empty = api.list(&ListParams::default()).await.unwrap();
    assert_eq!(empty.total, Some(0));
    assert!(empty.fields.is_empty());
}

#[tokio::test]
async fn version_precedes_validation_and_invalid_parameters_never_reach_http() {
    let s = MockServer::start().await;
    let v3 = client(&s, true);
    let api = v3.requisite_userfields();
    let zero = Id(0);
    let empty = FieldValues::default();
    let invalid = ListParams {
        order: Order(vec![Sort::asc("LANG")]),
        ..Default::default()
    };
    for (action, err) in [
        ("add", api.add(&empty).await.unwrap_err()),
        ("update", api.update(zero, &empty).await.unwrap_err()),
        ("delete", api.delete(zero).await.unwrap_err()),
        ("get", api.get(zero).await.unwrap_err()),
        ("list", api.list(&invalid).await.unwrap_err()),
    ] {
        assert!(
            matches!(err, Error::V3Unsupported(m) if m == format!("crm.requisite.userfield.{action}"))
        );
    }
    let c = client(&s, false);
    let api = c.requisite_userfields();
    for err in [
        api.update(zero, &patch()).await.unwrap_err(),
        api.delete(zero).await.unwrap_err(),
        api.get(zero).await.unwrap_err(),
        api.update(ID, &empty).await.unwrap_err(),
        api.add(&empty).await.unwrap_err(),
        api.add(&FieldValues::new("name", " ")).await.unwrap_err(),
        api.list(&invalid).await.unwrap_err(),
        api.list(&ListParams {
            order: Order(vec![Sort::asc("ID"), Sort::desc("ID")]),
            filter: None,
        })
        .await
        .unwrap_err(),
    ] {
        assert!(matches!(err, Error::Params(_)));
    }
    for name in ["", " ", "UF_", "uf_crm_", "foo!", "Я", "bad-key", "x\ny"] {
        assert!(matches!(
            api.add(&FieldValues::new(name, "string")).await,
            Err(Error::Params(_))
        ));
    }
    for filter in [
        Filter {
            id: Some(zero),
            ..Default::default()
        },
        Filter {
            field_name: Some("SHORT".into()),
            ..Default::default()
        },
        Filter {
            lang: Some(" ".into()),
            ..Default::default()
        },
        Filter {
            user_type_id: Some("".into()),
            ..Default::default()
        },
    ] {
        let params = ListParams {
            filter: Some(filter),
            ..Default::default()
        };
        assert!(matches!(api.list(&params).await, Err(Error::Params(_))));
    }
    for (key, value) in [
        ("ID", json!(17)),
        ("id", json!(1)),
        ("ENTITY_ID", json!("CRM_REQUISITE")),
        ("FIELD_NAME", json!("new")),
        ("USER_TYPE_ID", json!("string")),
        ("MULTIPLE", json!("N")),
        (" multiple ", json!("N")),
        ("LABEL", json!("ignored")),
        ("MANDATORY", json!(false)),
        ("SHOW_FILTER", json!("E")),
        ("HELP_MESSAGE", json!({"ru":0})),
        ("SORT", json!(false)),
        ("SETTINGS", json!([])),
        ("SETTINGS", json!({"ROWS":51})),
        (" ", json!(0)),
    ] {
        let mut fields = FieldValues::default();
        fields.extra.insert(key.into(), value);
        assert!(
            matches!(api.update(ID, &fields).await, Err(Error::Params(_))),
            "{key}"
        );
    }
    for (key, value) in [
        ("ENTITY_ID", json!("CRM_LEAD")),
        ("ID", json!(17)),
        ("MULTIPLE", json!("Y")),
        ("SHOW_FILTER", json!("I")),
        ("IS_SEARCHABLE", json!({"Y":null})),
        ("LIST", json!([])),
    ] {
        let mut fields = FieldValues::new("test", "boolean");
        fields.extra.insert(key.into(), value);
        assert!(
            matches!(api.add(&fields).await, Err(Error::Params(_))),
            "{key}"
        );
    }
    assert!(s.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn invalid_options_cannot_be_injected_through_extra() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    for list in [
        json!(null),
        json!({}),
        json!([1]),
        json!([{}]),
        json!([{"VALUE":" "}]),
        json!([{"VALUE":"one","DEF":"E"}]),
        json!([{"VALUE":"one","DEL":"Y"}]),
        json!([{"ID":0,"VALUE":"x"}]),
        json!([{"id":1,"VALUE":"x"}]),
        json!([{"VALUE":"x","XML_ID":"ext"},{"VALUE":"y","XML_ID":"ext"}]),
        json!([{"ID":"01","VALUE":"x"},{"ID":1,"DEL":"Y"}]),
    ] {
        let mut fields = FieldValues::new("test", "enumeration");
        fields.extra.insert("LIST".into(), list);
        assert!(matches!(api.add(&fields).await, Err(Error::Params(_))));
        fields.field_name = None;
        fields.user_type_id = None;
        assert!(matches!(
            api.update(ID, &fields).await,
            Err(Error::Params(_))
        ));
    }
    let mut fields = FieldValues::new("test", "enumeration");
    fields.list = Some(vec![EnumValue::remove(Id(1))]);
    assert!(matches!(api.add(&fields).await, Err(Error::Params(_))));
    assert!(s.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn list_checks_exact_field_name_and_unique_match_even_on_partial_rows() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    let params = ListParams {
        filter: Some(Filter {
            field_name: Some("UF_CRM_GRADE".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    let body = json!({"filter":{"FIELD_NAME":"UF_CRM_GRADE"}});
    for response in [
        json!([{"ID":18,"FIELD_NAME":"UF_CRM_PRICE"}]),
        json!([{"ID":17},{"ID":18}]),
        json!([{"ID":17,"FIELD_NAME":"UF_CRM_GRADE"},{"ID":18}]),
    ] {
        ok(&s, "list", body.clone(), response).await;
        assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
    }

    ok(
        &s,
        "list",
        body.clone(),
        json!([{"ID":17,"FIELD_NAME":"UF_CRM_GRADE"}]),
    )
    .await;
    assert_eq!(api.list(&params).await.unwrap().fields[0].id, Some(ID));

    ok(&s, "list", body, json!([{"ID":17}])).await;
    let partial = api.list(&params).await.unwrap();
    assert_eq!(partial.fields[0].id, Some(ID));
    assert!(partial.fields[0].field_name.is_none());
}

#[tokio::test]
async fn list_rejects_the_same_field_name_under_different_ids() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    ok(
        &s,
        "list",
        json!({}),
        json!([
            {"ID":17,"FIELD_NAME":"UF_CRM_GRADE"},
            {"ID":18,"FIELD_NAME":"UF_CRM_GRADE"}
        ]),
    )
    .await;
    assert!(matches!(
        api.list(&ListParams::default()).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn wrong_identity_partial_collections_and_invalid_results_are_protocol_errors() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    let params = ListParams {
        filter: Some(Filter {
            id: Some(ID),
            ..Default::default()
        }),
        ..Default::default()
    };
    for row in [
        json!(null),
        json!(false),
        json!([]),
        json!({}),
        json!({"ID":0}),
        json!({"ID":18}),
        json!({"ID":17,"id":18}),
        json!({"ID":17,"ENTITY_ID":"CRM_CONTACT"}),
        json!({"ID":17,"FIELD_NAME":"bad"}),
        json!({"ID":17,"MANDATORY":false}),
        json!({"ID":17,"LIST":{}}),
        json!({"ID":17,"LIST":[{}]}),
        json!({"ID":17,"LIST":[{"ID":0}]}),
        json!({"ID":17,"LIST":[{"ID":1,"id":2}]}),
        json!({"ID":17,"LIST":[{"ID":4,"USER_FIELD_ID":18}]}),
        json!({"ID":17,"LIST":[{"ID":4},{"ID":"04"}]}),
    ] {
        ok(&s, "get", keyed(), row.clone()).await;
        assert!(matches!(api.get(ID).await, Err(Error::Protocol(_))));
        ok(&s, "list", json!({"filter":{"ID":17}}), json!([row])).await;
        assert!(matches!(api.list(&params).await, Err(Error::Protocol(_))));
    }
    for envelope in [
        r#"{"result":null}"#,
        r#"{"result":false}"#,
        r#"{"result":{}}"#,
        r#"{"result":{"items":[]}}"#,
        r#"{"result":[{"ID":1},{"ID":"01"}]}"#,
        r#"{"result":[{"ID":1,"ID":2}]}"#,
        r#"{"result":[],"next":0}"#,
        r#"{"result":[],"total":1}"#,
        r#"{"result":[{"ID":1}],"total":0}"#,
        r#"{"result":[],"error":"ERROR_CORE"}"#,
    ] {
        respond(
            &s,
            "list",
            json!({}),
            ResponseTemplate::new(200).set_body_raw(envelope, "application/json"),
        )
        .await;
        assert!(matches!(
            api.list(&ListParams::default()).await,
            Err(Error::Protocol(_))
        ));
    }
    respond(
        &s,
        "list",
        json!({}),
        ResponseTemplate::new(400)
            .set_body_json(json!({"error":"","error_description":"private-marker"})),
    )
    .await;
    let err = api.list(&ListParams::default()).await.unwrap_err();
    assert_eq!(err.api().unwrap().code, "");
    assert!(!format!("{err} {err:?}").contains("private-marker"));
}

fn add_body() -> Value {
    json!({"fields":{"FIELD_NAME":"test","USER_TYPE_ID":"string"}})
}

fn update_body() -> Value {
    json!({"id":17,"fields":{"MANDATORY":"N"}})
}

#[tokio::test]
async fn writes_require_a_positive_id_or_a_real_boolean() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    for result in [
        json!(false),
        json!("0"),
        json!(-1),
        json!({"ID":17}),
        json!(null),
    ] {
        ok(&s, "add", add_body(), result).await;
        assert!(matches!(
            api.add(&FieldValues::new("test", "string")).await,
            Err(Error::Protocol(_))
        ));
    }
    for result in [
        json!(null),
        json!(1),
        json!("false"),
        json!({"result":true}),
    ] {
        ok(&s, "update", update_body(), result.clone()).await;
        assert!(matches!(
            api.update(ID, &patch()).await,
            Err(Error::Protocol(_))
        ));
        ok(&s, "delete", keyed(), result).await;
        assert!(matches!(api.delete(ID).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn only_reads_retry_after_ambiguous_gateway_failure() {
    let s = MockServer::start().await;
    let c = client(&s, false);
    let api = c.requisite_userfields();
    for (action, body) in [
        ("add", add_body()),
        ("update", update_body()),
        ("delete", keyed()),
        ("get", keyed()),
        ("list", json!({})),
    ] {
        respond(&s, action, body, ResponseTemplate::new(502)).await;
    }
    ok(&s, "get", keyed(), json!({"ID":17})).await;
    ok(&s, "list", json!({}), json!([])).await;
    api.get(ID).await.unwrap();
    api.list(&ListParams::default()).await.unwrap();
    for err in [
        api.add(&FieldValues::new("test", "string"))
            .await
            .unwrap_err(),
        api.update(ID, &patch()).await.unwrap_err(),
        api.delete(ID).await.unwrap_err(),
    ] {
        let info = err.api().unwrap();
        assert_eq!((info.http_status, info.attempt), (502, 1));
    }
    assert_eq!(s.received_requests().await.unwrap().len(), 7);
}

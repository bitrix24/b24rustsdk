#![cfg(feature = "typed")]

use std::time::Duration;

use bitrix24::typed::crm::items::EntityTypeId;
use bitrix24::typed::templates::{
    FieldsParams, ListParams, Order, Sort, TemplateFields, TemplateFile, Users, YesNo,
};
use bitrix24::{Client, Error, Id, Retry};
use serde_json::{json, Value};
use wiremock::matchers::{body_json, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

const ID: Id = Id(41);
const V1: &str = "/rest/1/test/";
const V3: &str = "/rest/api/1/test/";
const PREFIX: &str = "crm.documentgenerator.template.";
const FILE: &str = "fixture-private.docx";
const CONTENT: &str = "+/8AAQ==";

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

fn route(action: &str) -> String {
    format!("{V1}{PREFIX}{action}.json")
}

async fn reply(server: &MockServer, action: &str, body: Value, envelope: Value) {
    Mock::given(method("POST"))
        .and(path(route(action)))
        .and(body_json(body))
        .respond_with(ResponseTemplate::new(200).set_body_json(envelope))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

async fn raw(server: &MockServer, action: &str, data: &str) {
    Mock::given(method("POST"))
        .and(path(route(action)))
        .respond_with(ResponseTemplate::new(200).set_body_raw(data.to_owned(), "application/json"))
        .up_to_n_times(1)
        .expect(1)
        .mount(server)
        .await;
}

fn redacted(value: &impl std::fmt::Debug) {
    let output = format!("{value:#?}");
    for private in [FILE, CONTENT, "private", "https://"] {
        assert!(!output.contains(private));
    }
}

fn creation() -> TemplateFields {
    TemplateFields {
        active: Some(YesNo::No),
        users: Some(vec!["U42".into()]),
        ..TemplateFields::new(
            "private-name",
            TemplateFile::new(FILE, CONTENT),
            Id(49),
            "ru",
            vec!["2".into()],
        )
    }
}

#[tokio::test]
async fn json_creation_matches_the_inactive_template_example() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    let fields = creation();
    redacted(&fields);
    redacted(fields.file.as_ref().unwrap());
    let body = json!({"fields":{
        "name":"private-name","active":"N","region":"ru","users":["U42"],
        "numeratorId":49,"entityTypeId":["2"],"file":[FILE,CONTENT]
    }});
    reply(&server, "add", body, json!({"result":{"template":{
        "id":"41","name":"private-name","active":"N","region":"ru","code":null,
        "users":{"U42":"U42"},"withStamps":"N","numeratorId":"49","entityTypeId":["2"],
        "isDeleted":"N","sort":"0","moduleId":"crm","download":"https://example.invalid/private",
        "downloadMachine":"https://example.invalid/private-machine","future":CONTENT
    }}})).await;
    let saved = c.templates().add(&fields).await.unwrap();
    redacted(&saved);
    assert_eq!(saved.id, Some(ID));
    assert_eq!(saved.name.as_deref(), Some("private-name"));
    assert_eq!(saved.active, Some(YesNo::No));
    assert_eq!(saved.numerator_id, Some(Id(49)));
    assert_eq!(saved.sort.unwrap().0, 0);
    assert_eq!(saved.code, None);
    assert_eq!(
        saved.download_machine.as_deref(),
        Some("https://example.invalid/private-machine")
    );
    assert!(matches!(saved.users, Some(Users::ByCode(users)) if users["U42"] == "U42"));
    assert!(saved.raw.get().contains(CONTENT));
}

#[tokio::test]
async fn get_preserves_raw_and_update_distinguishes_omission_null_and_zero() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    let templates = c.templates();
    let record =
        r#"{"id":41, "isDeleted":"Y","code":null,"future":"private","unknown":9007199254740993}"#;
    raw(
        &server,
        "get",
        &format!(r#"{{"result":{{"template":{record}}}}}"#),
    )
    .await;
    let t = templates.get(ID).await.unwrap();
    assert_eq!(t.raw.get(), record);
    assert_eq!(t.is_deleted, Some(YesNo::Yes));
    assert!(t.download.is_none() && t.download_machine.is_none());
    redacted(&t);
    let calls = server.received_requests().await.unwrap();
    assert_eq!(calls[0].body, br#"{"id":41}"#);

    let patch = TemplateFields {
        file: Some(TemplateFile::new(FILE, CONTENT)),
        users: Some(vec![]),
        entity_type_id: Some(vec!["2_category_0".into(), "177_1".into()]),
        with_stamps: Some(YesNo::No),
        sort: Some(0),
        timezone: Some(None),
        title_pattern: Some(Some(String::new())),
        ..Default::default()
    };
    let request = json!({"id":41,"fields":{
        "file":[FILE,CONTENT],"users":[],"entityTypeId":["2_category_0","177_1"],
        "withStamps":"N","sort":0,"timezone":null,"titlePattern":""
    }});
    reply(
        &server,
        "update",
        request,
        json!({"result":{"template":{
            "id":"41","withStamps":"N","timezone":null,"sort":0,"entityTypeId":["177_1"]
        }}}),
    )
    .await;
    let saved = templates.update(ID, &patch).await.unwrap();
    assert_eq!(saved.with_stamps, Some(YesNo::No));
    assert_eq!(saved.sort.unwrap().0, 0);
    assert!(saved.name.is_none() && saved.timezone.is_none());

    let patch = TemplateFields {
        name: Some("Revised".into()),
        ..Default::default()
    };
    reply(
        &server,
        "update",
        json!({"id":41,"fields":{"name":"Revised"}}),
        json!({"result":{"template":{"id":41}}}),
    )
    .await;
    assert_eq!(templates.update(ID, &patch).await.unwrap().id, Some(ID));
    reply(&server, "delete", json!({"id":41}), json!({"result":null})).await;
    templates.delete(ID).await.unwrap();
}

#[tokio::test]
async fn list_keeps_keyed_projections_raw_order_and_outer_pagination() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    let mut query = ListParams {
        select: Some(vec!["name".into(), "users".into(), "entityTypeId".into()]),
        order: Order(vec![Sort::desc("sort"), Sort::asc("id")]),
        filter: Some(
            [("=entityTypeId".into(), json!(["2", "2_category_0"]))]
                .into_iter()
                .collect(),
        ),
        start: Some(50),
    };
    let body = json!({"select":["name","users","entityTypeId"],"order":{"sort":"DESC","id":"ASC"},
        "filter":{"=entityTypeId":["2","2_category_0"]},"start":50});
    let page = json!({"result":{"templates":{
        "39":{"name":"private","users":["UA"],"entityTypeId":["2_category_0","vendor\\module\\provider"]},
        "11":{"id":"11","users":[],"name":null}
    }},"total":"123","next":100});
    reply(&server, "list", body, page).await;
    let result = c.templates().list(&query).await.unwrap();
    redacted(&result);
    assert_eq!((result.total, result.next), (Some(123), Some(100)));
    assert_eq!(result.templates.len(), 2);
    let (key, first) = &result.templates[0];
    assert_eq!(*key, Id(39));
    assert!(first.id.is_none());
    assert!(first.raw.get().contains("private"));
    assert_eq!(
        first.entity_type_id.as_ref().unwrap()[1],
        "vendor\\module\\provider"
    );
    assert!(matches!(&first.users, Some(Users::Codes(codes)) if codes == &["UA"]));
    assert_eq!(result.templates[1].1.id, Some(Id(11)));
    query.order.0.push(Sort::desc("id"));
    assert!(matches!(
        c.templates().list(&query).await,
        Err(Error::Params(_))
    ));
    let requests = server.received_requests().await.unwrap();
    assert_eq!(requests.len(), 1);
    assert!(std::str::from_utf8(&requests[0].body)
        .unwrap()
        .contains(r#""order":{"sort":"DESC","id":"ASC"}"#));
}

#[tokio::test]
async fn empty_pages_preserve_zero_and_missing_counts() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    for (envelope, total) in [
        (json!({"result":{"templates":[]},"total":0}), Some(0)),
        (json!({"result":{"templates":{}}}), None),
    ] {
        reply(&server, "list", json!({}), envelope).await;
        let page = c.templates().list(&ListParams::default()).await.unwrap();
        assert!(page.templates.is_empty());
        assert_eq!((page.next, page.total), (None, total));
    }
}

#[tokio::test]
async fn fields_uses_getfields_and_preserves_computed_options() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    let mut params = FieldsParams::new(ID, EntityTypeId::DEAL);
    reply(
        &server,
        "getfields",
        json!({"id":41,"entityTypeId":2}),
        json!({"result":{"templateFields":{}}}),
    )
    .await;
    assert!(c
        .templates()
        .fields(&params)
        .await
        .unwrap()
        .fields
        .is_empty());
    params.entity_id = Some(Id(17));
    params.values = Some(
        [("DocumentNumber".into(), json!("private"))]
            .into_iter()
            .collect(),
    );
    let body =
        json!({"id":41,"entityTypeId":2,"entityId":17,"values":{"DocumentNumber":"private"}});
    let data = json!({"result":{"templateFields":{
        "DocumentNumber":{"title":"Number","value":"private","required":"Y","default":"private","chain":"this.NUMBER"},
        "MY_COMPANY":{"value":[{"value":"17","selected":false}],"group":["Documents","Company"]},
        "private-logo":{"type":"IMAGE","value":null,"extra":"private"}
    }}});
    reply(&server, "getfields", body, data).await;
    let fields = c.templates().fields(&params).await.unwrap();
    redacted(&fields);
    let number = &fields.fields["DocumentNumber"];
    redacted(number);
    assert_eq!(number.required, Some(YesNo::Yes));
    assert_eq!(number.value.as_ref().unwrap(), "private");
    let company = &fields.fields["MY_COMPANY"];
    assert_eq!(company.value.as_ref().unwrap()[0]["selected"], false);
    let logo = &fields.fields["private-logo"];
    assert!(logo.value.is_none() && logo.title.is_none());
    assert!(logo.raw.get().contains("private"));
}

#[tokio::test]
async fn malformed_or_ambiguous_maps_are_not_empty_results() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    let t = c.templates();
    for data in [
        r#"{"result":false}"#,
        r#"{"result":[{}]}"#,
        r#"{"result":{}}"#,
        r#"{"result":{"templates":null}}"#,
        r#"{"result":{"templates":[{"id":41}]}}"#,
        r#"{"result":{"templates":{},"templates":[]}}"#,
        r#"{"result":{"templates":[],"template":{"id":41}}}"#,
        r#"{"result":{"templates":{"41":null}}}"#,
        r#"{"result":{"templates":{"41":[]}}}"#,
        r#"{"result":{"templates":{"private":{"id":41}}}}"#,
        r#"{"result":{"templates":{"0":{"name":"private"}}}}"#,
        r#"{"result":{"templates":{"41":{"id":"0"}}}}"#,
        r#"{"result":{"templates":{"41":{"id":42}}}}"#,
        r#"{"result":{"templates":{"41":{"id":41},"41":{"id":41}}}}"#,
        r#"{"result":{"templates":{"41":{"active":{"Y":null}}}}}"#,
    ] {
        raw(&server, "list", data).await;
        let err = t.list(&ListParams::default()).await.unwrap_err();
        assert!(matches!(err, Error::Protocol(_)));
        redacted(&err);
    }

    for data in [
        r#"{"result":{"fields":{}}}"#,
        r#"{"result":{"templateFields":null}}"#,
        r#"{"result":{"templateFields":{},"templates":[]}}"#,
        r#"{"result":{"templateFields":[]}}"#,
        r#"{"result":{"templateFields":{"X":false}}}"#,
        r#"{"result":{"templateFields":{"X":{},"X":{}}}}"#,
        r#"{"result":{"templateFields":{"X":{"required":false}}}}"#,
    ] {
        raw(&server, "getfields", data).await;
        let params = FieldsParams::new(ID, EntityTypeId::DEAL);
        assert!(matches!(t.fields(&params).await, Err(Error::Protocol(_))));
    }
}

#[tokio::test]
async fn single_template_requires_a_positive_matching_unambiguous_id() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    let t = c.templates();
    for data in [
        r#"{}"#,
        r#"{"result":null}"#,
        r#"{"result":false}"#,
        r#"{"result":[{"id":41}]}"#,
        r#"{"result":{"id":41}}"#,
        r#"{"result":{"template":[]}}"#,
        r#"{"result":{"template":null}}"#,
        r#"{"result":{"template":{"name":"private"}}}"#,
        r#"{"result":{"template":{"id":null}}}"#,
        r#"{"result":{"template":{"id":0}}}"#,
        r#"{"result":{"template":{"id":"0"}}}"#,
        r#"{"result":{"template":{"id":"private"}}}"#,
        r#"{"result":{"template":{"id":41,"id":42}}}"#,
        r#"{"result":{"template":{"id":41},"template":{"id":42}}}"#,
        r#"{"result":{"id":42,"template":{"id":41}}}"#,
        r#"{"result":{"template":{"id":41},"templates":[]}}"#,
        r#"{"result":{"template":{"id":41}},"error":"QUERY_LIMIT_EXCEEDED"}"#,
    ] {
        raw(&server, "add", data).await;
        let err = t.add(&creation()).await.unwrap_err();
        assert!(matches!(err, Error::Protocol(_)));
        redacted(&err);
    }
    raw(&server, "get", r#"{"result":{"template":{"id":42}}}"#).await;
    assert!(matches!(t.get(ID).await, Err(Error::Protocol(_))));
    raw(&server, "update", r#"{"result":{"template":{"id":42}}}"#).await;
    assert!(matches!(
        t.update(ID, &creation()).await,
        Err(Error::Protocol(_))
    ));
}

#[tokio::test]
async fn delete_requires_explicit_null_and_preserves_rest_errors() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    for envelope in [
        json!({}),
        json!({"result":false}),
        json!({"result":true}),
        json!({"result":0}),
        json!({"result":[]}),
        json!({"result":{}}),
        json!({"result":""}),
    ] {
        reply(&server, "delete", json!({"id":41}), envelope).await;
        assert!(matches!(
            c.templates().delete(ID).await,
            Err(Error::Protocol(_))
        ));
    }
    reply(
        &server,
        "delete",
        json!({"id":41}),
        json!({"error":"0","error_description":"private"}),
    )
    .await;
    let err = c.templates().delete(ID).await.unwrap_err();
    assert!(err.is_code("0"));
    redacted(&err);
}

#[tokio::test]
async fn invalid_inputs_do_not_send_requests() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    let t = c.templates();
    let mut missing = creation();
    missing.file = None;
    for fields in [
        TemplateFields::default(),
        missing,
        TemplateFields {
            file: Some(TemplateFile::new("", CONTENT)),
            ..creation()
        },
        TemplateFields {
            file: Some(TemplateFile::new(FILE, "")),
            ..creation()
        },
        TemplateFields {
            numerator_id: Some(Id(0)),
            ..creation()
        },
        TemplateFields {
            entity_type_id: Some(vec![]),
            ..creation()
        },
        TemplateFields {
            name: Some(" ".into()),
            ..creation()
        },
        TemplateFields {
            region: None,
            ..creation()
        },
    ] {
        assert!(matches!(t.add(&fields).await, Err(Error::Params(_))));
    }
    assert!(matches!(t.get(Id(0)).await, Err(Error::Params(_))));
    assert!(matches!(t.delete(Id(0)).await, Err(Error::Params(_))));
    assert!(matches!(
        t.update(Id(0), &creation()).await,
        Err(Error::Params(_))
    ));
    let fields = FieldsParams::new(ID, EntityTypeId::new(0));
    assert!(matches!(t.fields(&fields).await, Err(Error::Params(_))));
    assert!(server.received_requests().await.unwrap().is_empty());
}

const CALLS: [(&str, u32); 6] = [
    ("get", 2),
    ("list", 2),
    ("getfields", 2),
    ("add", 1),
    ("update", 1),
    ("delete", 1),
];

async fn failures(c: &Client) -> [Error; 6] {
    let t = c.templates();
    let input = creation();
    [
        t.get(ID).await.unwrap_err(),
        t.list(&ListParams::default()).await.unwrap_err(),
        t.fields(&FieldsParams::new(ID, EntityTypeId::DEAL))
            .await
            .unwrap_err(),
        t.add(&input).await.unwrap_err(),
        t.update(ID, &input).await.unwrap_err(),
        t.delete(ID).await.unwrap_err(),
    ]
}

#[tokio::test]
async fn all_methods_reject_v3_before_http_and_validation() {
    let server = MockServer::start().await;
    let c = client(&server, V3);
    for ((action, _), err) in CALLS.into_iter().zip(failures(&c).await) {
        assert!(matches!(err, Error::V3Unsupported(m) if m == format!("{PREFIX}{action}")));
    }
    assert!(matches!(
        c.templates().add(&TemplateFields::default()).await,
        Err(Error::V3Unsupported(_))
    ));
    #[cfg(feature = "multipart")]
    {
        assert!(matches!(
            c.templates().add_multipart(bitrix24::Upload::new()).await,
            Err(Error::V3Unsupported("crm.documentgenerator.template.add"))
        ));
        assert!(matches!(
            c.templates()
                .update_multipart(Id(0), bitrix24::Upload::new())
                .await,
            Err(Error::V3Unsupported(
                "crm.documentgenerator.template.update"
            ))
        ));
    }
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn only_reads_retry_on_bare_502() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    for (action, attempts) in CALLS {
        Mock::given(method("POST"))
            .and(path(route(action)))
            .respond_with(ResponseTemplate::new(502))
            .expect(u64::from(attempts))
            .mount(&server)
            .await;
    }
    for ((action, attempts), err) in CALLS.into_iter().zip(failures(&c).await) {
        let api = err.api().unwrap();
        assert_eq!(api.method, format!("{PREFIX}{action}"));
        assert_eq!((api.http_status, api.attempt), (502, attempts));
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 9);
}

#[cfg(feature = "multipart")]
fn upload() -> bitrix24::Upload {
    bitrix24::Upload::new()
        .field("fields[name]", "private-name")
        .field("fields[active]", "N")
        .field("fields[region]", "ru")
        .field("fields[numeratorId]", "49")
        .field("fields[users][0]", "U42")
        .field("fields[entityTypeId][0]", "2")
        .base64_file("fields[file]", FILE, vec![251, 255, 0, 1])
}

#[cfg(feature = "multipart")]
#[tokio::test]
async fn multipart_reuses_upload_and_checks_the_saved_id() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    let t = c.templates();
    raw(&server, "add", r#"{"result":{"template":{"id":"41"}}}"#).await;
    assert_eq!(t.add_multipart(upload()).await.unwrap().id, Some(ID));
    raw(&server, "update", r#"{"result":{"template":{"id":41}}}"#).await;
    assert_eq!(t.update_multipart(ID, upload()).await.unwrap().id, Some(ID));
    let calls = server.received_requests().await.unwrap();
    assert_eq!(calls.len(), 2);
    for (idx, call) in calls.iter().enumerate() {
        let body = std::str::from_utf8(&call.body).unwrap();
        assert!(body.contains("name=\"fields[file][0]\"\r\n\r\nfixture-private.docx\r\n"));
        assert!(body.contains("name=\"fields[file][1]\"\r\n\r\n+/8AAQ==\r\n"));
        assert!(body.contains("name=\"fields[users][0]\"\r\n\r\nU42\r\n"));
        assert!(!body.contains("filename="));
        assert_eq!(body.matches("name=\"id\"").count(), idx);
        assert_eq!(body.contains("name=\"id\"\r\n\r\n41\r\n"), idx == 1);
    }
    raw(&server, "update", r#"{"result":{"template":{"id":42}}}"#).await;
    assert!(matches!(
        t.update_multipart(ID, upload()).await,
        Err(Error::Protocol(_))
    ));
}

#[cfg(feature = "multipart")]
#[tokio::test]
async fn multipart_writes_never_fall_back_to_json_on_502() {
    let server = MockServer::start().await;
    let c = client(&server, V1);
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(502))
        .expect(2)
        .mount(&server)
        .await;
    let t = c.templates();
    for err in [
        t.add_multipart(upload()).await.unwrap_err(),
        t.update_multipart(ID, upload()).await.unwrap_err(),
    ] {
        let api = err.api().unwrap();
        assert_eq!((api.http_status, api.attempt), (502, 1));
    }
}

#[cfg(feature = "multipart")]
#[tokio::test]
async fn typed_forms_reject_other_root_fields_and_binary_parts_before_http() {
    use bitrix24::Upload;
    let server = MockServer::start().await;
    let client = client(&server, V1);
    let templates = client.templates();
    for form in [
        upload().field("id", "42"),
        upload().field("ID", "42"),
        upload().field("id[0]", "42"),
        upload().base64_file("id", FILE, vec![1]),
        Upload::new()
            .field("fields[name]", "valid")
            .file("fields[file]", FILE, vec![1]),
    ] {
        assert!(matches!(
            templates.update_multipart(ID, form).await,
            Err(Error::Params(_))
        ));
    }
    assert!(matches!(
        templates.add_multipart(upload().field("id", "42")).await,
        Err(Error::Params(_))
    ));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn bytes_are_encoded_into_the_json_pair_and_restore_exactly() {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let server = MockServer::start().await;
    let c = client(&server, V1);
    // A ZIP local header followed by every byte value, as in a real DOCX.
    let docx: Vec<u8> = b"PK\x03\x04".iter().copied().chain(0..=255).collect();
    let encoded = STANDARD.encode(&docx);
    let file = TemplateFile::from_bytes(FILE, &docx).unwrap();
    redacted(&file);
    let fields = TemplateFields::new("private-name", file.clone(), Id(49), "ru", vec!["2".into()]);
    reply(
        &server,
        "add",
        json!({"fields":{"name":"private-name","region":"ru","numeratorId":49,
            "entityTypeId":["2"],"file":[FILE,encoded]}}),
        json!({"result":{"template":{"id":41}}}),
    )
    .await;
    reply(
        &server,
        "update",
        json!({"id":41,"fields":{"file":[FILE,encoded]}}),
        json!({"result":{"template":{"id":41}}}),
    )
    .await;
    c.templates().add(&fields).await.unwrap();
    let patch = TemplateFields {
        file: Some(file),
        ..Default::default()
    };
    c.templates().update(ID, &patch).await.unwrap();
    for call in server.received_requests().await.unwrap() {
        let body: Value = serde_json::from_slice(&call.body).unwrap();
        let pair = &body["fields"]["file"];
        assert_eq!(pair[0], FILE);
        assert_eq!(STANDARD.decode(pair[1].as_str().unwrap()).unwrap(), docx);
    }
}

#[test]
fn bytes_respect_the_default_upload_limit() {
    const LIMIT: usize = 16 * 1024 * 1024;
    // 12 MiB of bytes encodes to exactly 16 MiB, so even the name "a" is one byte over.
    let full = vec![0; LIMIT / 4 * 3];
    assert!(matches!(
        TemplateFile::from_bytes("a", &full),
        Err(Error::Params(_))
    ));
    // Base64 grows in steps of 4, so a 4-byte name lands exactly on the limit.
    let short = vec![0; LIMIT / 4 * 3 - 3];
    assert!(TemplateFile::from_bytes("a.dx", &short).is_ok());
    assert!(matches!(
        TemplateFile::from_bytes("a.doc", &short),
        Err(Error::Params(_))
    ));
}

// The constructor fails, so no request body can be built from these inputs.
#[test]
fn invalid_bytes_or_names_are_rejected_before_http() {
    for (name, bytes) in [
        (FILE, &[][..]),
        ("", &[1][..]),
        ("bad\nname.docx", &[1][..]),
        ("tab\tname.docx", &[1][..]),
        ("nul\0.docx", &[1][..]),
    ] {
        assert!(matches!(
            TemplateFile::from_bytes(name, bytes),
            Err(Error::Params(_))
        ));
    }
    assert!(TemplateFile::from_bytes("договор.docx", &[1]).is_ok());
}

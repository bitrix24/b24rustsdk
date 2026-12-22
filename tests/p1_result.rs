use bitrix24::{
    is_empty,
    lookup::{
        self, keys, kind, path, path_fold, path_ignore_ascii_case, Kind, LookupError,
        Segment::{Index, Key},
    },
    unwrap_key, Client, Error,
};
use serde_json::value::RawValue;
use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};

fn raw(text: &str) -> &RawValue {
    serde_json::from_str(text).unwrap()
}

#[test]
fn kinds_distinguish_null_false_zero_and_empty_collections() {
    for (text, expected, empty) in [
        ("null", Kind::Null, true),
        ("false", Kind::Bool, true),
        ("true", Kind::Bool, false),
        ("0", Kind::Number, false),
        (" -0.0e+03 ", Kind::Number, false),
        (r#""0""#, Kind::String, false),
        (r#""""#, Kind::String, true),
        ("[]", Kind::Array, true),
        ("{}", Kind::Object, true),
    ] {
        let value = raw(text);
        assert_eq!(kind(value), expected);
        assert_eq!(is_empty(value), empty);
        assert!(std::ptr::eq(path(value, &[]).unwrap().unwrap(), value));
        assert!(std::ptr::eq(path_fold(value, &[]).unwrap().unwrap(), value));
    }
}

#[test]
fn keys_are_sorted_decoded_and_distinguish_empty_objects() {
    let object = raw(r#"{"z":false,"a":null,"\u0041":1,"":2,"a_":3}"#);
    assert_eq!(keys(object).unwrap().unwrap(), ["", "A", "a", "a_", "z"]);
    assert_eq!(keys(raw("{}")).unwrap(), Some(vec![]));
    for other in ["null", "false", "0", r#""text""#, "[1]"] {
        assert_eq!(keys(raw(other)).unwrap(), None);
    }
}

#[test]
fn mixed_paths_borrow_the_original_tokens_including_huge_numbers() {
    let text = r#"{"a.b":[1e999,{"0":[ 1234567890123456789012345678901234567890, -1.23000E+047, { "s" : "\u0041" } ]},false]}"#;
    let root = raw(text);
    for (index, token, expected) in [
        (0, "1234567890123456789012345678901234567890", Kind::Number),
        (1, "-1.23000E+047", Kind::Number),
        (2, r#"{ "s" : "\u0041" }"#, Kind::Object),
    ] {
        let value = path(root, &[Key("a.b"), Index(1), Key("0"), Index(index)])
            .unwrap()
            .unwrap();
        assert_eq!(kind(value), expected);
        assert_eq!(value.get(), token);
        assert_eq!(
            value.get().as_ptr(),
            text[text.find(token).unwrap()..].as_ptr()
        );
    }
    let nested = path(root, &[Key("a.b"), Index(1), Key("0"), Index(2), Key("s")])
        .unwrap()
        .unwrap();
    assert_eq!(nested.get(), r#""\u0041""#);
    assert_eq!(root.get(), text);
}

#[test]
fn missing_keys_wrong_shapes_and_bad_indices_are_not_json_null() {
    let root = raw(r#"[{"":null,"0":false,"a/b":[0]}]"#);
    let null = path(root, &[Index(0), Key("")]).unwrap().unwrap();
    assert_eq!(kind(null), Kind::Null);
    assert_eq!(
        path(root, &[Index(0), Key("0")]).unwrap().unwrap().get(),
        "false"
    );
    assert_eq!(
        path(root, &[Index(0), Key("a/b"), Index(0)])
            .unwrap()
            .unwrap()
            .get(),
        "0"
    );
    for steps in [
        vec![Key("0")],
        vec![Index(1)],
        vec![Index(usize::MAX)],
        vec![Index(0), Index(0)],
        vec![Index(0), Key("missing")],
        vec![Index(0), Key(""), Key("anything")],
        vec![Index(0), Key("0"), Index(0)],
    ] {
        assert!(path(root, &steps).unwrap().is_none());
        assert!(path_fold(root, &steps).unwrap().is_none());
    }
}

#[test]
fn case_only_and_go_style_folding_are_opt_in_at_every_level() {
    let root = raw(r#"{"Task":[{"ufTaskWebdavFiles":42,"A-B2":"x","Имя":true}]}"#);
    let same_case = [Key("Task"), Index(0), Key("ufTaskWebdavFiles")];
    assert_eq!(path(root, &same_case).unwrap().unwrap().get(), "42");
    let case = [Key("TASK"), Index(0), Key("UFTASKWEBDAVFILES")];
    assert!(path(root, &case).unwrap().is_none());
    assert_eq!(
        path_ignore_ascii_case(root, &case).unwrap().unwrap().get(),
        "42"
    );
    let folded = [Key("t_ASK"), Index(0), Key("UF_TASK_WEBDAV_FILES")];
    assert!(path_ignore_ascii_case(root, &folded).unwrap().is_none());
    assert_eq!(path_fold(root, &folded).unwrap().unwrap().get(), "42");
    for key in ["AB2", "a-b", "ИМЯ"] {
        assert!(path_fold(root, &[Key("task"), Index(0), Key(key)])
            .unwrap()
            .is_none());
    }
}

#[test]
fn exact_spelling_wins_even_when_a_fallback_would_be_ambiguous() {
    for text in [
        r#"{"ID":null,"id":2,"i_d":3}"#,
        r#"{"i_d":3,"id":2,"ID":null}"#,
    ] {
        let root = raw(text);
        assert_eq!(
            path_fold(root, &[Key("ID")]).unwrap().unwrap().get(),
            "null"
        );
        assert_eq!(
            path_ignore_ascii_case(root, &[Key("id")])
                .unwrap()
                .unwrap()
                .get(),
            "2"
        );
        assert!(path(root, &[Key("Id")]).unwrap().is_none());
        assert_eq!(
            path_ignore_ascii_case(root, &[Key("Id")]).unwrap_err(),
            LookupError::AmbiguousKey
        );
        assert_eq!(
            path_fold(root, &[Key("I_D")]).unwrap_err(),
            LookupError::AmbiguousKey
        );
    }
    let nested = raw(r#"{"items":[{"foo_bar":1,"FooBar":1}]}"#);
    assert_eq!(
        path_fold(nested, &[Key("ITEMS"), Index(0), Key("FOOBAR")]).unwrap_err(),
        LookupError::AmbiguousKey
    );
}

#[test]
fn any_duplicate_in_a_traversed_object_is_an_error_even_after_unescaping() {
    let root = raw(r#"{"safe":7,"nested":{"id":1,"\u0069d":2,"other":false}}"#);
    assert_eq!(keys(root).unwrap().unwrap(), ["nested", "safe"]);
    assert_eq!(path(root, &[Key("safe")]).unwrap().unwrap().get(), "7");
    let leaf = path(root, &[Key("nested")]).unwrap().unwrap();
    assert_eq!(keys(leaf).unwrap_err(), LookupError::DuplicateKey);
    for key in ["id", "other", "missing"] {
        assert_eq!(
            path(root, &[Key("nested"), Key(key)]).unwrap_err(),
            LookupError::DuplicateKey
        );
        assert_eq!(
            path_ignore_ascii_case(leaf, &[Key(key)]).unwrap_err(),
            LookupError::DuplicateKey
        );
        assert_eq!(
            path_fold(leaf, &[Key(key)]).unwrap_err(),
            LookupError::DuplicateKey
        );
    }
    // The existing single-key helper intentionally retains its old behavior.
    assert_eq!(unwrap_key(leaf, "id").unwrap().get(), "2");
    assert!(unwrap_key(leaf, "ID").is_none());
}

#[test]
fn an_undecodable_key_is_not_a_missing_key() {
    // Raw JSON can preserve an unpaired UTF-16 surrogate that String rejects.
    let value = raw(r#"{"\uD800":1}"#);
    assert_eq!(keys(value).unwrap_err(), LookupError::InvalidContainer);
    assert_eq!(
        path(value, &[Key("other")]).unwrap_err(),
        LookupError::InvalidContainer
    );
}

#[test]
fn errors_do_not_include_keys_or_values_and_convert_to_sdk_errors() {
    let value = raw(r#"{"PRIVATE_KEY":"hidden","PRIVATE_KEY":"hidden"}"#);
    let error = keys(value).unwrap_err();
    let sdk: Error = error.into();
    assert!(matches!(sdk, Error::Protocol(_)));
    let message = format!("{error:?} {error} {sdk:?} {sdk}");
    assert!(!message.contains("PRIVATE_KEY") && !message.contains("hidden"));
}

#[tokio::test]
async fn call_result_exposes_the_same_borrowed_view_without_changing_decode() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(
            r#"{"result":{"items":[{"userId":9007199254740993,"value":null}]},"next":2,"total":4}"#,
            "application/json",
        ))
        .expect(1)
        .mount(&server)
        .await;
    let client = Client::builder(format!("{}/rest/1/test/", server.uri()))
        .allow_http_loopback()
        .http_builder(reqwest::Client::builder().no_proxy())
        .build()
        .unwrap();
    let result = client.call("user.get", &()).await.unwrap();
    assert_eq!(result.kind(), Kind::Object);
    assert_eq!(result.keys().unwrap().unwrap(), ["items"]);
    let item = result.path(&[Key("items"), Index(0)]).unwrap().unwrap();
    assert_eq!(lookup::keys(item).unwrap().unwrap(), ["userId", "value"]);
    let id = result
        .path_fold(&[Key("ITEMS"), Index(0), Key("USER_ID")])
        .unwrap()
        .unwrap();
    assert_eq!(id.get(), "9007199254740993");
    let value = result
        .path_ignore_ascii_case(&[Key("ITEMS"), Index(0), Key("VALUE")])
        .unwrap()
        .unwrap();
    assert_eq!(kind(value), Kind::Null);
    let decoded: serde_json::Value = result.decode().unwrap();
    assert_eq!(
        decoded["items"][0]["userId"].as_u64(),
        Some(9007199254740993)
    );
    assert_eq!((result.next, result.total), (Some(2), Some(4)));
}

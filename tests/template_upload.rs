//! REST v1 template endpoints read the name and base64 from ordinary form fields.
#![cfg(feature = "multipart")]

use bitrix24::{Client, Error, Retry, Upload};
use serde_json::json;
use std::time::Duration;
use wiremock::{matchers::method, Mock, MockServer, ResponseTemplate};

const ADD: &str = "crm.documentgenerator.template.add";
const KEY: &str = "fields[file]";
const FILE: &str = "a.docx";

fn local(server: &MockServer) -> Client {
    Client::builder(format!("{}/rest/1/test", server.uri()))
        .allow_http_loopback()
        .retry(Retry {
            base_delay: Duration::ZERO,
            ..Default::default()
        })
        .build()
        .unwrap()
}
fn form() -> Upload {
    Upload::new()
        .field("fields[active]", "N")
        .base64_file(KEY, FILE, vec![251, 255, 0, 1])
}

#[tokio::test]
async fn pair_is_text_and_survives_replay_after_a_limiter_refusal() {
    let s = MockServer::start().await;
    for (status, value) in [
        (503, json!({"error":"QUERY_LIMIT_EXCEEDED"})),
        (200, json!({"result":{"template":{"id":5}}})),
    ] {
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(status).set_body_json(value))
            .up_to_n_times(1)
            .mount(&s)
            .await;
    }
    local(&s)
        .call_multipart(ADD, form().limit(15))
        .await
        .unwrap();
    let calls = s.received_requests().await.unwrap();
    assert_eq!(calls.len(), 2);
    for r in calls {
        let body = String::from_utf8(r.body).unwrap();
        assert!(body.contains("name=\"fields[active]\"\r\n\r\nN\r\n"));
        assert!(body.contains("name=\"fields[file][0]\"\r\n\r\na.docx\r\n"));
        assert!(body.contains("name=\"fields[file][1]\"\r\n\r\n+/8AAQ==\r\n"));
        assert!(!body.contains("filename="));
    }
}

#[tokio::test]
async fn validate_encoded_size_and_filename_before_http() {
    let s = MockServer::start().await;
    let client = local(&s);
    for bad in [
        form().limit(14),
        Upload::new().base64_file(KEY, "", vec![1]),
        Upload::new().base64_file(KEY, FILE, vec![]),
        Upload::new().base64_file("auth", FILE, vec![1]),
    ] {
        assert!(matches!(
            client.call_multipart(ADD, bad).await,
            Err(Error::Params(_))
        ));
    }
    assert!(s.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn failed_template_creation_never_falls_back_to_a_second_write() {
    let s = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(502))
        .expect(1)
        .mount(&s)
        .await;
    assert!(local(&s).call_multipart(ADD, form()).await.is_err());
}

async fn wait_for_php(
    timeout: Duration,
    mut ready: impl FnMut() -> bool,
) -> Result<(), tokio::time::error::Elapsed> {
    tokio::time::timeout(timeout, async {
        while !ready() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
}

#[tokio::test]
async fn php_startup_timeout_never_counts_as_ready() {
    assert!(wait_for_php(Duration::from_millis(50), || false)
        .await
        .is_err());
}

/// Run after generating the synthetic DOCX. Never contacts a portal.
#[tokio::test]
#[ignore = "requires PHP CLI and examples/acceptance/fixture.py"]
async fn php_distinguishes_file_uploads_from_post_fields() {
    use std::{
        net::TcpListener,
        process::{Child, Command, Stdio},
    };
    struct Server(Child);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
    let bytes = std::fs::read("target/b24-sdk-fixture.docx").unwrap();
    let addr = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let mut server = Server(
        Command::new("php")
            .current_dir("tests/php")
            .args(["-S", &addr.to_string(), "upload.php"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let startup_timeout = Duration::from_secs(30);
    wait_for_php(startup_timeout, || {
        if let Some(status) = server.0.try_wait().expect("check PHP process status") {
            panic!("PHP server at {addr} exited before startup completed ({status})");
        }
        std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(100)).is_ok()
    })
    .await
    .unwrap_or_else(|_| panic!("PHP server at {addr} was not ready within {startup_timeout:?}"));
    let c = Client::builder(format!("http://{addr}/rest/1/test/"))
        .allow_http_loopback()
        .build()
        .unwrap();
    // The portal answers HTTP 400 to this binary part, so the SDK refuses it.
    assert!(matches!(
        c.call_multipart(ADD, Upload::new().file(KEY, FILE, bytes.clone()))
            .await,
        Err(Error::Params(_))
    ));
    for (method, form, expected) in [
        (
            "disk.folder.uploadfile",
            Upload::new().file(KEY, FILE, bytes.clone()),
            json!({"binary":true,"pair":false,"content":false}),
        ),
        (
            ADD,
            Upload::new().base64_file(KEY, FILE, bytes.clone()),
            json!({"binary":false,"pair":true,"content":true}),
        ),
        (
            "crm.documentgenerator.template.update",
            Upload::new()
                .field("id", "17")
                .base64_file(KEY, FILE, bytes),
            json!({"binary":false,"pair":true,"content":true}),
        ),
    ] {
        let result = c.call_multipart(method, form).await.unwrap();
        assert_eq!(result.decode::<serde_json::Value>().unwrap(), expected);
    }
}

#[tokio::test]
async fn conflicting_pair_keys_are_rejected_before_upload() {
    let s = MockServer::start().await;
    let c = local(&s);
    for upload in [
        form().base64_file(KEY, "other.docx", vec![1]),
        form().field("fields[file][0]", "other.docx"),
        form().field("fields[file][1]", "AA=="),
        form().field(KEY, "other"),
        form().file(KEY, FILE, vec![1]),
        form().field("fields", "scalar"),
    ] {
        assert!(matches!(
            c.call_multipart(ADD, upload).await,
            Err(Error::Params(_))
        ));
    }
    assert!(s.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn binary_parts_are_refused_only_for_template_writes() {
    let s = MockServer::start().await;
    Mock::given(method("POST"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result":true})))
        .mount(&s)
        .await;
    let c = local(&s);
    for template in [
        ADD,
        "crm.documentgenerator.template.update",
        "CRM.DocumentGenerator.Template.Add",
    ] {
        let err = c
            .call_multipart(template, Upload::new().file(KEY, FILE, vec![1]))
            .await
            .unwrap_err();
        assert!(matches!(&err, Error::Params(m) if m.contains("base64_file")));
    }
    assert!(s.received_requests().await.unwrap().is_empty());
    c.call_multipart(
        "disk.folder.uploadfile",
        Upload::new()
            .field("id", "3")
            .file("file", FILE, vec![0, 255]),
    )
    .await
    .unwrap();
    let body = &s.received_requests().await.unwrap()[0].body;
    let marker = b"name=\"file\"; filename=\"a.docx\"";
    assert!(body.windows(marker.len()).any(|w| w == marker));
}

use bitrix24::{Id, Multifield};
use serde_json::json;

#[test]
fn add_omits_id_and_only_sends_a_nonempty_subtype() {
    let phone = Multifield::add("+1 555 0100", "WORK");
    let email = Multifield::add("dev@example.test", "");
    assert_eq!(
        json!(phone),
        json!({"VALUE": "+1 555 0100", "VALUE_TYPE": "WORK"})
    );
    assert_eq!(json!(email), json!({"VALUE": "dev@example.test"}));
}

#[test]
fn changes_address_only_the_selected_rows() {
    let rows = [
        Multifield::set(Id(42), "+1 555 0101"),
        Multifield::delete(Id(43)),
    ];
    let request = json!({"id": 11, "fields": {"PHONE": rows}});
    assert_eq!(
        request,
        json!({
            "id": 11,
            "fields": {"PHONE": [
                {"ID": 42, "VALUE": "+1 555 0101"},
                {"ID": 43, "DELETE": "Y"}
            ]}
        })
    );
}

#[tokio::test]
async fn contact_updates_send_only_the_row_being_edited_or_deleted() {
    use bitrix24::Client;
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    let server = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/mock/", server.uri()))
        .allow_http_loopback()
        .build()
        .unwrap();
    let phones = json!([{"ID": 42, "VALUE": "old"}, {"ID": 43, "VALUE": "keep"}]);
    let target: Id = serde_json::from_value(phones[0]["ID"].clone()).unwrap();
    for (change, expected) in [
        (
            Multifield::set(target, "new"),
            json!({"ID": 42, "VALUE": "new"}),
        ),
        (Multifield::delete(target), json!({"ID": 42, "DELETE": "Y"})),
    ] {
        Mock::given(method("POST"))
            .and(path("/rest/1/mock/crm.contact.update.json"))
            .and(body_json(
                json!({"id": 11, "fields": {"PHONE": [expected]}}),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"result": true})))
            .expect(1)
            .mount(&server)
            .await;

        let params = json!({"id": 11, "fields": {"PHONE": [change]}});
        let updated: bool = client
            .call_json("crm.contact.update", &params)
            .await
            .unwrap();
        assert!(updated);
    }
}

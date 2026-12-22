use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};
use wiremock::matchers::method;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

#[test]
fn only_test_v1_webhooks() {
    for host in ["bitrix24.team", "BITRIX24.team.", "sub.bitrix24.team"] {
        assert!(test_host(&format!("https://{host}/rest/1/test/")).is_none());
    }
    assert!(test_host("https://example.org/rest/api/1/test/").is_none());
    assert!(test_host("http://example.org/rest/1/test/").is_none());
    assert!(test_host("https://example.org/rest/1/test/").is_some());
}

#[derive(Clone, Copy, PartialEq)]
enum Scenario {
    Complete,
    Halt,
    Residue,
    BadMetadata,
}

async fn simulate(scenario: Scenario) -> Report {
    let partial = matches!(scenario, Scenario::Halt | Scenario::BadMetadata);
    let residue = scenario == Scenario::Residue;
    let portal = MockServer::start().await;
    let client = Client::builder(format!("{}/rest/1/test/", portal.uri()))
        .allow_http_loopback()
        .build()
        .unwrap();
    let reads = AtomicUsize::new(0);
    let updates = AtomicUsize::new(0);
    Mock::given(method("POST")).respond_with(move |req:&Request| {
        let body:Value=req.body_json().unwrap();
        let ok=|data: Value| ResponseTemplate::new(200).set_body_json(json!({"result":data}));
        match req.url.path().rsplit('/').next().unwrap() {
            "user.current.json"=>ok(json!({"ID":"2"})),
            "tasks.task.list.json"=>ok(json!({"tasks":[{"id":"3"}]})),
            "no.such.method.json"=>ResponseTemplate::new(400).set_body_json(json!({"error":"ERROR_METHOD_NOT_FOUND"})),
            "crm.deal.get.json"=>ResponseTemplate::new(400).set_body_json(json!({"error":"NOT_FOUND","error_description":"missing"})),
            "batch.json" if body["cmd"].get("contact").is_some()=>{
                if scenario == Scenario::BadMetadata {
                    return ok(json!({"result":{"contact":7,"deal":8,"get_contact":{},"get_deal":{}},
                        "result_next":{"deal":"bad"}}));
                }
                if partial {return ok(json!({"result":{"contact":"7"},"result_error":{"deal":{"error":"DENIED"}}}));}
                ok(json!({"result":{
                    "contact":7,"deal":8,
                    "get_contact":{"PHONE":[{"VALUE":"+7 900 000-00-01"}],"OPENED":"Y","NAME":"[draft] Ann & Co","COMMENTS":"50% a=b&amp;c"},
                    "get_deal":{"CONTACT_ID":7,"OPPORTUNITY":"1234567.89"}
                }}))
            }
            "batch.json"=>{
                let mut results=json!({});
                for (id,cmd) in body["cmd"].as_object().unwrap() {
                    results[id]=if cmd.as_str().unwrap().starts_with("crm.deal.add?"){
                        json!(8+id.trim_start_matches("cmd").parse::<usize>().unwrap())
                    }else{json!(true)};
                }
                ok(json!({"result":results}))
            }
            "crm.contact.update.json"=>{
                let values=&body["fields"]["EMAIL"];
                match updates.fetch_add(1,Ordering::SeqCst){
                    0=>assert_eq!(values.as_array().unwrap().len(),2),
                    1=>assert_eq!(values,&json!([{"ID":2,"VALUE":"b24-rs-edited@example.invalid"}])),
                    2=>assert_eq!(values,&json!([{"ID":2,"DELETE":"Y"}])),
                    _=>panic!("extra update"),
                }
                ok(json!(true))
            }
            "crm.contact.get.json"=>{
                let mut rows=vec![json!({"ID":"3","VALUE":"b24-rs-second@example.invalid"})];
                match updates.load(Ordering::SeqCst){
                    1=>rows.push(json!({"ID":"2","VALUE":"b24-rs-first@example.invalid"})),
                    2=>rows.push(json!({"ID":"2","VALUE":"b24-rs-edited@example.invalid"})),
                    _=>(),
                }
                ok(json!({"EMAIL":rows}))
            }
            "crm.deal.list.json" if body["start"] == -1 =>{
                let asc=body["order"]["ID"]=="ASC";
                let prev=body["filter"][if asc {">ID"}else{"<ID"}].as_u64();
                let mut ids:Vec<u64>=(8..69).collect();
                if !asc {ids.reverse();}
                let rows=ids.into_iter().filter(|id|prev.is_none_or(|p|if asc {*id>p}else{*id<p})).take(50).map(|id|json!({"ID":id})).collect::<Vec<_>>();
                ok(json!(rows))
            }
            "crm.deal.list.json" if !partial && reads.fetch_add(1,Ordering::SeqCst)<2=>{
                let start=body["start"].as_u64().unwrap_or(0);
                let rows:Vec<_>=(8+start..69).take(50).map(|id|json!({"ID":id.to_string()})).collect();
                let mut page=json!({"result":rows,"total":61});
                if start==0 {page["next"]=json!(50);}
                ResponseTemplate::new(200).set_body_json(page)
            }
            "crm.contact.list.json" if residue=>ok(json!([{"ID":"7"}])),
            "crm.deal.list.json"|"crm.contact.list.json"=>ok(json!([])),
            _=>ResponseTemplate::new(404)
        }
    }).mount(&portal).await;
    let report = run(&client).await;
    let mut deleted = Vec::new();
    let mut batches = Vec::new();
    for request in portal.received_requests().await.unwrap() {
        let body: Value = request.body_json().unwrap();
        if let Some(commands) = body["cmd"].as_object() {
            batches.push(commands.len());
            for cmd in commands.values() {
                let cmd = cmd.as_str().unwrap();
                if cmd.contains(".delete?") {
                    deleted.push(cmd.to_owned());
                }
            }
        }
    }
    let mut expected = vec!["crm.contact.delete?id=7".to_owned()];
    if scenario == Scenario::BadMetadata {
        assert_eq!(batches, [4, 2]);
        expected.push("crm.deal.delete?id=8".to_owned());
    } else if partial {
        assert_eq!(batches, [4, 1]);
    } else {
        assert_eq!(batches, [4, 50, 10, 50, 12]);
        expected.extend((8..=68).map(|id| format!("crm.deal.delete?id={id}")));
    }
    deleted.sort();
    expected.sort();
    assert_eq!(deleted, expected);
    report
}

#[tokio::test]
async fn all_eleven_checks() {
    let report = simulate(Scenario::Complete).await;
    assert_eq!((report.passed, report.failed), (11, 0));
}

#[tokio::test]
async fn halted_chain_cleans_contact_and_skips_bulk() {
    let report = simulate(Scenario::Halt).await;
    assert_eq!((report.passed, report.failed), (6, 1));
}

#[tokio::test]
async fn residual_contact_fails_verification() {
    let report = simulate(Scenario::Residue).await;
    assert_eq!((report.passed, report.failed), (10, 1));
}

#[tokio::test]
async fn malformed_first_batch_still_cleans_both_creates() {
    let report = simulate(Scenario::BadMetadata).await;
    assert_eq!((report.passed, report.failed), (6, 1));
}

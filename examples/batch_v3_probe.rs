//! Explicit, read-only REST v3 experiment. See docs/batch-v3-probe.md.
//! Array batches go through `bitrix24::BatchV3`; named ones stay a raw diagnostic.
use reqwest::{header, Client};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{process::ExitCode, time::Duration};
use url::Url;

const MAX_BODY: usize = 4 * 1024 * 1024;
const COMPANY: &str = "crm.company.requisite.preset.list";
const CONTACT: &str = "crm.contact.requisite.preset.list";
const VALIDATION: &str = "BITRIX_REST_V3_EXCEPTION_VALIDATION_REQUESTVALIDATIONEXCEPTION";

// Mirror acceptance::clients. Only use the SDK for its endpoint validation.
fn base_url(webhook: &str, expected: &str) -> Option<Url> {
    let mut url = Url::parse(webhook).ok()?;
    let host = url.host_str()?.trim_end_matches('.');
    if expected.is_empty()
        || host != expected
        || host == "bitrix24.team"
        || host.ends_with(".bitrix24.team")
        || url.port().is_some()
    {
        return None;
    }
    bitrix24::Client::new(webhook).ok()?;
    let parts = url
        .path()
        .trim_end_matches('/')
        .split('/')
        .collect::<Vec<_>>();
    let ["", "rest", user, key] = parts.as_slice() else {
        return None;
    };
    url.set_path(&format!("/rest/api/{user}/{key}/"));
    bitrix24::Client::new(url.as_str()).ok()?;
    Some(url)
}

fn http() -> reqwest::ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
}

fn transport(error: reqwest::Error) -> &'static str {
    if error.is_timeout() {
        "timeout"
    } else {
        "transport-error"
    }
}

async fn post(
    client: &Client,
    base: &Url,
    method: &str,
    body: &Value,
) -> Result<(u16, Value), String> {
    let url = base.join(method).map_err(|_| "invalid-endpoint")?;
    let mut response = client
        .post(url)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::ACCEPT, "application/json")
        .body(body.to_string())
        .send()
        .await
        .map_err(transport)?;
    let status = response.status().as_u16();
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("http={status} {}", transport(e)))?
    {
        if bytes.len() + chunk.len() > MAX_BODY {
            return Err(format!("http={status} body-too-large"));
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Unique =
        serde_json::from_slice(&bytes).map_err(|_| format!("http={status} non-json"))?;
    let Unique(value) = value;
    Ok((status, value))
}

// Decoding directly into Value would silently overwrite duplicate keys,
// including a previous result, error, validation field or preset id.
struct Unique(Value);

impl<'de> Deserialize<'de> for Unique {
    fn deserialize<D: serde::Deserializer<'de>>(decoder: D) -> Result<Self, D::Error> {
        struct Json;
        impl<'de> serde::de::Visitor<'de> for Json {
            type Value = Unique;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str("JSON with unique object keys")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut input: M,
            ) -> Result<Unique, M::Error> {
                let mut object = serde_json::Map::new();
                while let Some(key) = input.next_key::<String>()? {
                    if object.contains_key(&key) {
                        return Err(serde::de::Error::custom("duplicate key"));
                    }
                    object.insert(key, input.next_value::<Unique>()?.0);
                }
                Ok(Unique(Value::Object(object)))
            }
            fn visit_seq<S: serde::de::SeqAccess<'de>>(
                self,
                mut input: S,
            ) -> Result<Unique, S::Error> {
                let mut list = vec![];
                while let Some(Unique(value)) = input.next_element()? {
                    list.push(value);
                }
                Ok(Unique(Value::Array(list)))
            }
            fn visit_unit<E>(self) -> Result<Unique, E> {
                Ok(Unique(Value::Null))
            }
            fn visit_bool<E>(self, v: bool) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_str<E>(self, v: &str) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_u64<E>(self, v: u64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_i64<E>(self, v: i64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
            fn visit_f64<E>(self, v: f64) -> Result<Unique, E> {
                Ok(Unique(v.into()))
            }
        }
        decoder.deserialize_any(Json)
    }
}

// A syntactically plausible code can still contain private data.
fn rest_code(value: &Value) -> Option<&'static str> {
    let error = value.get("error")?;
    Some(known_code(
        error.as_str().or_else(|| error.get("code")?.as_str()),
    ))
}

fn known_code(code: Option<&str>) -> &'static str {
    const KNOWN: &[&str] = &[
        VALIDATION,
        "BITRIX_REST_V3_EXCEPTION_UNKNOWNDTOPROPERTYEXCEPTION",
        "BITRIX_REST_V3_EXCEPTION_INVALIDSELECTEXCEPTION",
        "BITRIX_REST_V3_EXCEPTION_INVALIDJSONEXCEPTION",
        "BITRIX_REST_V3_EXCEPTION_ACCESSDENIEDEXCEPTION",
        "BITRIX_REST_V3_EXCEPTION_METHODNOTFOUNDEXCEPTION",
        "BITRIX_REST_V3_EXCEPTION_RATELIMITEXCEPTION",
        "BITRIX_REST_V3_EXCEPTION_LIMITER_QUERYTIMELIMITEXCEPTION",
        "INVALID_CREDENTIALS",
        "NO_AUTH_FOUND",
        "ACCESS_DENIED",
        "insufficient_scope",
        "ERROR_METHOD_NOT_FOUND",
        "QUERY_LIMIT_EXCEEDED",
        "OPERATION_TIME_LIMIT",
        "INTERNAL_SERVER_ERROR",
    ];
    KNOWN
        .iter()
        .copied()
        .find(|&s| Some(s) == code)
        .unwrap_or("other")
}

fn envelope(status: u16, value: &Value) -> Result<&Value, String> {
    if let Some(code) = rest_code(value) {
        if value.get("result").is_some() {
            return Err("conflicting-envelope".into());
        }
        return Err(format!("rest={code}"));
    }
    if status != 200 {
        return Err("http-error".into());
    }
    if value.get("error_description").is_some() {
        return Err("invalid-error".into());
    }
    value.get("result").ok_or_else(|| "missing-result".into())
}

// Keep only the ordered ids and owner-specific default flags in memory.
type Signature = Vec<(bitrix24::Id, bool)>;

fn signature(result: &Value) -> Option<Signature> {
    if result.get("error").is_some() || result.get("error_description").is_some() {
        return None;
    }
    result
        .get("items")?
        .as_array()?
        .iter()
        .map(|row| {
            let id = bitrix24::Id::deserialize(row.get("id")?).ok()?;
            (id.get() > 0).then_some((id, row.get("isDefault")?.as_bool()?))
        })
        .collect()
}

async fn control(
    client: &Client,
    base: &Url,
    method: &str,
    query: &Value,
) -> Result<Signature, String> {
    let (status, value) = post(client, base, method, query).await?;
    let result = envelope(status, &value).map_err(|e| format!("http={status} {e}"))?;
    let rows = signature(result).ok_or("http=200 invalid-items")?;
    if !rows.windows(2).all(|pair| {
        if method == COMPANY {
            pair[0].0 < pair[1].0
        } else {
            pair[0].0 > pair[1].0
        }
    }) {
        return Err("http=200 invalid-sort".into());
    }
    Ok(rows)
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Case {
    Forward,
    Reverse,
    Middle,
}

#[derive(Clone, Copy, Debug)]
enum Format {
    Array,
    Named,
}

fn batch(format: Format, case: Case, company: &Value, contact: &Value) -> Value {
    let a = ("company", json!({"method": COMPANY, "query": company}));
    let b = ("contact", json!({"method": CONTACT, "query": contact}));
    // PresetDto.name exists but is not sortable.
    let bad = (
        "invalid",
        json!({"method": COMPANY, "query": {"order":{"name":"asc"}}}),
    );
    let commands = match case {
        Case::Forward => vec![a, b],
        Case::Reverse => vec![b, a],
        Case::Middle => vec![a, bad, b],
    };
    match format {
        Format::Array => Value::Array(commands.into_iter().map(|(_, cmd)| cmd).collect()),
        // serde_json/preserve_order keeps the actual wire order, including Reverse.
        Format::Named => Value::Object(
            commands
                .into_iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        ),
    }
}

#[derive(Debug, PartialEq)]
enum Slot {
    Company,
    Contact,
    Ambiguous,
    Different,
    Rest(&'static str),
    BareCode(&'static str),
    Invalid,
}

fn slot(item: &Value, a: &Signature, b: &Signature) -> Slot {
    if let Some(code) = rest_code(item) {
        return if item.get("items").is_some() || item.get("result").is_some() {
            Slot::Invalid
        } else {
            Slot::Rest(code)
        };
    }
    // A bare code is diagnostic only. The documented REST envelope has an error field.
    if let Some(code) = item.get("code") {
        return Slot::BareCode(known_code(code.as_str()));
    }
    let Some(rows) = signature(item) else {
        return Slot::Invalid;
    };
    match (&rows == a, &rows == b) {
        (true, false) => Slot::Company,
        (false, true) => Slot::Contact,
        (true, true) => Slot::Ambiguous,
        _ => Slot::Different,
    }
}

fn invalid_sort(value: &Value) -> bool {
    rest_code(value) == Some(VALIDATION)
        && matches!(value.pointer("/error/validation").and_then(Value::as_array).map(Vec::as_slice),
            Some([reason]) if reason.get("field").and_then(Value::as_str) == Some("name"))
}

// Both controls are strictly sorted by id in opposite directions. Only
// isDefault may differ for an individual preset.
fn comparable(a: &Signature, b: &Signature) -> bool {
    !a.is_empty()
        && a.iter()
            .map(|row| row.0)
            .eq(b.iter().rev().map(|row| row.0))
}

fn assess(case: Case, status: u16, value: &Value, a: &Signature, b: &Signature) -> (bool, String) {
    use Slot::*;
    let result = match envelope(status, value) {
        Ok(result) => result,
        Err(reason) => {
            let rejected = case == Case::Middle
                && matches!(status, 200 | 400)
                && value.get("result").is_none()
                && invalid_sort(value);
            return (rejected, format!("http={status} {reason}"));
        }
    };
    let Some(items) = result.as_array() else {
        let shape = if result.is_object() {
            "object-result"
        } else {
            "invalid-result"
        };
        return (false, format!("http=200 {shape}"));
    };
    if items.len() > 3 {
        return (false, "http=200 extra-slots".into());
    }
    let slots: Vec<_> = items.iter().map(|v| slot(v, a, b)).collect();
    let (ok, outcome) = match (case, slots.as_slice()) {
        (Case::Forward, [Company, Contact]) | (Case::Reverse, [Contact, Company]) => {
            (true, "ordered")
        }
        (Case::Forward, [Contact, Company]) | (Case::Reverse, [Company, Contact]) => {
            (false, "swapped")
        }
        (Case::Middle, [Company, Rest(VALIDATION), Contact]) if invalid_sort(&items[1]) => {
            (true, "continued")
        }
        (Case::Middle, [Company, Rest(VALIDATION)]) => (false, "missing-tail"),
        (Case::Middle, [Company, Contact]) => (false, "missing-error"),
        _ => (false, "unconfirmed"),
    };
    (ok, format!("http=200 {outcome} slots={slots:?}"))
}

async fn run(client: &Client, base: &Url, mut report: impl FnMut(String)) -> bool {
    let company = json!({"order":{"id":"asc"}});
    let contact = json!({"order":{"id":"desc"}});
    let a = match control(client, base, COMPANY, &company).await {
        Ok(rows) => rows,
        Err(e) => {
            report(format!("control Company {e}"));
            return false;
        }
    };
    let b = match control(client, base, CONTACT, &contact).await {
        Ok(rows) => rows,
        Err(e) => {
            report(format!("control Contact {e}"));
            return false;
        }
    };
    if a != b && !comparable(&a, &b) {
        report("controls http=200 inconsistent-ids".into());
        return false;
    }
    report(
        if a == b {
            "controls http=200 ambiguous"
        } else {
            "controls http=200 distinct"
        }
        .into(),
    );
    let Some(sdk) = sdk_client(base) else {
        report("sdk initialization failed".into());
        return false;
    };
    let mut ok = a != b;
    for format in [Format::Array, Format::Named] {
        for case in [Case::Forward, Case::Reverse, Case::Middle] {
            let (confirmed, message) = match format {
                // The supported API: positional results or one whole-batch error.
                Format::Array => {
                    let (plan, slots) = sdk_batch(case, &company, &contact);
                    let outcome = sdk.call_batch_v3(&plan).await;
                    assess_sdk(case, outcome, &slots, &a, &b)
                }
                // Diagnostic only: the SDK has no API for named commands.
                Format::Named => {
                    let body = batch(format, case, &company, &contact);
                    match post(client, base, "batch", &body).await {
                        Ok((status, value)) => assess(case, status, &value, &a, &b),
                        Err(e) => (false, e),
                    }
                }
            };
            report(format!("{format:?} {case:?} {message}"));
            ok &= confirmed;
        }
    }
    ok
}

// Same limits as the raw client, without SDK retries.
fn sdk_client(base: &Url) -> Option<bitrix24::Client> {
    let mut builder = bitrix24::Client::builder(base.as_str())
        .no_proxy()
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15))
        .retry(bitrix24::Retry {
            max_attempts: 1,
            ..Default::default()
        });
    if base.scheme() == "http" {
        // Local tests only: the SDK still requires a loopback address.
        builder = builder.allow_http_loopback();
    }
    builder.build().ok()
}

fn sdk_batch(
    case: Case,
    company: &Value,
    contact: &Value,
) -> (bitrix24::BatchV3, Vec<bitrix24::BatchV3Slot>) {
    let mut plan = bitrix24::BatchV3::new();
    let commands: Vec<(&str, Value)> = match case {
        Case::Forward => vec![(COMPANY, company.clone()), (CONTACT, contact.clone())],
        Case::Reverse => vec![(CONTACT, contact.clone()), (COMPANY, company.clone())],
        Case::Middle => vec![
            (COMPANY, company.clone()),
            (COMPANY, json!({"order":{"name":"asc"}})),
            (CONTACT, contact.clone()),
        ],
    };
    let slots = commands
        .iter()
        .map(|(method, query)| plan.add(method, query).expect("valid command"))
        .collect();
    (plan, slots)
}

fn assess_sdk(
    case: Case,
    outcome: bitrix24::Result<bitrix24::BatchV3Result>,
    slots: &[bitrix24::BatchV3Slot],
    a: &Signature,
    b: &Signature,
) -> (bool, String) {
    use Slot::*;
    let result = match outcome {
        Ok(result) => result,
        Err(bitrix24::Error::BatchV3 {
            partial, source, ..
        }) => {
            if !partial.states().all(|s| s == bitrix24::CmdState::Unknown) {
                return (false, "sdk=not-sent".into());
            }
            return match *source {
                bitrix24::Error::Api(api) => {
                    let code = known_code(Some(&api.code));
                    let rejected = case == Case::Middle
                        && matches!(api.http_status, 200 | 400)
                        && code == VALIDATION
                        && matches!(api.validation.as_slice(), [one] if one.field == "name");
                    (rejected, format!("http={} rest={code}", api.http_status))
                }
                bitrix24::Error::Protocol(_) => (false, "sdk=protocol".into()),
                bitrix24::Error::Transport { .. } => (false, "transport-error".into()),
                _ => (false, "sdk=error".into()),
            };
        }
        Err(_) => return (false, "sdk=rejected".into()),
    };
    let found: Vec<_> = slots
        .iter()
        .map(|&s| {
            result
                .decode::<Value>(s)
                .map_or(Invalid, |item| slot(&item, a, b))
        })
        .collect();
    let (ok, outcome) = match (case, found.as_slice()) {
        (Case::Forward, [Company, Contact]) | (Case::Reverse, [Contact, Company]) => {
            (true, "ordered")
        }
        (Case::Forward, [Contact, Company]) | (Case::Reverse, [Company, Contact]) => {
            (false, "swapped")
        }
        _ => (false, "unconfirmed"),
    };
    (ok, format!("http=200 {outcome} slots={found:?}"))
}

#[tokio::main]
async fn main() -> ExitCode {
    if !std::env::args_os().skip(1).eq(["run"]) {
        eprintln!("usage: batch_v3_probe run");
        return ExitCode::FAILURE;
    }
    let Some(base) = base_url(
        &std::env::var("B24_TEST_WEBHOOK_URL").unwrap_or_default(),
        &std::env::var("B24_TEST_HOST").unwrap_or_default(),
    ) else {
        eprintln!("invalid test configuration");
        return ExitCode::FAILURE;
    };
    let Ok(client) = http().build() else {
        eprintln!("client initialization failed");
        return ExitCode::FAILURE;
    };
    if run(&client, &base, |line| println!("{line}")).await {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use wiremock::matchers::{header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn only_explicit_v1_test_host() {
        let host = "demo.example";
        let good = "https://demo.example/rest/1/demo/";
        assert_eq!(
            base_url(good, host).unwrap().as_str(),
            "https://demo.example/rest/api/1/demo/"
        );
        for expected in ["", "example", "demo.example.", "DEMO.EXAMPLE"] {
            assert!(base_url(good, expected).is_none());
        }
        for input in [
            "http://demo.example/rest/1/demo/",
            "https://demo.example:8443/rest/1/demo/",
            "https://name@demo.example/rest/1/demo/",
            "https://demo.example/rest/0/demo/",
            "https://demo.example/rest/1/",
            "https://demo.example/prefix/rest/1/demo/",
            "https://demo.example/rest/api/1/demo/",
            "https://demo.example/rest/1/demo/batch",
            "https://demo.example/rest/1/demo/?query",
            "https://demo.example/rest/1/demo/#fragment",
        ] {
            assert!(base_url(input, host).is_none());
        }
        for forbidden in ["bitrix24.team", "demo.bitrix24.team"] {
            assert!(base_url(&format!("https://{forbidden}./rest/1/demo/"), forbidden).is_none());
        }
    }

    #[test]
    fn repeated_keys_in_wire_bytes_are_ambiguous() {
        for raw in [
            r#"{"result":false,"result":[]}"#,
            r#"{"error":{"code":"a","co\u0064e":"b"}}"#,
            r#"{"result":[{"items":[{"id":1,"id":2}]}]}"#,
        ] {
            assert!(serde_json::from_slice::<Unique>(raw.as_bytes()).is_err());
        }
        let body = json!({"result":[{"items":[{"id":1,"isDefault":true}]}],"next":null});
        assert_eq!(
            serde_json::from_str::<Unique>(&body.to_string()).unwrap().0,
            body
        );
    }

    #[test]
    fn opposite_sorts_must_cover_the_same_presets() {
        let row = (bitrix24::Id(1), true);
        assert!(!comparable(&vec![], &vec![row]));
        assert!(!comparable(&vec![row], &vec![(bitrix24::Id(2), true)]));
        assert!(comparable(&vec![row], &vec![(bitrix24::Id(1), false)]));
    }

    #[test]
    fn unrelated_validation_cannot_confirm_the_middle_command() {
        let (a, b) = lists();
        let (one, two) = (signature(&a).unwrap(), signature(&b).unwrap());
        for details in [
            json!([]),
            json!([{"field":"id"}]),
            json!([{"field":"name"},{"field":"id"}]),
            json!(null),
        ] {
            let bad = json!({"error":{"code":VALIDATION,"validation":details}});
            assert!(!assess(Case::Middle, 400, &bad, &one, &two).0);
            assert!(!assess(Case::Middle, 200, &json!({"result":[a,bad,b]}), &one, &two).0);
        }
    }

    fn lists() -> (Value, Value) {
        let a = json!({"items":[{"id":2,"isDefault":true,"name":"PRIVATE"},{"id":"12","isDefault":false}]});
        let b = json!({"items":[{"id":12,"isDefault":false},{"id":"2","isDefault":true}]});
        (a, b)
    }

    fn local(server: &MockServer) -> Url {
        Url::parse(&format!("{}/rest/api/1/demo/", server.uri())).unwrap()
    }

    async fn scenario(replies: [(u16, Value); 6]) -> (bool, Vec<String>) {
        let server = MockServer::start().await;
        let (a, b) = lists();
        let controls = [(200, json!({"result":a})), (200, json!({"result":b}))];
        for (status, value) in controls.into_iter().chain(replies) {
            Mock::given(method("POST"))
                .and(header("Content-Type", "application/json"))
                .respond_with(ResponseTemplate::new(status).set_body_json(value))
                .up_to_n_times(1)
                .expect(1)
                .mount(&server)
                .await;
        }
        let mut lines = vec![];
        let ok = run(&http().build().unwrap(), &local(&server), |line| {
            lines.push(line)
        })
        .await;

        // Compare bytes: equality of parsed JSON objects would miss a key permutation.
        let a = r#"{"method":"crm.company.requisite.preset.list","query":{"order":{"id":"asc"}}}"#;
        let b = r#"{"method":"crm.contact.requisite.preset.list","query":{"order":{"id":"desc"}}}"#;
        let bad =
            r#"{"method":"crm.company.requisite.preset.list","query":{"order":{"name":"asc"}}}"#;
        let expected = [
            (COMPANY, r#"{"order":{"id":"asc"}}"#.to_owned()),
            (CONTACT, r#"{"order":{"id":"desc"}}"#.to_owned()),
            ("batch", format!("[{a},{b}]")),
            ("batch", format!("[{b},{a}]")),
            ("batch", format!("[{a},{bad},{b}]")),
            ("batch", format!(r#"{{"company":{a},"contact":{b}}}"#)),
            ("batch", format!(r#"{{"contact":{b},"company":{a}}}"#)),
            (
                "batch",
                format!(r#"{{"company":{a},"invalid":{bad},"contact":{b}}}"#),
            ),
        ];
        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), expected.len());
        for (request, (endpoint, body)) in requests.iter().zip(expected) {
            assert_eq!(request.url.path(), format!("/rest/api/1/demo/{endpoint}"));
            assert!(request.url.query().is_none());
            assert_eq!(request.body, body.as_bytes());
        }
        assert!(!lines.join("\n").contains("PRIVATE"));
        (ok, lines)
    }

    #[tokio::test]
    async fn both_orders_and_two_observable_failure_modes() {
        let (a, b) = lists();
        let error = json!({"error":{"code":VALIDATION,"message":"PRIVATE","validation":[{"field":"name"}]}});
        let (ok, lines) = scenario([
            (200, json!({"result":[a,b]})),
            (200, json!({"result":[b,a]})),
            (400, error.clone()),
            (200, json!({"result":[a,b]})),
            (200, json!({"result":[b,a]})),
            (200, json!({"result":[a,error,b]})),
        ])
        .await;
        assert!(ok);
        assert_eq!(lines.len(), 7);
        assert!(lines[1].contains("ordered") && lines[2].contains("ordered"));
        assert_eq!(lines[3], format!("Array Middle http=400 rest={VALIDATION}"));
        assert!(lines[6].contains("continued"));
    }

    #[tokio::test]
    async fn positional_mismatch_and_rest_errors_are_not_success() {
        let (a, b) = lists();
        let (ok, lines) = scenario([
            (200, json!({"result":[b,a]})),
            (200, json!({"result":{"contact":b,"company":a}})),
            (200, json!({"result":[a,{"error":{"code":VALIDATION}}]})),
            (200, json!({"error":{"code":"PRIVATE","message":"PRIVATE"}})),
            (
                401,
                json!({"error":"ACCESS_DENIED","error_description":"PRIVATE"}),
            ),
            (200, json!({"result":[a,{"error":"PRIVATE"},b]})),
        ])
        .await;
        assert!(!ok);
        assert!(lines[1].contains("swapped"));
        // The SDK refuses a keyed result and a short array as protocol errors.
        assert_eq!(lines[2], "Array Reverse sdk=protocol");
        assert_eq!(lines[3], "Array Middle sdk=protocol");
        assert_eq!(lines[4], "Named Forward http=200 rest=other");
        assert_eq!(lines[5], "Named Reverse http=401 rest=ACCESS_DENIED");
        assert!(lines[6].contains("unconfirmed"));
    }

    #[test]
    fn neither_length_nor_indistinguishable_results_prove_order() {
        let (a, b) = lists();
        let (one, two) = (signature(&a).unwrap(), signature(&b).unwrap());
        for value in [
            json!([a, b]),
            json!({"result":[a]}),
            json!({"result":[a,a]}),
            json!({"result":[a,b,b]}),
            json!({"result":[a,b],"error":"PRIVATE"}),
            json!({"result":[a,{"items":[],"error":"PRIVATE"}]}),
            json!({"result":[a,{"items":[{"id":0,"isDefault":false}]}]}),
            json!({"result":[a,{"items":[{"id":1}]}]}),
        ] {
            assert!(!assess(Case::Forward, 200, &value, &one, &two).0);
        }
        let equal = json!({"result":[a,a]});
        assert!(assess(Case::Forward, 200, &equal, &one, &one)
            .1
            .contains("Ambiguous"));
        let bare = json!({"result":[a,{"code":"PRIVATE","message":"PRIVATE"},b]});
        let (ok, line) = assess(Case::Middle, 200, &bare, &one, &two);
        assert!(!ok && line.contains("BareCode") && !line.contains("PRIVATE"));
        let pair = json!({"result":[a,b]});
        assert!(!assess(Case::Forward, 502, &pair, &one, &two).0);
        assert!(!assess(Case::Middle, 200, &pair, &one, &two).0);
        assert!(
            !assess(
                Case::Middle,
                400,
                &json!({"error":VALIDATION,"result":null}),
                &one,
                &two
            )
            .0
        );
    }

    #[tokio::test]
    async fn slow_or_oversized_replies_are_bounded_and_redacted() {
        let server = MockServer::start().await;
        let base = local(&server);
        Mock::given(method("POST"))
            .and(path("/rest/api/1/demo/batch"))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(vec![b'x'; MAX_BODY + 1]))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path(format!("/rest/api/1/demo/{CONTACT}")))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(5)))
            .expect(1)
            .mount(&server)
            .await;
        let client = http().build().unwrap();
        let reply = post(&client, &base, "batch", &json!([])).await;
        assert_eq!(reply.unwrap_err(), "http=200 body-too-large");
        let short = http().timeout(Duration::from_millis(500)).build().unwrap();
        assert_eq!(
            post(&short, &base, CONTACT, &json!({})).await.unwrap_err(),
            "timeout"
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn redirects_and_http_failures_do_not_trigger_another_request() {
        let server = MockServer::start().await;
        let client = http().build().unwrap();
        for status in [307, 502, 429] {
            Mock::given(method("POST"))
                .and(path(format!("/rest/api/1/demo/{COMPANY}")))
                .respond_with(
                    ResponseTemplate::new(status)
                        .insert_header("Location", "/private")
                        .set_body_string("PRIVATE"),
                )
                .up_to_n_times(1)
                .expect(1)
                .mount(&server)
                .await;
            let mut lines = vec![];
            assert!(!run(&client, &local(&server), |line| lines.push(line)).await);
            assert_eq!(lines, [format!("control Company http={status} non-json")]);
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 3);
    }
}

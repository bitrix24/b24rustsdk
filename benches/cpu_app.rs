//! CPU: parsing application event callbacks (feature `app`).

mod common;

use bitrix24::app::AppEvent;
use common::{Config, Suite};
use std::fmt::Write as _;

const FORM: &str = "application/x-www-form-urlencoded";
const JSON: &str = "application/json";

fn auth() -> String {
    let mut s = String::new();
    for (k, v) in [
        ("access_token", "synthetic-access_token----------"),
        ("expires", "1734515945"),
        ("expires_in", "3600"),
        ("scope", "crm"),
        ("domain", "example.bitrix24.ru"),
        (
            "server_endpoint",
            "https%3A%2F%2Foauth.bitrix.info%2Frest%2F",
        ),
        ("status", "L"),
        (
            "client_endpoint",
            "https%3A%2F%2Fexample.bitrix24.ru%2Frest%2F",
        ),
        ("member_id", "synthetic-member_id-------------"),
        ("user_id", "1"),
        ("refresh_token", "synthetic-refresh_token---------"),
        ("application_token", "synthetic-application_token-----"),
        ("expires_at", "1734515945"),
    ] {
        write!(s, "&auth%5B{k}%5D={v}").unwrap();
    }
    s
}

fn main() {
    let mut s = Suite::from_args();

    let typical = format!(
        "event=ONCRMDEALUPDATE&event_handler_id=17&data%5BFIELDS%5D%5BID%5D=4521&ts=1734512345{}",
        auth()
    );
    s.bench(
        "app/parse_form_typical",
        Config::default().bytes(typical.len()),
        || AppEvent::parse(FORM, typical.as_bytes()).unwrap(),
    );

    let mut dense = format!("event=ONCUSTOM&ts=1{}", auth());
    for i in 0..20_000 {
        write!(dense, "&data%5BLIST%5D%5B{i}%5D=x{i}").unwrap();
    }
    assert!(dense.len() < 1 << 20);
    s.bench(
        "app/parse_form_dense_list_20k",
        Config::default().bytes(dense.len()),
        || AppEvent::parse(FORM, dense.as_bytes()).unwrap(),
    );

    let mut deep = format!("event=ONCUSTOM&ts=1{}", auth());
    for i in 0..5000 {
        write!(deep, "&data").unwrap();
        for level in 0..9 {
            write!(deep, "%5Bk{level}_{}%5D", i % (level + 2)).unwrap();
        }
        write!(deep, "%5Bleaf{i}%5D=v").unwrap();
    }
    assert!(deep.len() < 1 << 20);
    s.bench(
        "app/parse_form_5000x10_segments",
        Config::default().bytes(deep.len()),
        || AppEvent::parse(FORM, deep.as_bytes()).unwrap(),
    );

    let json = r#"{"event":"ONCRMDEALUPDATE","event_handler_id":17,"ts":1734512345,
        "data":{"FIELDS":{"ID":4521}},
        "auth":{"access_token":"synthetic-access_token----------","expires":1734515945,"expires_in":3600,
        "scope":"crm","domain":"example.bitrix24.ru","server_endpoint":"https://oauth.bitrix.info/rest/",
        "status":"L","client_endpoint":"https://example.bitrix24.ru/rest/","member_id":"synthetic-member_id-------------",
        "user_id":1,"refresh_token":"synthetic-refresh_token---------","application_token":"synthetic-application_token-----"}}"#;
    s.bench(
        "app/parse_json_typical",
        Config::default().bytes(json.len()),
        || AppEvent::parse(JSON, json.as_bytes()).unwrap(),
    );
}

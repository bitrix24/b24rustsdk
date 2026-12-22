//! Webhook acceptance scenarios against a live TEST portal. Creates CRM records and deletes
//! them at the end.
//!
//!     cargo run --locked --example live  # set B24_SPIKE_WEBHOOK_URL first
//!
//! Needs a webhook with the `crm`, `task` and `user_brief` scopes.

use std::time::Instant;

use bitrix24::{result_ref, Batch, Client, Id};
use serde::Deserialize;
use serde_json::{json, Value};

/// Portals this spike must never write to.
const FORBIDDEN_HOSTS: &[&str] = &["bitrix24.team"];

struct Report {
    passed: u32,
    failed: u32,
}

impl Report {
    fn check(&mut self, name: &str, r: Result<String, String>) {
        match r {
            Ok(note) => {
                self.passed += 1;
                println!("PASS  {name}  {note}");
            }
            Err(e) => {
                self.failed += 1;
                println!("FAIL  {name}  {e}");
            }
        }
    }
}

fn e2s<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn test_host(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.trim_end_matches('.');
    let path = parsed
        .path()
        .trim_end_matches('/')
        .split('/')
        .collect::<Vec<_>>();
    if parsed.scheme() != "https"
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
        || !matches!(path.as_slice(), ["", "rest", user, token] if user.parse::<u64>().is_ok() && !token.is_empty())
        || FORBIDDEN_HOSTS
            .iter()
            .any(|h| host == *h || host.ends_with(&format!(".{h}")))
    {
        return None;
    }
    Some(host.to_owned())
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let url = std::env::var("B24_SPIKE_WEBHOOK_URL").unwrap_or_default();
    let Some(host) = test_host(&url) else {
        eprintln!("Set B24_SPIKE_WEBHOOK_URL to a test portal HTTPS v1 webhook");
        return std::process::ExitCode::FAILURE;
    };
    let client = Client::builder(&url)
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .expect("client");
    println!("portal: {host}");
    let r = run(&client).await;
    println!("{} passed, {} failed", r.passed, r.failed);
    if r.failed == 0 {
        std::process::ExitCode::SUCCESS
    } else {
        std::process::ExitCode::FAILURE
    }
}

async fn run(client: &Client) -> Report {
    let marker = format!(
        "b24rs-spike-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    println!("run marker: {marker}");
    let mut r = Report {
        passed: 0,
        failed: 0,
    };
    let mut deals: Vec<Id> = Vec::new();
    let mut contacts: Vec<Id> = Vec::new();

    // 1. Plain call, Id from a quoted number.
    #[derive(Deserialize)]
    struct Me {
        #[serde(rename = "ID")]
        id: Id,
    }
    r.check(
        "user.current -> Id",
        client
            .call_json::<Me, _>("user.current", &())
            .await
            .and_then(|m| {
                if m.id.0 != 0 {
                    Ok("confirmed".to_string())
                } else {
                    Err(bitrix24::Error::Protocol("missing user ID"))
                }
            })
            .map_err(e2s),
    );

    if r.failed > 0 {
        return r;
    }

    // 2. Chained batch: nested multifield + bool through PHP brackets, $result refs.
    let step2 = async {
        let mut b = Batch::new();
        b.halt = true;
        b.add_as(
            "contact",
            "crm.contact.add",
            &json!({"fields": {
                "NAME": format!("{marker} [draft] Ann & Co"),
                "OPENED": true,
                "PHONE": [{"VALUE": "+7 900 000-00-01", "VALUE_TYPE": "WORK"}],
                "COMMENTS": "50% [draft] a=b&c"
            }}),
        )
        .map_err(e2s)?;
        let c = "contact".into();
        b.add_as(
            "deal",
            "crm.deal.add",
            &json!({"fields": {"TITLE": format!("{marker} chained"), "CONTACT_ID": result_ref(&c, &[]).map_err(e2s)?, "OPPORTUNITY": 1234567.89}}),
        )
        .map_err(e2s)?;
        let d = "deal".into();
        b.add_as(
            "get_contact",
            "crm.contact.get",
            &json!({"id": result_ref(&c, &[]).map_err(e2s)?}),
        )
        .map_err(e2s)?;
        b.add_as(
            "get_deal",
            "crm.deal.get",
            &json!({"id": result_ref(&d, &[]).map_err(e2s)?}),
        )
        .map_err(e2s)?;
        let res = client.call_batch(&b).await.map_err(|e| {
            if let bitrix24::Error::Chunked { partial, .. } = &e {
                contacts.extend(partial.decode::<Id>(&c).ok());
                deals.extend(partial.decode::<Id>(&d).ok());
            }
            e2s(e)
        })?;
        // Halt can leave either or both creates committed even if a later read fails.
        let contact_id = res.decode::<Id>(&c);
        let deal_id = res.decode::<Id>(&d);
        contacts.extend(contact_id.as_ref().ok().copied());
        deals.extend(deal_id.as_ref().ok().copied());
        let cid = contact_id.map_err(e2s)?;
        deal_id.map_err(e2s)?;
        let contact: Value = res.decode(&"get_contact".into()).map_err(e2s)?;
        let deal: Value = res.decode(&"get_deal".into()).map_err(e2s)?;
        let phone = contact["PHONE"][0]["VALUE"].as_str().unwrap_or_default();
        let checks = [
            ("PHONE", phone == "+7 900 000-00-01", phone.to_owned()),
            (
                "OPENED",
                contact["OPENED"] == "Y",
                contact["OPENED"].to_string(),
            ),
            (
                "NAME &",
                contact["NAME"]
                    .as_str()
                    .unwrap_or_default()
                    .ends_with("[draft] Ann & Co"),
                contact["NAME"].to_string(),
            ),
            (
                "COMMENTS",
                // CRM can strip BBCode and HTML-escape comments. NAME tests literal brackets.
                matches!(
                    contact["COMMENTS"].as_str(),
                    Some("50% [draft] a=b&c" | "50% a=b&amp;c")
                ),
                contact["COMMENTS"].to_string(),
            ),
            (
                "CONTACT_ID ref",
                serde_json::from_value::<Id>(deal["CONTACT_ID"].clone()).ok() == Some(cid),
                deal["CONTACT_ID"].to_string(),
            ),
            (
                "OPPORTUNITY float",
                deal["OPPORTUNITY"]
                    .as_str()
                    .and_then(|s| s.parse::<f64>().ok())
                    == Some(1234567.89),
                deal["OPPORTUNITY"].to_string(),
            ),
        ];
        let bad: Vec<_> = checks
            .iter()
            .filter(|c| !c.1)
            .map(|c| format!("{}={}", c.0, c.2))
            .collect();
        if bad.is_empty() {
            Ok("confirmed both writes and the reference".into())
        } else {
            Err(bad.join("; "))
        }
    };
    let out = step2.await;
    r.check("chained batch: multifield, bool, &, refs", out);

    if r.failed == 0 {
        // 3. 60 creates through chunked batch (2 HTTP requests), ids() in order.
        let step3 = async {
            let mut b = Batch::new();
            for i in 0..60 {
                b.add(
                    "crm.deal.add",
                    &json!({"fields": {"TITLE": format!("{marker} bulk {i:02}")}}),
                )
                .map_err(e2s)?;
            }
            let t = Instant::now();
            let res = client.call_batch_chunked(&b).await.map_err(|e| {
                if let bitrix24::Error::Chunked { partial, .. } = &e {
                    deals.extend(partial.ids().into_iter().filter_map(|(_, r)| r.ok()));
                }
                e2s(e)
            })?;
            let ids: Vec<Id> = res.ids().into_iter().filter_map(|(_, r)| r.ok()).collect();
            deals.extend(&ids);
            if ids.len() != 60 || res.has_errors() {
                return Err(format!(
                    "{} ids, errors {:?}",
                    ids.len(),
                    res.errors().count()
                ));
            }
            Ok(format!("60 ids in {:.1}s", t.elapsed().as_secs_f64()))
        };
        let out = step3.await;
        r.check("chunked batch 60 x crm.deal.add", out);

        // 4. Pager: filter with operator key, take() then the rest; total and order.
        let step4 = async {
            let mut p = client
            .pages(
                "crm.deal.list",
                &json!({"filter": {"%TITLE": marker}, "select": ["ID", "TITLE"], "order": {"ID": "ASC"}}),
            )
            .map_err(e2s)?;
            let mut rows = p.take(10).await.map_err(e2s)?;
            while let Some(page) = p.next_page().await.map_err(e2s)? {
                rows.extend(page);
            }
            #[derive(Deserialize)]
            struct Row {
                #[serde(rename = "ID")]
                id: Id,
            }
            let ids: Vec<Id> = rows
                .iter()
                .map(|r| serde_json::from_str::<Row>(r.get()).map(|x| x.id))
                .collect::<Result<_, _>>()
                .map_err(e2s)?;
            let mut sorted = ids.clone();
            sorted.sort();
            sorted.dedup();
            if ids.len() == 61 && sorted == ids && ids == deals && p.total() == Some(61) {
                Ok(format!("61 rows, total {:?}", p.total()))
            } else {
                Err(format!(
                    "{} rows, {} unique, total {:?}",
                    ids.len(),
                    sorted.len(),
                    p.total()
                ))
            }
        };
        let out = step4.await;
        r.check("pager crm.deal.list (filter %TITLE)", out);
        if r.failed == 0 {
            r.check(
                "scan ASC/DESC matches pages",
                scan_both(client, &marker, &deals).await,
            );
        }
    }
    // 5. Pager through a wrapped result: tasks.task.list -> {"tasks": [...]}, ids as strings.
    let step5 = async {
        let mut p = client
            .pages("tasks.task.list", &json!({"select": ["ID"]}))
            .map_err(e2s)?
            .row_path(&["tasks"]);
        let rows = p.take(3).await.map_err(e2s)?;
        #[derive(Deserialize)]
        struct T {
            id: Id,
        }
        let ids: Vec<Id> = rows
            .iter()
            .map(|r| serde_json::from_str::<T>(r.get()).map(|t| t.id))
            .collect::<Result<_, _>>()
            .map_err(e2s)?;
        if ids.is_empty() {
            return Err("no task IDs observed".into());
        }
        Ok(format!("{} tasks", ids.len()))
    };
    let out = step5.await;
    r.check("pager tasks.task.list (wrapped rows)", out);

    // 6. Error mapping from the live portal.
    let e1 = client.call("no.such.method", &()).await;
    r.check(
        "unknown method -> code",
        match e1 {
            Err(bitrix24::Error::Api(e)) if e.code == bitrix24::codes::METHOD_NOT_FOUND => {
                Ok(format!("{} (http {})", e.code, e.http_status))
            }
            _ => Err("unexpected response".into()),
        },
    );
    let e2 = client
        .call("crm.deal.get", &json!({"id": 999_999_999u64}))
        .await;
    r.check(
        "missing deal -> api error",
        match e2 {
            Err(bitrix24::Error::Api(e))
                if e.http_status < 500
                    && !matches!(e.http_status, 401 | 403 | 429)
                    && (e.code.contains("NOT_FOUND")
                        || e.description.to_lowercase().contains("not found")
                        || e.description.to_lowercase().contains("не найден")) =>
            {
                Ok(format!("{} (http {})", e.code, e.http_status))
            }
            _ => Err("unexpected response".into()),
        },
    );

    if r.failed == 0 {
        if let Some(&contact) = contacts.first() {
            r.check(
                "multifield add/set/delete",
                multifield(client, contact).await.map_err(e2s),
            );
        }
    }

    // 7. Cleanup.
    let mut b = Batch::new();
    for id in &deals {
        b.add("crm.deal.delete", &json!({"id": id})).unwrap();
    }
    for id in &contacts {
        b.add("crm.contact.delete", &json!({"id": id})).unwrap();
    }
    let cleanup = client.call_batch_chunked(&b).await;
    r.check(
        "cleanup",
        match cleanup {
            Ok(res)
                if res.order().len() == b.len()
                    && res
                        .order()
                        .iter()
                        .all(|id| res.decode::<bool>(id).unwrap_or(false)) =>
            {
                Ok(format!("{} records deleted", b.len()))
            }
            Ok(_) => Err("one or more deletes unconfirmed".into()),
            Err(e) => Err(e2s(e)),
        },
    );

    // Detect lost create responses too. Never delete records based on a search.
    let remaining = async {
        let mut remaining = Vec::new();
        for (method, key) in [("crm.deal.list", "%TITLE"), ("crm.contact.list", "%NAME")] {
            let mut pager = client
                .pages(
                    method,
                    &json!({"filter": {(key): marker}, "select": ["ID"]}),
                )
                .map_err(e2s)?;
            if !pager.take(1).await.map_err(e2s)?.is_empty() {
                remaining.push(method);
            }
        }
        if remaining.is_empty() {
            Ok("no matching records".into())
        } else {
            Err(format!("check {remaining:?} for {marker}"))
        }
    };
    r.check("verify cleanup", remaining.await);
    r
}

async fn scan_both(client: &Client, marker: &str, expected: &[Id]) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Row {
        #[serde(rename = "ID")]
        id: Id,
    }
    for (direction, descending) in [
        (bitrix24::ScanOptions::asc(), false),
        (bitrix24::ScanOptions::desc(), true),
    ] {
        let mut scan = client
            .scan(
                "crm.deal.list",
                &json!({"filter":{"%TITLE":marker},"select":["ID"]}),
                direction,
            )
            .map_err(e2s)?;
        let mut ids = scan
            .take(expected.len() + 1)
            .await
            .map_err(e2s)?
            .iter()
            .map(|raw| serde_json::from_str::<Row>(raw.get()).map(|row| row.id))
            .collect::<Result<Vec<_>, _>>()
            .map_err(e2s)?;
        if descending {
            ids.reverse();
        }
        if ids != expected {
            return Err("scan differs from ordered page IDs".into());
        }
    }
    Ok(format!("{} unique IDs each way", expected.len()))
}

async fn multifield(client: &Client, contact: Id) -> bitrix24::Result<String> {
    use bitrix24::{Error, Multifield};
    #[derive(Deserialize)]
    #[serde(rename_all = "UPPERCASE")]
    struct Email {
        id: Id,
        value: String,
    }
    #[derive(Deserialize)]
    struct Contact {
        #[serde(rename = "EMAIL")]
        emails: Vec<Email>,
    }
    async fn change(
        client: &Client,
        id: Id,
        rows: Vec<Multifield>,
    ) -> bitrix24::Result<Vec<Email>> {
        let ok: bool = client
            .call_json(
                "crm.contact.update",
                &json!({"id":id,"fields":{"EMAIL":rows}}),
            )
            .await?;
        if !ok {
            return Err(Error::Protocol("contact update not confirmed"));
        }
        let record: Contact = client
            .call_json("crm.contact.get", &json!({"id":id}))
            .await?;
        Ok(record.emails)
    }
    let first = "b24-rs-first@example.invalid";
    let second = "b24-rs-second@example.invalid";
    let edited = "b24-rs-edited@example.invalid";
    let rows = change(
        client,
        contact,
        vec![
            Multifield::add(first, "WORK"),
            Multifield::add(second, "HOME"),
        ],
    )
    .await?;
    let row_id = |value: &str| {
        rows.iter()
            .find(|row| row.value == value)
            .map(|row| row.id)
            .ok_or(Error::Protocol("missing multifield"))
    };
    let (id, neighbor) = (row_id(first)?, row_id(second)?);
    if id == neighbor || rows.len() != 2 {
        return Err(Error::Protocol("ambiguous multifield IDs"));
    }
    let unchanged = |row: &Email| row.id == neighbor && row.value == second;
    let rows = change(client, contact, vec![Multifield::set(id, edited)]).await?;
    if rows.len() != 2
        || !rows.iter().any(unchanged)
        || !rows.iter().any(|r| r.id == id && r.value == edited)
    {
        return Err(Error::Protocol("multifield edit mismatch"));
    }
    let rows = change(client, contact, vec![Multifield::delete(id)]).await?;
    if rows.len() != 1 || !unchanged(&rows[0]) {
        return Err(Error::Protocol("multifield delete mismatch"));
    }
    Ok("neighbor preserved".into())
}

#[cfg(test)]
#[path = "live/tests.rs"]
mod tests;

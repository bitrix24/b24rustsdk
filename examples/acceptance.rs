//! Opt-in acceptance tests for a dedicated portal. See docs/acceptance.md.
//! Only the contact and files modes write data. Neither mode retries lost writes.
use bitrix24::typed::{
    crm::ContactFields,
    restv3::{GetParams, ListParams, Order, Pagination, Sort},
};
use bitrix24::{Client, Error, Id, Result};
use serde::Deserialize;
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

#[path = "acceptance/files.rs"]
mod files;

fn ensure(ok: bool, reason: &'static str) -> Result<()> {
    ok.then_some(()).ok_or(Error::Protocol(reason))
}
fn id(value: &Value) -> Result<Id> {
    serde_json::from_value::<Id>(value.clone())
        .ok()
        .filter(|v| v.0 > 0)
        .ok_or(Error::Protocol("missing positive ID"))
}

fn clients(webhook: &str, expected: &str, mode: &str) -> Result<(Client, Client)> {
    let mut url = Url::parse(webhook).map_err(|_| Error::Protocol("bad test URL"))?;
    let host = url.host_str().unwrap_or_default().trim_end_matches('.');
    ensure(
        !expected.is_empty()
            && host == expected
            && host != "bitrix24.team"
            && !host.ends_with(".bitrix24.team")
            && url.port().is_none(),
        "test portal mismatch",
    )?;
    let v1 = if mode == "files" {
        files::single_attempt(Client::builder(webhook))?
    } else {
        Client::new(webhook)?
    };
    let parts = url
        .path()
        .trim_end_matches('/')
        .split('/')
        .collect::<Vec<_>>();
    let ["", "rest", user, key] = parts.as_slice() else {
        return Err(Error::Protocol("expected a v1 webhook"));
    };
    url.set_path(&format!("/rest/api/{user}/{key}/"));
    Ok((v1, Client::new(url.as_str())?))
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(()) => {
            println!("PASS");
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("FAIL {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run() -> Result<()> {
    let mode = std::env::args().nth(1).unwrap_or_default();
    let (v1, v3) = clients(
        &std::env::var("B24_TEST_WEBHOOK_URL").unwrap_or_default(),
        &std::env::var("B24_TEST_HOST").unwrap_or_default(),
        &mode,
    )?;
    let marker = format!(
        "b24rs-alpha-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    match mode.as_str() {
        "probe" => user(&v1).await.map(|_| ()),
        "pages" => pages(&v3).await,
        "catalog" => catalog(&v1, &marker).await,
        "contact" => contact(&v1, &v3, &marker).await,
        "files" => files::check(&v1, &marker).await,
        "revoked" => match v1.call("user.current", &()).await {
            Err(Error::Api(e)) if e.http_status == 401 && e.code == "INVALID_CREDENTIALS" => {
                println!("revocation HTTP 401 INVALID_CREDENTIALS");
                Ok(())
            }
            _ => Err(Error::Protocol("revocation not confirmed")),
        },
        _ => Err(Error::Params(
            "choose probe, pages, catalog, contact, files or revoked".into(),
        )),
    }
}

async fn user(v1: &Client) -> Result<Id> {
    let raw: Value = v1.call_json("user.current", &()).await?;
    let me = id(&raw["ID"])?;
    ensure(
        v1.user().current().await?.id == Some(me),
        "typed user.current mismatch",
    )?;
    println!("v1 user.current matches generic call");
    Ok(me)
}

async fn pages(v3: &Client) -> Result<()> {
    #[derive(Deserialize)]
    struct Rows {
        items: Vec<Value>,
    }
    let mut ids = Vec::new();
    for page in [1, 2] {
        let params = ListParams {
            select: Some(vec!["id".into()]),
            order: Order(vec![Sort::asc("id")]),
            pagination: Some(Pagination {
                page: Some(page),
                limit: Some(2),
                offset: None,
            }),
            ..Default::default()
        };
        let rows = v3.tasks().list(&params).await?;
        let raw: Rows = v3.call_json("tasks.task.list", &params).await?;
        ensure(
            rows.len() == 2 && raw.items.len() == 2,
            "expected two tasks per page",
        )?;
        for (row, raw) in rows.iter().zip(raw.items) {
            let key = id(&raw["id"])?;
            ensure(row.id == Some(key), "typed tasks list mismatch")?;
            ids.push(key);
        }
    }
    ensure(
        ids.windows(2).all(|w| w[0] < w[1]),
        "unordered or overlapping pages",
    )?;
    println!("v3 tasks: 2 pages x 2 ordered IDs, no overlap, typed = generic");
    match v3.call("tasks.task.get", &()).await {
        Err(Error::Api(e))
            if e.http_status == 400
                && e.code.contains("VALIDATION")
                && !e.validation.is_empty() =>
        {
            println!("v3 validation HTTP 400 with field details");
            Ok(())
        }
        Err(e) => Err(e),
        Ok(_) => Err(Error::Protocol("missing validation error")),
    }
}

async fn contact(v1: &Client, v3: &Client, marker: &str) -> Result<()> {
    let fields = ContactFields {
        name: Some(marker.into()),
        last_name: Some("SDK-Test".into()),
        ..Default::default()
    };
    let created = v3.crm().contact_add(&fields).await;
    let check = async {
        let cid = created?;
        let result = async {
            let params = GetParams {
                id: cid,
                select: Some(vec!["id".into(), "name".into(), "lastName".into()]),
            };
            let row = v3.crm().contact_get(&params).await?;
            ensure(
                row.id == Some(cid) && row.name.as_deref() == Some(marker),
                "contact read mismatch",
            )?;
            let changed = ContactFields {
                last_name: Some("SDK-Updated".into()),
                ..Default::default()
            };
            ensure(
                v3.crm().contact_update(cid, &changed).await?,
                "update refused",
            )?;
            let row = v3.crm().contact_get(&params).await?;
            let raw: Value = v3.call_json("crm.contact.get", &params).await?;
            ensure(
                row.id == Some(cid)
                    && id(&raw["item"]["id"])? == cid
                    && row.name.as_deref() == Some(marker)
                    && row.last_name.as_deref() == Some("SDK-Updated")
                    && raw["item"]["lastName"] == "SDK-Updated"
                    && raw["item"]["name"] == marker,
                "contact update mismatch",
            )?;
            println!("v3 contact add/get/update: name preserved, typed = generic");
            use bitrix24::typed::crm::items::{EntityTypeId, GetParams as ItemParams, ItemFields};
            let ty = EntityTypeId::CONTACT;
            let item = v1.items().get(&ItemParams::new(ty, cid)).await?;
            ensure(
                item.id == Some(cid) && item.name.as_deref() == Some(marker),
                "crm.item.get mismatch",
            )?;
            let saved = v1
                .items()
                .update(
                    ty,
                    cid,
                    &ItemFields {
                        last_name: Some("SDK-v1".into()),
                        ..Default::default()
                    },
                )
                .await?;
            ensure(
                saved.name.as_deref() == Some(marker)
                    && saved.last_name.as_deref() == Some("SDK-v1"),
                "crm.item.update mismatch",
            )?;
            let again = v3.crm().contact_get(&params).await?;
            ensure(
                again.last_name.as_deref() == Some("SDK-v1"),
                "v1 and v3 disagree after update",
            )?;
            println!("crm.item.get/update: v1 and v3 match");
            Ok(())
        }
        .await;
        ensure(
            v1.call_json::<bool, _>("crm.contact.delete", &json!({"id":cid}))
                .await?,
            "delete not confirmed",
        )?;
        println!("test contact deleted");
        result
    }
    .await;
    let mut remaining = v1.pages(
        "crm.contact.list",
        &json!({"filter":{"=NAME":marker},"select":["ID"]}),
    )?;
    ensure(
        remaining.take(1).await?.is_empty(),
        "test contact still present",
    )?;
    println!("contacts remaining: 0");
    check
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portal_must_match_and_be_v1() {
        for input in [
            "https://other.test/rest/1/demo/",
            "https://test.example/rest/api/1/demo/",
            "https://test.example/rest/1/demo/?query",
        ] {
            assert!(clients(input, "test.example", "files").is_err());
        }
        let (one, three) =
            clients("https://test.example/rest/1/demo/", "test.example", "files").unwrap();
        assert!(!one.is_v3() && three.is_v3());
    }
}

async fn catalog(v1: &Client, marker: &str) -> Result<()> {
    use bitrix24::typed::{
        crm::items::{EntityTypeId, ListParams},
        user::SearchParams,
    };
    let user = v1.user();
    let search = SearchParams {
        select: Some(vec!["ID".into()]),
        ..SearchParams::find(marker)
    };
    let page = user.search(&search).await?;
    let raw: Vec<Value> = v1.call_json("user.search", &search).await?;
    ensure(
        raw.len() == page.users.len() && raw.is_empty(),
        "unexpected synthetic search result",
    )?;
    println!("user.search: typed = generic");
    let labels = user.fields().await?;
    ensure(labels.contains_key("ID"), "missing user ID field")?;
    println!("user.fields: ID present");
    let admin = user.admin().await?;
    ensure(
        admin == v1.call_json::<bool, _>("user.admin", &()).await?,
        "user.admin mismatch",
    )?;
    println!("user.admin: typed = generic");
    let items = v1.items();
    let ty = EntityTypeId::CONTACT;
    let fields = items.fields(ty).await?;
    ensure(fields.contains_key("id"), "missing item ID field")?;
    let mut params = ListParams::new(ty);
    params.filter = Some(serde_json::Map::from_iter([(
        "=name".into(),
        json!(marker),
    )]));
    params.select = Some(vec!["id".into()]);
    let page = items.list(&params).await?;
    ensure(page.items.is_empty(), "unexpected synthetic CRM result")?;
    println!("crm.item.fields and crm.item.list confirmed");
    Ok(())
}

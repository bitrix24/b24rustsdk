use super::*;
use bitrix24::typed::templates::{ListParams, Template, TemplateFields, TemplateFile, YesNo};
use bitrix24::{ClientBuilder, Retry, Upload};
use std::time::Duration;

const FILE: &str = "b24-sdk-fixture.docx";

// Count even a rate-limit rejection as the only attempt in this live probe.
pub(super) fn single_attempt(builder: ClientBuilder) -> Result<Client> {
    builder
        .retry(Retry {
            max_attempts: 1,
            ..Retry::default()
        })
        .build()
}

pub async fn check(v1: &Client, marker: &str) -> Result<()> {
    let data = std::fs::read("target/b24-sdk-fixture.docx")
        .map_err(|_| Error::Protocol("run examples/acceptance/fixture.py first"))?;
    ensure(
        data.starts_with(b"PK") && data.len() < 65536,
        "invalid fixture",
    )?;
    let me = user(v1).await?;
    let nums: Value = v1
        .call_json("crm.documentgenerator.numerator.list", &())
        .await?;
    let numerator = id(&nums["numerators"][0]["id"])?;
    let user = format!("U{me}");
    let modes: &[&str] = match std::env::args().nth(2).as_deref() {
        None => &["json", "multipart-base64"],
        Some("json") => &["json"],
        Some("multipart-base64") => &["multipart-base64"],
        _ => return Err(Error::Protocol("unknown file mode")),
    };
    for &mode in modes {
        let name = format!("{marker}-{mode}");
        let created = create(v1, mode, &name, numerator, &user, &data).await;
        finish(v1, created, &name, async |url| verify(url, &data).await).await?;
        println!("{mode}: inactive template content confirmed, template deleted");
    }
    Ok(())
}

async fn create(
    v1: &Client,
    mode: &str,
    name: &str,
    numerator: Id,
    user: &str,
    data: &[u8],
) -> Result<Template> {
    if mode == "json" {
        let file = TemplateFile::from_bytes(FILE, data)?;
        return v1
            .templates()
            .add(&TemplateFields {
                active: Some(YesNo::No),
                users: Some(vec![user.into()]),
                ..TemplateFields::new(name, file, numerator, "ru", vec!["2".into()])
            })
            .await;
    }
    let form = Upload::new()
        .field("fields[name]", name)
        .field("fields[active]", "N")
        .field("fields[region]", "ru")
        .field("fields[numeratorId]", numerator.to_string())
        .field("fields[users][0]", user)
        .field("fields[entityTypeId][0]", "2");
    v1.templates()
        .add_multipart(form.base64_file("fields[file]", FILE, data.to_vec()))
        .await
}

async fn finish(
    v1: &Client,
    created: Result<Template>,
    name: &str,
    verify_file: impl AsyncFnOnce(Option<&str>) -> Result<()>,
) -> Result<()> {
    let templates = v1.templates();
    let verification = async {
        let added = created?;
        let key = added
            .id
            .filter(|id| id.get() > 0)
            .ok_or(Error::Protocol("missing template ID"))?;
        ensure(
            added.name.as_deref().is_none_or(|n| n == name)
                && added.active.is_none_or(|a| a == YesNo::No),
            "unexpected created template",
        )?;
        // get checks the ID. Only this run's inactive template may be deleted.
        let read = templates.get(key).await?;
        ensure(
            read.name.as_deref() == Some(name) && read.active == Some(YesNo::No),
            "template metadata mismatch",
        )?;
        let verified = verify_file(read.download_machine.as_deref()).await;
        templates.delete(key).await?;
        verified
    }
    .await;

    // Read independently even if add, verification or delete failed. Never
    // use the search results as targets for another delete.
    let remaining = templates
        .list(&ListParams {
            select: Some(vec!["id".into()]),
            filter: Some([("=name".into(), json!(name))].into_iter().collect()),
            ..Default::default()
        })
        .await?;
    ensure(
        remaining.templates.is_empty()
            && remaining.next.is_none()
            && remaining.total.unwrap_or(0) == 0,
        "template cleanup unconfirmed",
    )?;
    println!("templates remaining: 0");
    verification
}

async fn verify(url: Option<&str>, expected: &[u8]) -> Result<()> {
    let download = url
        .and_then(|s| Url::parse(s).ok())
        .ok_or(Error::Protocol("no machine download URL"))?;
    let host = std::env::var("B24_TEST_HOST").unwrap_or_default();
    ensure(
        download.scheme() == "https"
            && download.username().is_empty()
            && download.password().is_none()
            && download.host_str() == Some(&host)
            && download.port().is_none()
            && download.path().starts_with("/rest/")
            && matches!(
                download.path().trim_end_matches('/').rsplit('/').next(),
                Some(
                    "crm.documentgenerator.template.download"
                        | "crm.documentgenerator.template.download.json"
                )
            ),
        "unexpected template download endpoint",
    )?;
    let failure = |_| Error::Protocol("template download failed");
    let http = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(failure)?;
    let mut response = http.get(download).send().await.map_err(failure)?;
    ensure(response.status().is_success(), "download refused")?;
    let mut actual = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(failure)? {
        ensure(
            actual.len() + chunk.len() <= 65536,
            "oversized template download",
        )?;
        actual.extend_from_slice(&chunk);
    }
    if actual == expected {
        println!("DOCX: identical bytes");
        return Ok(());
    }
    if !actual.starts_with(b"PK") {
        return Err(Error::Protocol(if actual.starts_with(b"{") {
            "template download returned JSON"
        } else {
            "template download is not a DOCX"
        }));
    }
    // Repacking a DOCX may change ZIP headers, compression or XML formatting.
    // Compare the contents of this synthetic fixture only.
    use std::io::Write;
    use std::process::{Command, Stdio};
    let failure = |_| Error::Protocol("could not run DOCX checker");
    let mut child = Command::new("python3")
        .arg("examples/acceptance/check_docx.py")
        .stdin(Stdio::piped())
        .spawn()
        .map_err(failure)?;
    let sent = child.stdin.take().expect("piped stdin").write_all(&actual);
    let status = child.wait().map_err(failure)?;
    ensure(sent.is_ok() && status.success(), "DOCX content mismatch")
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;

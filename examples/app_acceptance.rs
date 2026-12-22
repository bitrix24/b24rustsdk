//! Single-portal acceptance harness. See docs/app-acceptance.md before live use.
//! The default preflight never opens a listener or calls Bitrix24.
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use bitrix24::{
    app::{AppEvent, AppRequest, EventKind, Installation, Verifier},
    oauth::{self, Region, Session, TokenSet},
    typed::events::{BindParams, EventType, Handler, Subscription, TestParams},
    Client,
};
use ring::rand::{SecureRandom, SystemRandom};
use std::{
    env,
    sync::Arc,
    time::{Duration, Instant},
};
use url::Url;

#[path = "app_acceptance/server.rs"]
mod server;
#[path = "app_acceptance/store.rs"]
mod store;
#[cfg(test)]
#[path = "app_acceptance/tests.rs"]
mod tests;

use store::Vault;
type Result<T> = std::result::Result<T, &'static str>;
const BIND: &str = "127.0.0.1:18765";
const EVENTS: [&str; 3] = ["ONAPPTEST", "ONAPPUPDATE", "ONAPPUNINSTALL"];

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0u8; N];
    SystemRandom::new()
        .fill(&mut buf)
        .map_err(|_| "random generator unavailable")?;
    Ok(buf)
}

struct Config {
    host: String,
    origin: String,
    id: String,
    secret: String,
    region: Region,
}
fn origin(raw: &str) -> Result<String> {
    let url = Url::parse(raw).map_err(|_| "invalid HTTPS origin")?;
    if url.scheme() != "https"
        || url.domain().is_none()
        || url.port().is_some()
        || url.origin().ascii_serialization() != raw.trim_end_matches('/')
        || url.path() != "/"
    {
        return Err("expected a bare HTTPS origin");
    }
    Ok(url.origin().ascii_serialization())
}
impl Config {
    fn validate(&self) -> Result<()> {
        if self.host.is_empty()
            || self.host.ends_with('.')
            || self.host == "bitrix24.team"
            || self.host.ends_with(".bitrix24.team")
            || self.host.contains('/')
            || origin(&format!("https://{}", self.host))? == origin(&self.origin)?
        {
            return Err("expected separate test portal and callback hosts");
        }
        self.auth()?;
        Ok(())
    }
    fn endpoint(&self) -> String {
        format!("https://{}/rest/", self.host)
    }
    fn matches_endpoint(&self, raw: &str) -> bool {
        Url::parse(raw).is_ok_and(|url| {
            url.origin().ascii_serialization() == format!("https://{}", self.host)
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
                && matches!(url.path(), "/rest" | "/rest/")
        })
    }
    fn auth(&self) -> Result<oauth::Client> {
        oauth::Client::new(self.region, &self.id, &self.secret).map_err(|_| "invalid client setup")
    }
    fn handler(&self) -> String {
        format!("{}/events", self.origin)
    }
    fn region_matches(&self, r: Region) -> bool {
        matches!(
            (self.region, r),
            (Region::Ru, Region::Ru) | (Region::Global, Region::Global)
        )
    }
}

struct App {
    cfg: Config,
    vault: Arc<Vault>,
    login: Option<(String, Instant)>,
    blocked: bool,
}
impl App {
    fn begin(&mut self) -> Result<Url> {
        let current = self.vault.read()?;
        if !current.ready || current.removed || current.grant.is_some() || current.member.is_empty()
        {
            return Err("install first, use a fresh grant");
        }
        let state = URL_SAFE_NO_PAD.encode(random::<32>()?);
        let url = self
            .cfg
            .auth()?
            .authorize_url(&format!("https://{}", self.cfg.host), &state, None)
            .map_err(|_| "authorization setup failed")?;
        self.login = Some((state, Instant::now()));
        Ok(url)
    }

    fn consume_code(&mut self, query: &str) -> Result<String> {
        #[derive(serde::Deserialize)]
        struct Callback {
            state: String,
            code: String,
            domain: String,
            member_id: String,
        }
        let data: Callback = serde_urlencoded::from_str(query).map_err(|_| "invalid callback")?;
        let (state, start) = self.login.as_ref().ok_or("start required")?;
        let saved = self.vault.read()?;
        if start.elapsed() > Duration::from_secs(300)
            || data.state != *state
            || data.code.trim().is_empty()
            || saved.removed
            || !saved.ready
            || !data.domain.eq_ignore_ascii_case(&self.cfg.host)
            || data.member_id != saved.member
            || saved.grant.is_some()
        {
            return Err("callback mismatch");
        }
        self.login = None;
        Ok(data.code)
    }

    async fn exchange(&mut self, query: &str) -> Result<()> {
        let code = self.consume_code(query)?;
        let grant = self
            .cfg
            .auth()?
            .exchange_code(&code)
            .await
            .map_err(|_| "code exchange failed")?;
        self.vault.change(|s| {
            if s.member != grant.member_id
                || !self.cfg.matches_endpoint(&grant.client_endpoint)
                || s.removed
                || s.grant.is_some()
            {
                return Err("wrong grant");
            }
            s.grant = Some(grant);
            Ok(())
        })?;
        self.probe().await?;
        println!("PASS L3 exchange and profile");
        Ok(())
    }

    async fn session(&self) -> Result<Session> {
        let current = self.vault.read()?;
        let grant = current.grant.as_ref().ok_or("grant unavailable")?;
        if self.blocked
            || current.removed
            || current.rotating
            || !current.ready
            || !self.cfg.matches_endpoint(&grant.client_endpoint)
            || grant.member_id != current.member
        {
            return Err("inactive or mismatched grant");
        }
        Session::load(self.cfg.auth()?, self.vault.clone())
            .await
            .map_err(|_| "session load failed")
    }

    async fn probe(&self) -> Result<()> {
        let client =
            Client::from_session(self.session().await?).map_err(|_| "REST setup failed")?;
        let id = client
            .user()
            .profile()
            .await
            .map_err(|err| {
                if let Some(api) = err.api() {
                    eprintln!("profile HTTP {}", api.http_status);
                }
                match err.code() {
                    Some("APPLICATION_NOT_FOUND") => "application not found",
                    Some("expired_token") => "access token expired",
                    Some("invalid_token") => "invalid access token",
                    _ => "profile failed",
                }
            })?
            .and_then(|p| p.id)
            .ok_or("profile missing ID")?;
        if self
            .vault
            .read()?
            .grant
            .is_none_or(|pair| pair.user_id != id)
        {
            return Err("wrong profile");
        }
        Ok(())
    }

    async fn page(&self, query: &str, mime: &str, body: &[u8]) -> Result<()> {
        let page = AppRequest::parse(query, mime, body).map_err(|_| "invalid page")?;
        let saved = self.vault.read()?;
        if saved.removed
            || saved.member.is_empty()
            || !page.auth.domain.eq_ignore_ascii_case(&self.cfg.host)
            || page.auth.member_id != saved.member
        {
            return Err("page identity mismatch");
        }
        let checked = Verifier::new(&self.cfg.id)
            .map_err(|_| "setup failed")?
            .verify_page(page)
            .await
            .map_err(|_| "unverified page")?;
        if !checked
            .info()
            .is_some_and(|i| i.installed && self.cfg.region_matches(i.region))
        {
            return Err("incomplete installation or region mismatch");
        }
        if !saved.ready {
            self.vault.change(|s| {
                s.ready = true;
                Ok(())
            })?;
            println!("PASS L4 installation confirmed by page");
        }
        println!("PASS L4 page");
        Ok(())
    }

    async fn event(&mut self, mime: &str, body: &[u8]) -> Result<()> {
        let event = AppEvent::parse(mime, body).map_err(|_| "invalid event")?;
        let saved = self.vault.read()?;
        if saved.removed
            || (!event.auth.domain.is_empty()
                && !event.auth.domain.eq_ignore_ascii_case(&self.cfg.host))
        {
            return Err("inactive or wrong portal");
        }
        let installation = saved.installation(&self.cfg);
        let checked = Verifier::new(&self.cfg.id)
            .map_err(|_| "setup failed")?
            .verify_event(event, installation.as_ref())
            .await
            .map_err(|_| "unverified event")?;
        let event = checked.get();
        match event.kind() {
            EventKind::Install | EventKind::Update => {
                let next = checked.replacement().ok_or("missing installation")?;
                if !checked
                    .info()
                    .is_some_and(|i| self.cfg.region_matches(i.region))
                    || !next.domain.eq_ignore_ascii_case(&self.cfg.host)
                    || !self.cfg.matches_endpoint(&next.client_endpoint)
                {
                    return Err("installation mismatch");
                }
                if event.kind() == EventKind::Install
                    && installation.is_some()
                    && saved.event_token != next.application_token
                {
                    return Err("unexpected reinstall");
                }
                let ready = checked.info().is_some_and(|i| i.installed);
                self.vault.change(|s| {
                    s.ready = ready;
                    s.member = next.member_id;
                    s.event_token = next.application_token;
                    Ok(())
                })?;
                if !ready {
                    println!(
                        "PENDING L4 {:?}, confirm installation from the app page",
                        event.kind()
                    );
                    return Ok(());
                }
                println!(
                    "PASS L4 {:?}, event token changed={}",
                    event.kind(),
                    saved.event_token != self.vault.read()?.event_token
                );
            }
            EventKind::Uninstall => {
                self.login = None;
                self.blocked = true;
                self.vault.change(|s| {
                    s.remove();
                    Ok(())
                })?;
                println!("PASS L4 uninstall, local grant removed");
            }
            EventKind::Other => {
                if !event.event.eq_ignore_ascii_case("ONAPPTEST") {
                    return Err("unexpected event");
                }
                let marker = event.data["QUERY"]["marker"]
                    .as_str()
                    .ok_or("missing marker")?;
                self.vault.change(|s| {
                    if s.pending.as_deref() != Some(marker) {
                        return Err("unexpected delivery");
                    }
                    s.pending = None;
                    Ok(())
                })?;
                println!("PASS L4 verified ONAPPTEST delivery");
            }
        }
        Ok(())
    }
}

impl App {
    async fn command(&mut self, command: &str) -> Result<()> {
        match command {
            "status" => {
                let s = self.vault.read()?;
                println!(
                    "installed={} grant={} generation={} owned={} pending={} removed={} blocked={}",
                    s.ready && s.installation(&self.cfg).is_some(),
                    s.grant.is_some(),
                    s.generation,
                    s.owned.len(),
                    s.pending.is_some(),
                    s.removed,
                    self.blocked || s.rotating
                );
            }
            "probe" => {
                self.probe().await?;
                println!("PASS profile");
            }
            "probe-v3" => {
                let client = Client::from_session_v3(self.session().await?).map_err(|_| "REST v3 setup failed")?;
                probe_v3(&client).await?;
                println!("PASS OAuth v3 crm.deal.list");
            }
            "refresh" => {
                let session = self.session().await?;
                session
                    .refresh_now()
                    .await
                    .map_err(|_| "rotation unconfirmed, do not repeat")?;
                self.probe().await?;
                println!(
                    "PASS L3 rotated, generation={}",
                    self.vault.read()?.generation
                );
            }
            "app-methods" => {
                let session = self.session().await?;
                let v1 = Client::from_session(session.clone()).map_err(|_| "REST setup failed")?;
                let v3 = Client::from_session_v3(session).map_err(|_| "REST v3 setup failed")?;
                app_methods(&v1, &v3, &format!("{}/app", self.cfg.origin)).await?;
            }
            "bind" | "test" | "unbind" | "unbind-test" | "check-uninstall" => self.subscriptions(command).await?,
            _ => {
                return Err(
                    "commands: status, probe, probe-v3, refresh, app-methods, bind, test, unbind-test, check-uninstall, unbind, quit",
                )
            }
        }
        Ok(())
    }

    async fn subscriptions(&self, command: &str) -> Result<()> {
        if matches!(command, "unbind-test" | "unbind") && self.vault.read()?.pending.is_some() {
            return Err("test delivery still pending");
        }
        let client =
            Client::from_session(self.session().await?).map_err(|_| "REST setup failed")?;
        let events = client.events();
        let handler = self.cfg.handler();
        let state = self.vault.read()?;
        let user = state.grant.ok_or("grant required")?.user_id;
        let subscriptions = events.get().await.map_err(|_| "cannot list handlers")?;
        if command == "check-uninstall" {
            if state.pending.is_some() {
                return Err("test delivery still pending");
            }
            check_uninstall(&subscriptions, &state.owned, &handler, user)?;
            println!("PASS event.get confirmed update and uninstall handlers, test removed");
            return Ok(());
        }
        if command == "test" {
            let tests: Vec<_> = subscriptions
                .iter()
                .filter(|h| {
                    h.event
                        .as_deref()
                        .is_some_and(|e| e.eq_ignore_ascii_case("ONAPPTEST"))
                })
                .collect();
            if tests.len() != 1
                || tests[0].handler.as_deref() != Some(&handler)
                || tests[0].auth_type != Some(user)
                || !state.owned.iter().any(|e| e == "ONAPPTEST")
                || state.pending.is_some()
            {
                return Err("expected one owned test handler and no pending test");
            }
            let marker = URL_SAFE_NO_PAD.encode(random::<18>()?);
            self.vault.change(|s| {
                s.pending = Some(marker.clone());
                Ok(())
            })?;
            events
                .test(&TestParams::marker(marker))
                .await
                .map_err(|_| "test request unconfirmed, check delivery")?;
            println!("ONAPPTEST queued, awaiting delivery");
            return Ok(());
        }
        for event in EVENTS {
            if !selected_event(command, event) {
                continue;
            }
            let owned = state.owned.iter().any(|e| e == event);
            let matching: Vec<_> = subscriptions
                .iter()
                .filter(|h| {
                    h.event
                        .as_deref()
                        .is_some_and(|e| e.eq_ignore_ascii_case(event))
                        && h.handler.as_deref() == Some(&handler)
                })
                .collect();
            let sub = Subscription::online_for_user(event, handler.clone(), user);
            if command == "bind" {
                if !matching.is_empty() {
                    println!("{event} already registered, owned={owned}");
                    continue;
                }
                if !events
                    .bind(&BindParams::new(sub))
                    .await
                    .map_err(|_| "bind unconfirmed, inspect event.get")?
                {
                    return Err("bind refused");
                }
                if !owned {
                    self.vault.change(|s| {
                        s.owned.push(event.into());
                        Ok(())
                    })?;
                }
                println!("bound {event}");
            } else if owned {
                if matching.len() != 1 || matching[0].auth_type != Some(user) {
                    return Err("changed handler, refusing unbind");
                }
                if events
                    .unbind(&sub)
                    .await
                    .map_err(|_| "unbind unconfirmed")?
                    != 1
                {
                    return Err("unexpected unbind count");
                }
                self.vault.change(|s| {
                    s.owned.retain(|e| e != event);
                    Ok(())
                })?;
                println!("unbound {event}");
            }
        }
        Ok(())
    }
}

// Explicit opt-in only. Do not log the selected ID or persist portal data.
/// Application-only methods: info, options, placements and a REST v3 batch with a Bearer token.
/// Writes one synthetic option per store and one placement, which it removes again.
async fn app_methods(v1: &Client, v3: &Client, handler: &str) -> Result<()> {
    use bitrix24::typed::{
        options::Options,
        placements::{BindParams, ListParams, UnbindParams},
    };
    use serde_json::{json, Value};
    v1.application()
        .info()
        .await
        .map_err(|_| "app.info failed")?;
    println!("PASS app.info with OAuth");
    let marker = URL_SAFE_NO_PAD.encode(random::<9>()?);
    let value = Options::from_iter([("b24rs_acceptance".to_owned(), Value::from(marker.as_str()))]);
    let store = v1.options();
    store
        .app_set(&value)
        .await
        .map_err(|_| "app.option.set failed")?;
    if store
        .app_get(Some("b24rs_acceptance"))
        .await
        .map_err(|_| "app.option.get failed")?
        != value
    {
        return Err("app.option value differs");
    }
    store
        .user_set(&value)
        .await
        .map_err(|_| "user.option.set failed")?;
    if store
        .user_get(Some("b24rs_acceptance"))
        .await
        .map_err(|_| "user.option.get failed")?
        != value
    {
        return Err("user.option value differs");
    }
    println!("PASS app.option and user.option round trip");
    const PLACEMENT: &str = "CRM_DEAL_DETAIL_TAB";
    let places = v1.placements();
    let available = places
        .list(&ListParams {
            scope: Some("crm".into()),
            full: None,
        })
        .await
        .map_err(|_| "placement.list failed")?;
    if !available.iter().any(|p| p == PLACEMENT) {
        return Err("placement.list lacks CRM_DEAL_DETAIL_TAB");
    }
    let mut bind = BindParams::new(PLACEMENT, handler);
    bind.title = Some("SDK acceptance".into());
    places
        .bind(&bind)
        .await
        .map_err(|_| "placement.bind failed")?;
    let bound = |rows: &[bitrix24::typed::placements::Binding]| {
        rows.iter().any(|b| {
            b.placement.as_deref() == Some(PLACEMENT) && b.handler.as_deref() == Some(handler)
        })
    };
    if !bound(&places.get().await.map_err(|_| "placement.get failed")?) {
        return Err("placement.get lacks the new binding");
    }
    let removed = places
        .unbind(&UnbindParams::handler(PLACEMENT, handler))
        .await
        .map_err(|_| "placement.unbind failed")?;
    if removed != 1 || bound(&places.get().await.map_err(|_| "placement.get failed")?) {
        return Err("placement binding not removed");
    }
    println!("PASS placement list, bind, get and unbind");
    let mut batch = bitrix24::BatchV3::new();
    let read = json!({"order": {"id": "asc"}});
    let a = batch
        .add("crm.company.requisite.preset.list", &read)
        .map_err(|_| "batch setup")?;
    let b = batch
        .add("crm.contact.requisite.preset.list", &read)
        .map_err(|_| "batch setup")?;
    let result = v3
        .call_batch_v3(&batch)
        .await
        .map_err(|_| "OAuth v3 batch failed")?;
    if !result.is_complete() || result.get(a).is_err() || result.get(b).is_err() {
        return Err("OAuth v3 batch incomplete");
    }
    println!("PASS OAuth REST v3 batch");
    Ok(())
}

async fn probe_v3(client: &Client) -> Result<()> {
    use bitrix24::typed::restv3::{ListParams, Pagination};
    let page = client
        .with_call_timeout(Duration::from_secs(15))
        .crm()
        .deal_list(&ListParams {
            select: Some(vec!["id".into()]),
            pagination: Some(Pagination {
                page: Some(1),
                limit: Some(1),
                offset: None,
            }),
            ..Default::default()
        })
        .await
        .map_err(|_| "OAuth v3 read failed")?;
    if page.len() > 1 || page.iter().any(|row| row.id.is_none_or(|id| id.get() == 0)) {
        return Err("unexpected deal page");
    }
    Ok(())
}

// This is a read-only checkpoint for a dedicated test application.
fn check_uninstall(
    rows: &[Handler],
    owned: &[String],
    handler: &str,
    user: bitrix24::Id,
) -> Result<()> {
    if rows
        .iter()
        .any(|h| h.event.as_deref().is_none_or(|key| key.trim().is_empty()))
    {
        return Err("incomplete event.get response");
    }
    for event in EVENTS {
        let mut matches = rows.iter().filter(|row| {
            row.event
                .as_deref()
                .is_some_and(|key| key.eq_ignore_ascii_case(event))
        });
        let ours = owned.iter().any(|name| name == event);
        if event == "ONAPPTEST" {
            if ours || matches.next().is_some() {
                return Err("test handler still present");
            }
            continue;
        }
        let Some(row) = matches.next() else {
            return Err("missing lifecycle handler");
        };
        if !ours
            || matches.next().is_some()
            || row.handler.as_deref() != Some(handler)
            || row.auth_type != Some(user)
            || row.event_type != Some(EventType::Online)
        {
            return Err("unexpected lifecycle handler");
        }
    }
    Ok(())
}

fn selected_event(command: &str, event: &str) -> bool {
    match command {
        "bind" => true,
        "unbind-test" => event == "ONAPPTEST",
        "unbind" => event != "ONAPPUNINSTALL",
        _ => false,
    }
}

fn setting(name: &'static str) -> Result<String> {
    env::var(name)
        .ok()
        .filter(|s| !s.trim().is_empty())
        .ok_or(name)
}
fn config() -> Result<(Config, Vec<u8>)> {
    let cfg = Config {
        host: setting("B24_TEST_HOST")?,
        origin: origin(&setting("B24_TEST_CALLBACK_ORIGIN")?)?,
        id: setting("B24_TEST_CLIENT_ID")?,
        secret: setting("B24_TEST_CLIENT_SECRET")?,
        region: match setting("B24_TEST_REGION")?.as_str() {
            "ru" => Region::Ru,
            "global" => Region::Global,
            _ => return Err("expected ru or global"),
        },
    };
    cfg.validate()?;
    let key = STANDARD
        .decode(setting("B24_TEST_VAULT_KEY")?)
        .map_err(|_| "invalid vault key")?;
    if key.len() != 32 {
        return Err("expected 32-byte key");
    }
    Ok((cfg, key))
}

async fn run() -> Result<()> {
    let mode = env::args().nth(1).unwrap_or_else(|| "check".into());
    let (cfg, key) = config()?;
    match mode.as_str() {
        "check" => {
            println!("PASS configuration only, no network or storage");
            return Ok(());
        }
        "serve" | "resume" => (),
        _ => return Err("expected check, serve or resume"),
    }
    let listener = tokio::net::TcpListener::bind(BIND)
        .await
        .map_err(|_| "listener unavailable")?;
    let path = std::path::PathBuf::from("target/b24-app-acceptance.sealed");
    let vault = Arc::new(Vault::open(path, &cfg, &key)?);
    let app = App {
        cfg,
        vault,
        login: None,
        blocked: false,
    };
    let state = app.vault.read()?;
    if state.removed {
        return Err("test completed, use a fresh test directory");
    }
    if mode == "resume" {
        if state.generation == 0 {
            return Err("rotate before resume");
        }
        app.probe().await?;
        println!(
            "PASS L3 restarted, generation={}",
            app.vault.read()?.generation
        );
    }
    server::serve(app, listener).await
}
#[tokio::main]
async fn main() -> std::process::ExitCode {
    match run().await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(reason) => {
            eprintln!("NOT READY: {reason}");
            std::process::ExitCode::FAILURE
        }
    }
}

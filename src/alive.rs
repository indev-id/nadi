//! Tells another service every minute that nadi is still here. When the calls stop, that service raises the alarm:
//! nadi can't report its own server going down.

use crate::app::{App, AppState};
use crate::engine::checks::root_cause;
use crate::error::AppError;
use crate::util::now_ms;
use parking_lot::RwLock;
use serde::Serialize;
use std::time::Duration;
use tokio::sync::Notify;

const EVERY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Alive {
    last: RwLock<Option<Call>>,
    /// The address was changed, so call it now.
    pub changed: Notify,
}

/// How the last call went.
#[derive(Clone, Debug, Serialize)]
pub struct Call {
    pub at: i64,
    pub error: Option<String>,
}

impl App {
    pub fn last_sign_of_life(&self) -> Option<Call> {
        self.alive.last.read().clone()
    }
}

/// An address on this nadi would go silent together with it, exactly when nobody would hear about it.
pub fn validate(app: &App, url: &str) -> Result<(), AppError> {
    if url.is_empty() {
        return Ok(());
    }
    let Some(to) = reqwest::Url::parse(url).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.has_host()) else {
        return Err(AppError::bad("The address to call must start with http:// or https://"));
    };
    let place = |u: &reqwest::Url| (u.host_str().map(str::to_lowercase), u.port_or_known_default());
    let own_name = [app.base_url(), app.public_url()].iter().filter_map(|own| reqwest::Url::parse(own).ok()).any(|own| place(&own) == place(&to));
    let here = matches!(to.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    let listens = |at: &str| at.rsplit_once(':').and_then(|(_, p)| p.parse().ok()) == to.port_or_known_default();
    if own_name || here && (listens(&app.cfg.admin_listen) || app.cfg.public_listen.as_deref().is_some_and(listens)) {
        return Err(AppError::bad("That address belongs to this nadi. Use a service or a nadi on another server, which still runs when this one stops"));
    }
    Ok(())
}

/// One call. The address holds a secret, so errors never repeat it.
pub async fn call(app: &App, url: &str) -> Result<(), String> {
    match app.http.get(url).send().await {
        Ok(r) if r.status().is_success() => Ok(()),
        Ok(r) => Err(format!("It answered HTTP {}", r.status().as_u16())),
        Err(e) if e.is_timeout() => Err("It did not answer in time".into()),
        Err(e) => Err(format!("Could not connect: {}", root_cause(&e.without_url()))),
    }
}

/// Whether nadi can do its work: the database answers and changes are still handled.
async fn working(app: &App) -> bool {
    let asked = app.db.call(|c| Ok(c.query_row("SELECT COUNT(*) FROM channels", [], |r| r.get::<_, i64>(0))?));
    !app.changes.is_closed() && matches!(tokio::time::timeout(Duration::from_secs(20), asked).await, Ok(Ok(_)))
}

pub async fn run(app: AppState) {
    if crate::demo::active() {
        // Nothing is called, but the settings page should look like it is.
        let good = |ago| Some(Call { at: now_ms() - ago, error: None });
        app.elsewhere.pretend(good(4 * 60_000));
        loop {
            *app.alive.last.write() = good(0);
            tokio::time::sleep(EVERY).await;
        }
    }
    loop {
        let url = app.settings.read().heartbeat_url.clone();
        if url.is_empty() {
            *app.alive.last.write() = None;
            app.alive.changed.notified().await;
            continue;
        }
        let res = if working(&app).await { call(&app, &url).await } else { Err("nadi could not reach its database, so it did not call".into()) };
        if let Err(e) = &res {
            tracing::warn!("could not say that nadi is alive: {e}");
        }
        *app.alive.last.write() = Some(Call { at: now_ms(), error: res.err() });
        tokio::select! { _ = tokio::time::sleep(EVERY) => {}, _ = app.alive.changed.notified() => {} }
    }
}

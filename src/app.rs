//! Shared application state.

use crate::db::Db;
use crate::error::AppError;
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::{broadcast, mpsc, oneshot, watch};

pub use crate::engine::state::Live;
use crate::engine::ChangeOp;

pub const DOWN: i8 = 0;
pub const UP: i8 = 1;
pub const PENDING: i8 = 2;
pub const MAINTENANCE: i8 = 3;
pub const UNKNOWN: i8 = -1;
pub const PAUSED: i8 = -2;

pub fn status_label(s: i8) -> &'static str {
    match s {
        DOWN => "down",
        UP => "up",
        PENDING => "pending",
        MAINTENANCE => "maintenance",
        PAUSED => "paused",
        _ => "unknown",
    }
}

#[derive(Clone, Debug)]
pub struct Config {
    /// Admin listener: dashboard, `/api`, `/mcp`. Bind this to a private address.
    pub admin_listen: String,
    /// Public listener: status pages, public JSON, subscriptions, share links, badges, push.
    /// When `None`, the admin listener serves the public routes too (single-port mode).
    pub public_listen: Option<String>,
    pub data_dir: std::path::PathBuf,
    pub base_url: Option<String>,
    pub public_url: Option<String>,
    pub dev_assets: Option<std::path::PathBuf>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub site_name: String,
    /// Where the (private) dashboard is reached — used in alert links.
    pub base_url: String,
    /// Where public status pages are reached — used in subscriber emails and share links.
    pub public_url: String,
    pub auto_incidents: bool,
    /// Repeat the alert of an outage every so many minutes until someone acknowledges it. 0 is off.
    pub remind_every_min: i64,
    /// After so many minutes without a reaction, also alert `escalate_channels`. 0 is off.
    pub escalate_after_min: i64,
    pub escalate_channels: Vec<i64>,
    pub retention_days: i64,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_user: String,
    pub smtp_pass: String,
    pub smtp_from: String,
    /// "starttls" | "tls" | "none"
    pub smtp_security: String,
    /// Site-wide logo and color. Changed through `/api/brand`.
    pub brand: crate::brand::Brand,
    /// True from the moment the first account exists until its owner finishes or skips the setup steps.
    pub setup_pending: bool,
    /// Ask GitHub once a day whether there is a newer release.
    pub check_updates: bool,
    /// The language of status pages that don't choose their own.
    pub language: String,
    /// Called every minute while nadi works, so another service notices when it stops. Empty is off.
    pub heartbeat_url: String,
    /// Another nadi to ask before something counts as down. Empty is off.
    pub location_url: String,
    pub location_name: String,
    pub location_key: String,
    /// The hash of the key with which other nadis may ask this one. Empty is off.
    pub location_for_others: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            site_name: "nadi".into(),
            base_url: String::new(),
            public_url: String::new(),
            auto_incidents: true,
            remind_every_min: 0,
            escalate_after_min: 0,
            escalate_channels: vec![],
            retention_days: 30,
            smtp_host: String::new(),
            smtp_port: 587,
            smtp_user: String::new(),
            smtp_pass: String::new(),
            smtp_from: String::new(),
            smtp_security: "starttls".into(),
            brand: Default::default(),
            setup_pending: false,
            check_updates: true,
            language: "en".into(),
            heartbeat_url: String::new(),
            location_url: String::new(),
            location_name: String::new(),
            location_key: String::new(),
            location_for_others: String::new(),
        }
    }
}

pub enum WriteOp {
    Beat { monitor_id: i64, ts: i64, status: i8, latency_ms: Option<i64>, message: String },
    /// Answered once everything sent before it is stored.
    Flush(oneshot::Sender<()>),
}

pub struct App {
    pub db: Db,
    pub cfg: Config,
    pub settings: RwLock<Settings>,
    pub saving: tokio::sync::Mutex<()>,
    pub live: RwLock<HashMap<i64, Live>>,
    /// Running monitors. Dropping an entry stops that monitor between two checks.
    pub tasks: Mutex<HashMap<i64, oneshot::Sender<()>>>,
    /// Held while a monitor is (re)started, so two edits at once can't leave the older one running.
    pub reloading: tokio::sync::Mutex<()>,
    pub maintenance: RwLock<HashSet<i64>>,
    pub events: broadcast::Sender<Arc<str>>,
    pub writer: mpsc::Sender<WriteOp>,
    pub changes: mpsc::UnboundedSender<ChangeOp>,
    /// For addresses the team chose.
    pub http: reqwest::Client,
    /// For addresses that strangers chose.
    pub outside: reqwest::Client,
    pub outbox: crate::notify::Outbox,
    pub pages: crate::public::PageCache,
    pub updates: crate::updates::Updates,
    pub alive: crate::alive::Alive,
    pub elsewhere: crate::elsewhere::Elsewhere,
    pub started_at: i64,
    /// Turns true when nadi is asked to stop.
    pub stopping: watch::Sender<bool>,
}

pub type AppState = Arc<App>;

impl App {
    pub fn base_url(&self) -> String {
        let s = self.settings.read().base_url.trim().trim_end_matches('/').to_string();
        if !s.is_empty() {
            return s;
        }
        if let Some(b) = &self.cfg.base_url {
            return b.trim_end_matches('/').to_string();
        }
        format!("http://{}", crate::util::reachable(&self.cfg.admin_listen, "localhost"))
    }

    pub fn public_url(&self) -> String {
        let s = self.settings.read().public_url.trim().trim_end_matches('/').to_string();
        if !s.is_empty() {
            return s;
        }
        if let Some(b) = &self.cfg.public_url {
            return b.trim_end_matches('/').to_string();
        }
        match &self.cfg.public_listen {
            Some(l) => format!("http://{}", crate::util::reachable(l, "localhost")),
            None => self.base_url(),
        }
    }

    /// The public address, if it is a real name. Without one nadi only knows its own IP address or localhost,
    /// and telling search engines that would do harm.
    pub fn public_name(&self) -> Option<String> {
        let url = self.public_url();
        let host = reqwest::Url::parse(&url).ok()?.host_str()?.to_string();
        let named = host.contains('.') && !host.ends_with(".localhost") && host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_err();
        named.then_some(url)
    }

    pub fn site_name(&self) -> String {
        self.settings.read().site_name.clone()
    }

    /// Publish a realtime event to connected dashboards (SSE).
    pub fn emit(&self, value: serde_json::Value) {
        if value["type"] != "beat" {
            self.pages.clear();
        }
        if self.events.receiver_count() > 0 {
            let _ = self.events.send(Arc::from(value.to_string()));
        }
    }

    /// Change settings and store them. One change at a time, so two people saving can't undo each other.
    pub async fn update_settings(&self, change: impl FnOnce(&mut Settings) -> Result<(), AppError>) -> Result<(), AppError> {
        let _one_at_a_time = self.saving.lock().await;
        let mut s = self.settings.read().clone();
        change(&mut s)?;
        let json = serde_json::to_string(&s)?;
        self.db
            .call(move |c| {
                c.execute(
                    "INSERT INTO settings(key,value) VALUES('app',?) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                    [json],
                )?;
                Ok(())
            })
            .await?;
        *self.settings.write() = s;
        self.pages.clear();
        Ok(())
    }
}

pub fn load_settings(db: &Db) -> anyhow::Result<Settings> {
    let conn = db.0.get()?;
    let v: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE key='app'", [], |r| r.get(0))
        .ok();
    Ok(v.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default())
}

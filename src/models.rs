//! Row types shared by the API, the engine and MCP.

use crate::error::AppError;
use rusqlite::{Connection, Row};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

pub const MONITOR_KINDS: &[&str] = &["http", "keyword", "json", "tls", "domain", "tcp", "ping", "dns", "push"];

#[derive(Clone, Debug, Serialize)]
pub struct Monitor {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub target: String,
    pub interval_s: i64,
    pub timeout_s: i64,
    pub retries: i64,
    pub config: Value,
    pub paused: bool,
    pub group_name: String,
    pub share_token: Option<String>,
    pub push_token: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
    pub channel_ids: Vec<i64>,
}

pub const MONITOR_COLS: &str =
    "id,name,kind,target,interval_s,timeout_s,retries,config,paused,group_name,share_token,push_token,created_at,updated_at";

impl Monitor {
    pub fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Monitor {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: r.get(2)?,
            target: r.get(3)?,
            interval_s: r.get(4)?,
            timeout_s: r.get(5)?,
            retries: r.get(6)?,
            config: serde_json::from_str(&r.get::<_, String>(7)?).unwrap_or(Value::Object(Default::default())),
            paused: r.get(8)?,
            group_name: r.get(9)?,
            share_token: r.get(10)?,
            push_token: r.get(11)?,
            created_at: r.get(12)?,
            updated_at: r.get(13)?,
            channel_ids: vec![],
        })
    }

    pub fn load(c: &Connection, id: i64) -> Result<Monitor, AppError> {
        let mut m = c.query_row(&format!("SELECT {MONITOR_COLS} FROM monitors WHERE id=?"), [id], Monitor::from_row)?;
        m.channel_ids = channel_ids_for(c, id)?;
        Ok(m)
    }

    pub fn load_all(c: &Connection) -> Result<Vec<Monitor>, AppError> {
        let mut st = c.prepare_cached(&format!("SELECT {MONITOR_COLS} FROM monitors ORDER BY group_name, name COLLATE NOCASE"))?;
        let mut list: Vec<Monitor> = st.query_map([], Monitor::from_row)?.collect::<Result<_, _>>()?;
        let mut st = c.prepare_cached("SELECT monitor_id, channel_id FROM monitor_channels")?;
        let mut links = grouped(st.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?)?;
        for m in list.iter_mut() {
            m.channel_ids = links.remove(&m.id).unwrap_or_default();
        }
        Ok(list)
    }

    pub fn cfg_str(&self, key: &str) -> Option<&str> {
        self.config.get(key).and_then(|v| v.as_str()).filter(|s| !s.is_empty())
    }
    pub fn cfg_bool(&self, key: &str, default: bool) -> bool {
        self.config.get(key).and_then(|v| v.as_bool()).unwrap_or(default)
    }
    pub fn cfg_i64(&self, key: &str) -> Option<i64> {
        self.config.get(key).and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
    }

    /// What only people who can edit monitors may see: credentials, and the address that can report "all good".
    pub fn hide_secrets(&mut self) {
        if let Some(c) = self.config.as_object_mut() {
            c.retain(|k, _| !matches!(k.as_str(), "auth_user" | "auth_pass" | "headers" | "body"));
        }
        self.push_token = None;
        self.target = self.display_target();
    }

    /// Small public-safe summary used in alerts and public JSON.
    pub fn summary(&self) -> Value {
        serde_json::json!({ "id": self.id, "name": self.name, "kind": self.kind, "target": self.display_target(), "group": self.group_name })
    }

    pub fn display_target(&self) -> String {
        match self.kind.as_str() {
            "push" => "push heartbeat".into(),
            // Credentials can be part of an address, as in https://user:secret@example.com.
            _ => match reqwest::Url::parse(&self.target) {
                Ok(mut u) if !u.username().is_empty() || u.password().is_some() => {
                    let _ = (u.set_username(""), u.set_password(None));
                    u.to_string()
                }
                _ => self.target.clone(),
            },
        }
    }
}

/// Turns (owner, item) rows into a list of items per owner.
fn grouped(rows: impl Iterator<Item = rusqlite::Result<(i64, i64)>>) -> rusqlite::Result<HashMap<i64, Vec<i64>>> {
    let mut out: HashMap<i64, Vec<i64>> = HashMap::new();
    for row in rows {
        let (owner, item) = row?;
        out.entry(owner).or_default().push(item);
    }
    Ok(out)
}

pub fn channel_ids_for(c: &Connection, monitor_id: i64) -> Result<Vec<i64>, AppError> {
    let mut st = c.prepare_cached("SELECT channel_id FROM monitor_channels WHERE monitor_id=?")?;
    let v = st.query_map([monitor_id], |r| r.get(0))?.collect::<Result<_, _>>()?;
    Ok(v)
}

#[derive(Clone, Debug, Deserialize)]
pub struct MonitorInput {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub target: String,
    #[serde(default = "d_interval")]
    pub interval_s: i64,
    #[serde(default = "d_timeout")]
    pub timeout_s: i64,
    #[serde(default = "d_retries")]
    pub retries: i64,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub group_name: String,
    #[serde(default)]
    pub channel_ids: Option<Vec<i64>>,
    #[serde(default)]
    pub paused: Option<bool>,
}
fn d_interval() -> i64 {
    60
}
fn d_timeout() -> i64 {
    10
}
fn d_retries() -> i64 {
    1
}

impl MonitorInput {
    pub fn validate(&mut self) -> Result<(), AppError> {
        self.name = self.name.trim().to_string();
        self.target = self.target.trim().to_string();
        if self.name.is_empty() {
            return Err(AppError::bad("Name is required"));
        }
        if self.name.chars().count() > 200 {
            return Err(AppError::bad("Keep the name under 200 characters"));
        }
        if !MONITOR_KINDS.contains(&self.kind.as_str()) {
            return Err(AppError::bad(format!("Unknown monitor type '{}'", self.kind)));
        }
        if !self.config.is_object() {
            self.config = Value::Object(Default::default());
        }
        match self.kind.as_str() {
            "http" | "keyword" | "json" => {
                if !(self.target.starts_with("http://") || self.target.starts_with("https://")) {
                    return Err(AppError::bad("URL must start with http:// or https://"));
                }
                reqwest::Url::parse(&self.target).map_err(|_| AppError::bad("That URL doesn't look valid"))?;
                if self.kind == "keyword" && self.config.get("keyword").and_then(|v| v.as_str()).unwrap_or("").is_empty() {
                    return Err(AppError::bad("Keyword is required"));
                }
                if self.config["expected_status"].as_str().is_some_and(|s| !crate::engine::checks::valid_status_spec(s)) {
                    return Err(AppError::bad("Write status codes like 200-299, 301 or 4xx, with commas between them"));
                }
                if self.kind == "json" {
                    self.validate_json()?;
                }
            }
            "domain" => {
                self.target = crate::engine::domain::clean(&self.target).ok_or_else(|| AppError::bad("Enter a domain name, such as example.com"))?;
                self.interval_s = self.interval_s.max(3600);
            }
            "tls" => {
                // People paste the address of the website.
                if let Some(rest) = self.target.strip_prefix("https://") {
                    self.target = rest.split(['/', '?', '#']).next().unwrap_or_default().to_string();
                }
                if crate::engine::tls::address(&self.target).is_none() {
                    return Err(AppError::bad("Enter a host, or host:port for another port than 443"));
                }
                if self.config["starttls"].as_str().is_some_and(|s| !crate::engine::tls::UPGRADES.contains(&s)) {
                    return Err(AppError::bad(format!("starttls must be one of {}", crate::engine::tls::UPGRADES.join(", "))));
                }
            }
            "tcp" => {
                let ok = self.target.rsplit_once(':').map(|(h, p)| !h.is_empty() && p.parse::<u16>().is_ok()).unwrap_or(false);
                if !ok {
                    return Err(AppError::bad("Use host:port for TCP monitors"));
                }
            }
            "dns" if self.config["resolver"].as_str().is_some_and(|r| !r.trim().is_empty() && r.trim().parse::<std::net::IpAddr>().is_err()) => {
                return Err(AppError::bad("The DNS server must be an IP address, such as 1.1.1.1"));
            }
            "ping" | "dns" if self.target.is_empty() || self.target.contains('/') => {
                return Err(AppError::bad("Enter a hostname or IP address"));
            }
            _ => {}
        }
        if self.config["second_location"].as_str().is_some_and(|s| !crate::elsewhere::CHOICES.contains(&s)) {
            return Err(AppError::bad(format!("second_location must be one of {}", crate::elsewhere::CHOICES.join(", "))));
        }
        self.interval_s = self.interval_s.clamp(10, 86_400);
        self.timeout_s = self.timeout_s.clamp(1, 120);
        self.retries = self.retries.clamp(0, 10);
        self.group_name = self.group_name.trim().to_string();
        Ok(())
    }

    fn validate_json(&mut self) -> Result<(), AppError> {
        use crate::engine::json_value::{steps, RULES};
        // The API also takes a plain number, true or false.
        if matches!(self.config["json_value"], Value::Number(_) | Value::Bool(_)) {
            self.config["json_value"] = self.config["json_value"].to_string().into();
        }
        let get = |k: &str| self.config[k].as_str().unwrap_or("");
        if steps(get("json_path")).is_none() {
            return Err(AppError::bad("Write the path to the value like data.status or items[0].ok"));
        }
        let rule = if get("json_rule").is_empty() { "equals" } else { get("json_rule") };
        if !RULES.contains(&rule) {
            return Err(AppError::bad(format!("json_rule must be one of {}", RULES.join(", "))));
        }
        let want = get("json_value").trim();
        if rule != "exists" && want.is_empty() {
            return Err(AppError::bad("Enter the value it should be compared with"));
        }
        if matches!(rule, "greater" | "at_least" | "less" | "at_most") && want.parse::<f64>().is_err() {
            return Err(AppError::bad("Enter a number to compare with"));
        }
        Ok(())
    }

    /// A monitor for a single check, which is not stored.
    pub fn unsaved(self) -> Monitor {
        Monitor {
            id: 0,
            name: self.name,
            kind: self.kind,
            target: self.target,
            interval_s: self.interval_s,
            timeout_s: self.timeout_s,
            retries: 0,
            config: self.config,
            paused: false,
            group_name: String::new(),
            share_token: None,
            push_token: None,
            created_at: 0,
            updated_at: 0,
            channel_ids: vec![],
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Channel {
    pub id: i64,
    pub name: String,
    pub kind: String,
    pub config: Value,
    pub is_default: bool,
    pub enabled: bool,
    pub created_at: i64,
}

pub const CHANNEL_COLS: &str = "id,name,kind,config,is_default,enabled,created_at";

impl Channel {
    pub fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Channel {
            id: r.get(0)?,
            name: r.get(1)?,
            kind: r.get(2)?,
            config: serde_json::from_str(&r.get::<_, String>(3)?).unwrap_or(Value::Null),
            is_default: r.get(4)?,
            enabled: r.get(5)?,
            created_at: r.get(6)?,
        })
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Incident {
    pub id: i64,
    pub title: String,
    pub status: String,
    pub severity: String,
    pub visibility: String,
    pub body: String,
    pub source: String,
    pub monitor_id: Option<i64>,
    pub share_token: Option<String>,
    pub acknowledged_by: Option<i64>,
    pub acknowledged_at: Option<i64>,
    pub created_by: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
    pub resolved_at: Option<i64>,
    pub tags: Vec<String>,
    /// Concerns every status page, because no monitor was chosen.
    pub everywhere: bool,
    pub monitor_ids: Vec<i64>,
}

pub const INCIDENT_COLS: &str = "id,title,status,severity,visibility,body,source,monitor_id,share_token,acknowledged_by,acknowledged_at,created_by,created_at,updated_at,resolved_at,tags,everywhere";
pub const INCIDENT_STATUSES: &[&str] = &["investigating", "identified", "monitoring", "resolved"];
pub const SEVERITIES: &[&str] = &["minor", "major", "critical"];

impl Incident {
    pub fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(Incident {
            id: r.get(0)?,
            title: r.get(1)?,
            status: r.get(2)?,
            severity: r.get(3)?,
            visibility: r.get(4)?,
            body: r.get(5)?,
            source: r.get(6)?,
            monitor_id: r.get(7)?,
            share_token: r.get(8)?,
            acknowledged_by: r.get(9)?,
            acknowledged_at: r.get(10)?,
            created_by: r.get(11)?,
            created_at: r.get(12)?,
            updated_at: r.get(13)?,
            resolved_at: r.get(14)?,
            tags: serde_json::from_str(&r.get::<_, String>(15)?).unwrap_or_default(),
            everywhere: r.get(16)?,
            monitor_ids: vec![],
        })
    }

    pub fn load(c: &Connection, id: i64) -> Result<Incident, AppError> {
        let mut i = c.query_row(&format!("SELECT {INCIDENT_COLS} FROM incidents WHERE id=?"), [id], Incident::from_row)?;
        let mut st = c.prepare_cached("SELECT monitor_id FROM incident_monitors WHERE incident_id=?")?;
        i.monitor_ids = st.query_map([id], |r| r.get(0))?.collect::<Result<_, _>>()?;
        Ok(i)
    }

    pub fn updates(c: &Connection, id: i64) -> Result<Vec<IncidentUpdate>, AppError> {
        let mut st = c.prepare_cached(
            "SELECT iu.id, iu.status, iu.body, iu.created_at, u.name, iu.internal FROM incident_updates iu LEFT JOIN users u ON u.id=iu.created_by WHERE iu.incident_id=? ORDER BY iu.created_at DESC, iu.id DESC",
        )?;
        let v = st
            .query_map([id], |r| {
                Ok(IncidentUpdate { id: r.get(0)?, status: r.get(1)?, body: r.get(2)?, created_at: r.get(3)?, author: r.get(4)?, internal: r.get(5)? })
            })?
            .collect::<Result<_, _>>()?;
        Ok(v)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct IncidentUpdate {
    pub id: i64,
    pub status: String,
    pub body: String,
    pub created_at: i64,
    pub author: Option<String>,
    /// For the team only, never shown on public pages.
    pub internal: bool,
}

#[derive(Clone, Debug, Serialize)]
pub struct Maintenance {
    pub id: i64,
    pub title: String,
    pub description: String,
    pub starts_at: i64,
    pub ends_at: i64,
    pub notify: bool,
    pub created_at: i64,
    pub monitor_ids: Vec<i64>,
    pub state: &'static str,
}

impl Maintenance {
    pub fn state_at(starts: i64, ends: i64, now: i64) -> &'static str {
        if now < starts {
            "scheduled"
        } else if now < ends {
            "in_progress"
        } else {
            "completed"
        }
    }

    pub fn load_all(c: &Connection) -> Result<Vec<Maintenance>, AppError> {
        Self::between(c, crate::util::now_ms(), i64::MIN, i64::MAX)
    }

    /// Windows that end after `after` and start before `until`, the latest first.
    pub fn between(c: &Connection, now: i64, after: i64, until: i64) -> Result<Vec<Maintenance>, AppError> {
        let mut st = c.prepare_cached(
            "SELECT id,title,description,starts_at,ends_at,notify,created_at FROM maintenances WHERE ends_at>? AND starts_at<? ORDER BY starts_at DESC",
        )?;
        let mut list: Vec<Maintenance> = st
            .query_map((after, until), |r| {
                let (s, e): (i64, i64) = (r.get(3)?, r.get(4)?);
                Ok(Maintenance {
                    id: r.get(0)?,
                    title: r.get(1)?,
                    description: r.get(2)?,
                    starts_at: s,
                    ends_at: e,
                    notify: r.get(5)?,
                    created_at: r.get(6)?,
                    monitor_ids: vec![],
                    state: Maintenance::state_at(s, e, now),
                })
            })?
            .collect::<Result<_, _>>()?;
        let mut st = c.prepare_cached("SELECT maintenance_id, monitor_id FROM maintenance_monitors WHERE maintenance_id IN (SELECT id FROM maintenances WHERE ends_at>? AND starts_at<?)")?;
        let mut links = grouped(st.query_map((after, until), |r| Ok((r.get(0)?, r.get(1)?)))?)?;
        for m in list.iter_mut() {
            m.monitor_ids = links.remove(&m.id).unwrap_or_default();
        }
        Ok(list)
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct StatusPage {
    pub id: i64,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub is_public: bool,
    pub show_incidents: bool,
    pub allow_subscribe: bool,
    pub footer: String,
    pub created_at: i64,
    /// Overrides of the site-wide branding; empty fields inherit.
    pub brand: crate::brand::Brand,
    /// "en" or "id". Empty follows the site.
    pub language: String,
    /// An extra button at the top, such as "Contact us". Both are empty without one.
    pub button_text: String,
    pub button_url: String,
    pub monitors: Vec<PageMonitor>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PageMonitor {
    pub monitor_id: i64,
    #[serde(default)]
    pub section: String,
}

pub const PAGE_COLS: &str = "id,slug,title,description,is_public,show_incidents,allow_subscribe,footer,created_at,brand,language,button_text,button_url";

impl StatusPage {
    pub fn from_row(r: &Row) -> rusqlite::Result<Self> {
        Ok(StatusPage {
            id: r.get(0)?,
            slug: r.get(1)?,
            title: r.get(2)?,
            description: r.get(3)?,
            is_public: r.get(4)?,
            show_incidents: r.get(5)?,
            allow_subscribe: r.get(6)?,
            footer: r.get(7)?,
            created_at: r.get(8)?,
            brand: crate::brand::Brand::parse(&r.get::<_, String>(9)?),
            language: r.get(10)?,
            button_text: r.get(11)?,
            button_url: r.get(12)?,
            monitors: vec![],
        })
    }

    pub fn with_monitors(mut self, c: &Connection) -> Result<Self, AppError> {
        let mut st = c.prepare_cached("SELECT monitor_id, section FROM status_page_monitors WHERE page_id=? ORDER BY position, rowid")?;
        self.monitors = st
            .query_map([self.id], |r| Ok(PageMonitor { monitor_id: r.get(0)?, section: r.get(1)? }))?
            .collect::<Result<_, _>>()?;
        Ok(self)
    }

    pub fn by_slug(c: &Connection, slug: &str) -> Result<StatusPage, AppError> {
        c.query_row(&format!("SELECT {PAGE_COLS} FROM status_pages WHERE slug=?"), [slug], StatusPage::from_row)?
            .with_monitors(c)
    }
}

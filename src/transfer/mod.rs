//! Export and import of the setup: monitors, notification channels and status pages, as one JSON file.
//!
//! An import only ever adds. What nadi already has stays as it is, so importing a file twice is harmless.

mod formats;

use crate::api::monitors::link_channels;
use crate::app::AppState;
use crate::auth::{CurrentUser, Role};
use crate::brand::Brand;
use crate::db::fresh_id;
use crate::engine;
use crate::error::{ApiResult, AppError};
use crate::models::*;
use crate::notify::channels;
use crate::util::{now_ms, random_token, slugify};
use axum::extract::{Query, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::Json;
use formats::File;
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};

pub const FORMAT_VERSION: i64 = 1;
/// The largest file an import accepts.
pub const MAX_FILE: usize = 10 << 20;
const MAX_MONITORS: usize = 5000;

// ---- export

#[derive(Deserialize)]
pub struct ExportQuery {
    /// With passwords, tokens and notification channels, which are of no use without them.
    #[serde(default)]
    secrets: bool,
}

pub async fn export(State(app): State<AppState>, u: CurrentUser, Query(q): Query<ExportQuery>) -> ApiResult<impl IntoResponse> {
    u.require(Role::Editor)?;
    let file = app.db.call(move |c| export_json(c, q.secrets)).await?;
    let name = format!("attachment; filename=\"nadi-{}.json\"", chrono::Utc::now().format("%Y-%m-%d"));
    Ok((
        [(header::CONTENT_TYPE, "application/json".to_string()), (header::CONTENT_DISPOSITION, name), (header::CACHE_CONTROL, "no-store".into())],
        serde_json::to_string_pretty(&file)?,
    ))
}

fn export_json(c: &Connection, secrets: bool) -> Result<Value, AppError> {
    let mut channels = vec![];
    if secrets {
        for ch in c.prepare(&format!("SELECT {CHANNEL_COLS} FROM channels ORDER BY id"))?.query_map([], Channel::from_row)? {
            let ch = ch?;
            channels.push(json!({ "id": ch.id, "name": ch.name, "kind": ch.kind, "config": ch.config, "is_default": ch.is_default, "enabled": ch.enabled }));
        }
    }
    let mut monitors = vec![];
    for mut m in Monitor::load_all(c)? {
        if !secrets {
            m.hide_secrets();
            if m.kind == "push" {
                m.target.clear();
            }
        }
        let mut v = json!({
            "id": m.id, "name": m.name, "kind": m.kind, "target": m.target, "group_name": m.group_name, "interval_s": m.interval_s,
            "timeout_s": m.timeout_s, "retries": m.retries, "paused": m.paused, "config": m.config,
        });
        if secrets {
            v["channel_ids"] = json!(m.channel_ids);
            if let Some(t) = m.push_token {
                v["push_token"] = t.into();
            }
        }
        monitors.push(v);
    }
    let mut pages = vec![];
    let all: Vec<StatusPage> = c.prepare(&format!("SELECT {PAGE_COLS} FROM status_pages ORDER BY id"))?.query_map([], StatusPage::from_row)?.collect::<Result<_, _>>()?;
    for p in all {
        let p = p.with_monitors(c)?;
        pages.push(json!({
            "slug": p.slug, "title": p.title, "description": p.description, "is_public": p.is_public, "show_incidents": p.show_incidents,
            "allow_subscribe": p.allow_subscribe, "footer": p.footer, "accent": p.brand.accent, "language": p.language,
            "button_text": p.button_text, "button_url": p.button_url, "monitors": p.monitors,
        }));
    }
    Ok(json!({
        "format": "nadi", "version": FORMAT_VERSION, "exported_at": chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        "app_version": env!("CARGO_PKG_VERSION"), "includes_secrets": secrets, "channels": channels, "monitors": monitors, "pages": pages,
    }))
}

// ---- import

#[derive(Deserialize)]
pub struct ImportInput {
    /// The file.
    pub data: Value,
    /// Only say what would happen.
    #[serde(default)]
    pub dry_run: bool,
    /// Add the monitors without starting them, for example to compare with the old tool first.
    #[serde(default)]
    pub paused: bool,
    /// Which rows of the preview to add. Left out = everything that can be added.
    #[serde(default)]
    pub only: Option<Only>,
}

#[derive(Deserialize)]
pub struct Only {
    #[serde(default)]
    monitors: HashSet<usize>,
    #[serde(default)]
    channels: HashSet<usize>,
    #[serde(default)]
    pages: HashSet<usize>,
}

#[derive(Clone, Copy, PartialEq, Debug, Serialize)]
#[serde(rename_all = "lowercase")]
enum Action {
    Add,
    /// nadi already has it.
    Exists,
    Unsupported,
}

/// One row of the preview.
#[derive(Serialize)]
struct Row {
    name: String,
    kind: String,
    detail: String,
    group: String,
    paused: bool,
    action: Action,
    notes: Vec<String>,
    /// The one nadi already has.
    #[serde(skip)]
    id: Option<i64>,
}

#[derive(Default, Serialize)]
struct Plan {
    channels: Vec<Row>,
    monitors: Vec<Row>,
    pages: Vec<Row>,
}

pub async fn import(State(app): State<AppState>, u: CurrentUser, Json(i): Json<ImportInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    // A file can also arrive as text.
    let data = match i.data {
        Value::String(s) => serde_json::from_str(&s).map_err(|e| AppError::bad(format!("This isn't valid JSON: {e}")))?,
        v => v,
    };
    let mut file = formats::read(&data)?;
    if file.monitors.len() > MAX_MONITORS {
        return Err(AppError::bad(format!("A file can have {MAX_MONITORS} monitors at most. This one has {}.", file.monitors.len())));
    }
    let source = file.source;
    if i.dry_run {
        let (plan, notes) = app.db.call(move |c| Ok((plan(c, &mut file)?, file.notes))).await?;
        return Ok(Json(json!({ "source": source, "notes": notes, "plan": plan })));
    }
    let (paused, only) = (i.paused, i.only);
    let done = app
        .db
        .call(move |c| {
            let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let plan = plan(&tx, &mut file)?;
            let done = apply(&tx, file, &plan, only.as_ref(), paused)?;
            tx.commit()?;
            Ok(done)
        })
        .await?;
    engine::start_added(&app, &done.monitors).await;
    app.pages.clear();
    Ok(Json(json!({ "source": source, "added": { "monitors": done.monitors.len(), "channels": done.channels, "pages": done.pages } })))
}

/// Checks everything in the file against the rules for things made by hand, and against what nadi already has.
fn plan(c: &Connection, f: &mut File) -> Result<Plan, AppError> {
    let mut plan = Plan::default();
    let mut st = c.prepare("SELECT id, kind, config FROM channels WHERE name=?")?;
    for ch in &mut f.channels {
        ch.name = ch.name.trim().to_string();
        if ch.name.is_empty() {
            ch.name.clone_from(&ch.kind);
        }
        if ch.problem.is_none() {
            ch.problem = channels::validate(&ch.kind, &ch.config).err().map(|e| format!("Not complete: {e}."));
        }
        let mine: Vec<(i64, String, String)> = st.query_map([&ch.name], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<Result<_, _>>()?;
        let id = mine.into_iter().find(|(_, k, cfg)| *k == ch.kind && serde_json::from_str::<Value>(cfg).is_ok_and(|x| same_config(&x, &ch.config))).map(|x| x.0);
        let mut r = row(&ch.name, &ch.kind, String::new(), &ch.problem, id, ch.notes.clone());
        r.paused = !ch.enabled;
        plan.channels.push(r);
    }

    let mut tokens: HashSet<String> = c.prepare("SELECT push_token FROM monitors WHERE push_token IS NOT NULL")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    let mut here: HashMap<(String, String, String), i64> = HashMap::new();
    let mut st = c.prepare("SELECT id, name, kind, target FROM monitors")?;
    for m in st.query_map([], |r| Ok(((r.get(1)?, r.get(2)?, r.get(3)?), r.get(0)?)))? {
        let (k, id) = m?;
        here.insert(k, id);
    }
    for m in &mut f.monitors {
        if m.problem.is_none() {
            m.problem = m.input.validate().err().map(|e| format!("{}.", e.message().trim_end_matches('.')));
        }
        let i = &m.input;
        let id = here.get(&(i.name.clone(), i.kind.clone(), i.target.clone())).copied();
        if i.kind == "push" && id.is_none() && m.problem.is_none() {
            // Keeping the token means the jobs that report in only need the new host name.
            match &m.push_token {
                Some(t) if usable_token(t) && tokens.insert(t.clone()) => {}
                Some(_) => {
                    m.push_token = None;
                    m.notes.push("Gets a new address. Change it in the job that calls it.".into());
                }
                None => {}
            }
        }
        let shown = Monitor { kind: i.kind.clone(), target: i.target.clone(), ..blank_monitor() }.display_target();
        let mut r = row(&i.name, &i.kind, if i.kind == "push" { String::new() } else { shown }, &m.problem, id, m.notes.clone());
        r.group.clone_from(&i.group_name);
        r.paused = i.paused.unwrap_or(false);
        plan.monitors.push(r);
    }

    let mut slugs: HashSet<String> = HashSet::new();
    for p in &mut f.pages {
        p.title = p.title.trim().to_string();
        p.slug = slugify(if p.slug.is_empty() { &p.title } else { &p.slug });
        let id = c.query_row("SELECT id FROM status_pages WHERE slug=?", [&p.slug], |r| r.get(0)).ok();
        let problem = if p.title.is_empty() || p.slug.is_empty() {
            Some("It has no title.".to_string())
        } else if !slugs.insert(p.slug.clone()) {
            Some("Another page in this file has the same address.".into())
        } else {
            None
        };
        plan.pages.push(row(&p.title, "page", format!("/status/{}", p.slug), &problem, id, vec![]));
    }
    Ok(plan)
}

fn row(name: &str, kind: &str, detail: String, problem: &Option<String>, id: Option<i64>, mut notes: Vec<String>) -> Row {
    let action = match (problem, id) {
        (_, Some(_)) => Action::Exists,
        (Some(_), _) => Action::Unsupported,
        _ => Action::Add,
    };
    if action != Action::Add {
        // Notes say how it would be imported, and it won't be.
        notes = problem.iter().filter(|_| id.is_none()).cloned().collect();
    }
    Row { name: name.into(), kind: kind.into(), detail, group: String::new(), paused: false, action, notes, id }
}

/// A setting that is empty and one that isn't there mean the same.
fn same_config(a: &Value, b: &Value) -> bool {
    let set = |v: &Value| -> Vec<(String, Value)> {
        let mut x: Vec<_> = v.as_object().into_iter().flatten().filter(|(_, v)| !v.is_null() && *v != "").map(|(k, v)| (k.clone(), v.clone())).collect();
        x.sort_by(|a, b| a.0.cmp(&b.0));
        x
    };
    set(a) == set(b)
}

fn usable_token(t: &str) -> bool {
    (10..=128).contains(&t.len()) && t.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn blank_monitor() -> Monitor {
    Monitor {
        id: 0,
        name: String::new(),
        kind: String::new(),
        target: String::new(),
        interval_s: 0,
        timeout_s: 0,
        retries: 0,
        config: Value::Null,
        paused: false,
        group_name: String::new(),
        share_token: None,
        push_token: None,
        created_at: 0,
        updated_at: 0,
        channel_ids: vec![],
    }
}

struct Done {
    monitors: Vec<i64>,
    channels: usize,
    pages: usize,
}

fn apply(c: &Connection, f: File, plan: &Plan, only: Option<&Only>, all_paused: bool) -> Result<Done, AppError> {
    let now = now_ms();
    let wanted = |r: &Row, i: usize, set: fn(&Only) -> &HashSet<usize>| r.action == Action::Add && only.is_none_or(|o| set(o).contains(&i));
    let mut done = Done { monitors: vec![], channels: 0, pages: 0 };

    // From ids in the file to ids here. What was here already keeps its links with what is new.
    let mut channel_ids: HashMap<String, i64> = HashMap::new();
    for (i, (ch, r)) in f.channels.into_iter().zip(&plan.channels).enumerate() {
        let id = if wanted(r, i, |o| &o.channels) {
            let id = fresh_id(c, "channels")?;
            c.execute(
                "INSERT INTO channels(id,name,kind,config,is_default,enabled,created_at) VALUES(?,?,?,?,?,?,?)",
                params![id, ch.name, ch.kind, ch.config.to_string(), ch.is_default, ch.enabled, now],
            )?;
            done.channels += 1;
            Some(id)
        } else {
            r.id
        };
        channel_ids.extend(id.map(|id| (ch.key, id)));
    }

    let mut monitor_ids: HashMap<String, i64> = HashMap::new();
    for (i, (m, r)) in f.monitors.into_iter().zip(&plan.monitors).enumerate() {
        let id = if wanted(r, i, |o| &o.monitors) {
            let id = fresh_id(c, "monitors")?;
            let x = m.input;
            let push = (x.kind == "push").then(|| m.push_token.unwrap_or_else(|| random_token(16)));
            c.execute(
                "INSERT INTO monitors(id,name,kind,target,interval_s,timeout_s,retries,config,paused,group_name,push_token,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
                params![
                    id, x.name, x.kind, x.target, x.interval_s, x.timeout_s, x.retries, x.config.to_string(),
                    all_paused || x.paused.unwrap_or(false), x.group_name, push, now, now
                ],
            )?;
            let links = m.channels.map(|keys| keys.iter().filter_map(|k| channel_ids.get(k)).copied().collect());
            link_channels(c, id, links)?;
            done.monitors.push(id);
            Some(id)
        } else {
            r.id
        };
        if let (Some(id), false) = (id, m.key.is_empty()) {
            monitor_ids.insert(m.key, id);
        }
    }

    for (i, (p, r)) in f.pages.into_iter().zip(&plan.pages).enumerate() {
        if !wanted(r, i, |o| &o.pages) {
            continue;
        }
        let mut brand = Brand { accent: p.accent, ..Brand::default() };
        if brand.clean(c).is_err() {
            brand = Brand::default();
        }
        let button = crate::api::pages::button(&p.button_text, &p.button_url).unwrap_or_default();
        c.execute(
            "INSERT INTO status_pages(slug,title,description,is_public,show_incidents,allow_subscribe,footer,brand,language,button_text,button_url,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
            params![p.slug, p.title, p.description, p.is_public, p.show_incidents, p.allow_subscribe, p.footer, serde_json::to_string(&brand)?, p.language, button.0, button.1, now],
        )?;
        let id = c.last_insert_rowid();
        let shown: Vec<PageMonitor> =
            p.monitors.into_iter().filter_map(|(key, section)| monitor_ids.get(&key).map(|m| PageMonitor { monitor_id: *m, section })).collect();
        crate::api::pages::save_monitors(c, id, &shown)?;
        done.pages += 1;
    }
    Ok(done)
}

#[cfg(test)]
mod tests;

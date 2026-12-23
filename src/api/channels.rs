use crate::app::AppState;
use crate::auth::{CurrentUser, Role};
use crate::db::fresh_id;
use crate::error::{ApiResult, AppError};
use crate::models::{Channel, CHANNEL_COLS};
use crate::notify::{self, channels, template, Alert};
use crate::util::now_ms;
use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

pub async fn list(State(app): State<AppState>, u: CurrentUser) -> ApiResult<Json<Value>> {
    let can_see_secrets = u.role >= Role::Editor;
    let v = app
        .db
        .call(move |c| {
            let mut st = c.prepare(&format!(
                "SELECT {CHANNEL_COLS},
                   (SELECT ok FROM notification_log WHERE channel_id=channels.id ORDER BY ts DESC LIMIT 1),
                   (SELECT ts FROM notification_log WHERE channel_id=channels.id ORDER BY ts DESC LIMIT 1),
                   (SELECT error FROM notification_log WHERE channel_id=channels.id ORDER BY ts DESC LIMIT 1),
                   (SELECT COUNT(*) FROM monitor_channels WHERE channel_id=channels.id),
                   (SELECT COUNT(*) FROM outbox WHERE channel_id=channels.id)
                 FROM channels ORDER BY name COLLATE NOCASE"
            ))?;
            let v: Vec<Value> = st
                .query_map([], |r| {
                    let mut ch = Channel::from_row(r)?;
                    if !can_see_secrets {
                        ch.config = Value::Null;
                    }
                    let last_error = r.get::<_, Option<String>>(9)?.filter(|_| can_see_secrets);
                    Ok(json!({
                        "channel": ch,
                        "last_ok": r.get::<_, Option<bool>>(7)?,
                        "last_at": r.get::<_, Option<i64>>(8)?,
                        "last_error": last_error,
                        "monitor_count": r.get::<_, i64>(10)?,
                        "waiting": r.get::<_, i64>(11)?,
                    }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    let s = app.settings.read();
    // A removed channel may still be in the settings.
    let known = |id: &&i64| v.iter().any(|c| c["channel"]["id"] == **id);
    let reminders = json!({
        "remind_every_min": s.remind_every_min,
        "escalate_after_min": s.escalate_after_min,
        "escalate_channels": s.escalate_channels.iter().filter(known).collect::<Vec<_>>(),
        "auto_incidents": s.auto_incidents,
    });
    Ok(Json(json!({ "channels": v, "kinds": channels::KINDS, "placeholders": template::NAMES, "reminders": reminders })))
}

/// What happens when nobody reacts to an outage.
#[derive(Deserialize)]
pub struct RemindersInput {
    #[serde(default)]
    pub remind_every_min: i64,
    #[serde(default)]
    pub escalate_after_min: i64,
    #[serde(default)]
    pub escalate_channels: Vec<i64>,
}

pub async fn set_reminders(State(app): State<AppState>, u: CurrentUser, Json(i): Json<RemindersInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    if !(0..=1440).contains(&i.remind_every_min) || !(0..=1440).contains(&i.escalate_after_min) {
        return Err(AppError::bad("Choose between 1 minute and 24 hours, or 0 to turn it off"));
    }
    let known: Vec<i64> = app.db.call(|c| Ok(c.prepare("SELECT id FROM channels")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?)).await?;
    let mut to: Vec<i64> = i.escalate_channels.into_iter().filter(|id| known.contains(id)).collect();
    to.sort_unstable();
    to.dedup();
    if i.escalate_after_min > 0 && to.is_empty() {
        return Err(AppError::bad("Choose the channel to alert when nobody reacts"));
    }
    app.update_settings(|s| {
        s.remind_every_min = i.remind_every_min;
        s.escalate_after_min = i.escalate_after_min;
        s.escalate_channels = to;
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ChannelInput {
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub config: Value,
    #[serde(default)]
    pub is_default: bool,
    #[serde(default = "d_true")]
    pub enabled: bool,
    /// When creating: attach this channel to every existing monitor.
    #[serde(default)]
    pub apply_to_all: bool,
}
fn d_true() -> bool {
    true
}

impl ChannelInput {
    fn validate(&mut self) -> ApiResult<()> {
        self.name = self.name.trim().to_string();
        if self.name.is_empty() {
            return Err(AppError::bad("Name is required"));
        }
        if !self.config.is_object() {
            self.config = json!({});
        }
        channels::validate(&self.kind, &self.config).map_err(AppError::BadRequest)
    }
}

pub async fn create(State(app): State<AppState>, u: CurrentUser, Json(mut i): Json<ChannelInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    i.validate()?;
    let now = now_ms();
    let id = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let id = fresh_id(&tx, "channels")?;
            tx.execute(
                "INSERT INTO channels(id,name,kind,config,is_default,enabled,created_at) VALUES(?,?,?,?,?,?,?)",
                rusqlite::params![id, i.name, i.kind, i.config.to_string(), i.is_default, i.enabled, now],
            )?;
            if i.apply_to_all {
                tx.execute("INSERT OR IGNORE INTO monitor_channels(monitor_id,channel_id) SELECT id, ? FROM monitors", [id])?;
            }
            tx.commit()?;
            Ok(id)
        })
        .await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(mut i): Json<ChannelInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    i.validate()?;
    let n = app
        .db
        .call(move |c| {
            Ok(c.execute(
                "UPDATE channels SET name=?, kind=?, config=?, is_default=?, enabled=? WHERE id=?",
                rusqlite::params![i.name, i.kind, i.config.to_string(), i.is_default, i.enabled, id],
            )?)
        })
        .await?;
    if n == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            if tx.execute("DELETE FROM channels WHERE id=?", [id])? == 0 {
                return Err(AppError::NotFound);
            }
            tx.execute("DELETE FROM notification_log WHERE channel_id=?", [id])?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({ "ok": true })))
}

fn test_alert(app: &AppState) -> Alert {
    Alert::new("test", "Test notification from nadi", "If you can read this, the channel is wired up correctly. 🎉", "info")
        .url(app.base_url())
        .monitor(json!({ "id": 0, "name": "Example API", "kind": "http", "target": "https://example.com/health", "group": "" }))
}

pub async fn test_saved(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    let ch = app.db.call(move |c| Ok(c.query_row(&format!("SELECT {CHANNEL_COLS} FROM channels WHERE id=?"), [id], Channel::from_row)?)).await?;
    let res = notify::deliver_now(&app, &ch, &test_alert(&app)).await;
    Ok(Json(json!({ "ok": res.is_ok(), "error": res.err() })))
}

pub async fn test_unsaved(State(app): State<AppState>, u: CurrentUser, Json(mut i): Json<ChannelInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    i.validate()?;
    let ch = Channel { id: 0, name: i.name, kind: i.kind, config: i.config, is_default: false, enabled: true, created_at: 0 };
    let res = channels::deliver(&app, &ch, &test_alert(&app), &[]).await.map_err(|f| f.message);
    Ok(Json(json!({ "ok": res.is_ok(), "error": res.err() })))
}

pub async fn log(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let details = u.role >= Role::Editor;
    let v = app
        .db
        .call(move |c| {
            let mut st = c.prepare("SELECT event, ok, error, ts FROM notification_log WHERE channel_id=? ORDER BY ts DESC LIMIT 30")?;
            let v: Vec<Value> = st
                .query_map([id], |r| Ok(json!({ "event": r.get::<_, String>(0)?, "ok": r.get::<_, bool>(1)?, "error": if details { r.get::<_, String>(2)? } else { String::new() }, "ts": r.get::<_, i64>(3)? })))?
                .collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(json!({ "log": v })))
}

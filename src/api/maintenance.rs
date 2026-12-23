use crate::app::AppState;
use crate::auth::{CurrentUser, Role};
use crate::engine;
use crate::error::{ApiResult, AppError};
use crate::models::Maintenance;
use crate::notify::{self, Alert, Audience};
use crate::util::{fmt_time, now_ms, parse_ts};
use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

pub async fn list_all(app: &AppState) -> ApiResult<Vec<Maintenance>> {
    app.db.call(|c| Maintenance::load_all(c)).await
}

pub async fn list(State(app): State<AppState>, _u: CurrentUser) -> ApiResult<Json<Value>> {
    Ok(Json(json!({ "maintenance": list_all(&app).await? })))
}

#[derive(Deserialize, Clone)]
pub struct MaintenanceInput {
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub starts_at: Value,
    pub ends_at: Value,
    #[serde(default)]
    pub monitor_ids: Vec<i64>,
    #[serde(default = "d_true")]
    pub notify: bool,
}
fn d_true() -> bool {
    true
}

impl MaintenanceInput {
    fn parse(&self) -> ApiResult<(i64, i64)> {
        if self.title.trim().is_empty() {
            return Err(AppError::bad("Title is required"));
        }
        let s = parse_ts(&self.starts_at).ok_or_else(|| AppError::bad("Invalid start time"))?;
        let e = parse_ts(&self.ends_at).ok_or_else(|| AppError::bad("Invalid end time"))?;
        if e <= s {
            return Err(AppError::bad("The window must end after it starts"));
        }
        if self.monitor_ids.is_empty() {
            return Err(AppError::bad("Pick at least one affected monitor"));
        }
        Ok((s, e))
    }
}

fn save_links(c: &rusqlite::Connection, id: i64, monitors: &[i64]) -> Result<(), AppError> {
    c.execute("DELETE FROM maintenance_monitors WHERE maintenance_id=?", [id])?;
    for m in monitors {
        c.execute("INSERT OR IGNORE INTO maintenance_monitors(maintenance_id,monitor_id) SELECT ?,id FROM monitors WHERE id=?", (id, m))?;
    }
    Ok(())
}

pub async fn create_maintenance(app: &AppState, user: &CurrentUser, input: MaintenanceInput) -> ApiResult<i64> {
    user.require(Role::Editor)?;
    let (starts, ends) = input.parse()?;
    let now = now_ms();
    let uid = user.id;
    let inp = input.clone();
    let id = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO maintenances(title,description,starts_at,ends_at,notify,created_by,created_at) VALUES(?,?,?,?,?,?,?)",
                rusqlite::params![inp.title.trim(), inp.description, starts, ends, inp.notify, uid, now],
            )?;
            let id = tx.last_insert_rowid();
            save_links(&tx, id, &inp.monitor_ids)?;
            tx.commit()?;
            Ok(id)
        })
        .await?;
    if input.notify && starts > now {
        let alert = Alert::new(
            "maintenance.scheduled",
            format!("Scheduled maintenance: {}", input.title.trim()),
            format!("From {} to {}. {}", fmt_time(starts), fmt_time(ends), input.description),
            "info",
        )
        .maintenance(json!({ "id": id, "title": input.title, "starts_at": starts, "ends_at": ends, "monitor_ids": input.monitor_ids }))
        .url(format!("{}/maintenance", app.base_url()));
        notify::notify_subscribers(app, Audience::Monitors(&input.monitor_ids), &alert).await;
        notify::send_for_monitors(app, &input.monitor_ids, alert).await;
    }
    engine::refresh_maintenance(app).await;
    app.emit(json!({ "type": "maintenance" }));
    Ok(id)
}

pub async fn create(State(app): State<AppState>, u: CurrentUser, Json(input): Json<MaintenanceInput>) -> ApiResult<Json<Value>> {
    let id = create_maintenance(&app, &u, input).await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(input): Json<MaintenanceInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    let (starts, ends) = input.parse()?;
    let now = now_ms();
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            // Re-arm notifications if the window moved into the future.
            let n = tx.execute(
                "UPDATE maintenances SET title=?, description=?, starts_at=?, ends_at=?, notify=?,
                   notified_start = CASE WHEN ? > ? THEN 0 ELSE notified_start END,
                   notified_end = CASE WHEN ? > ? THEN 0 ELSE notified_end END WHERE id=?",
                rusqlite::params![input.title.trim(), input.description, starts, ends, input.notify, starts, now, ends, now, id],
            )?;
            if n == 0 {
                return Err(AppError::NotFound);
            }
            save_links(&tx, id, &input.monitor_ids)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    engine::refresh_maintenance(&app).await;
    app.emit(json!({ "type": "maintenance" }));
    Ok(Json(json!({ "ok": true })))
}

/// End an in-progress window now.
pub async fn end_now(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    let now = now_ms();
    let n = app.db.call(move |c| Ok(c.execute("UPDATE maintenances SET ends_at=?1 WHERE id=?2 AND starts_at<=?1 AND ends_at>?1", (now, id))?)).await?;
    if n == 0 {
        return Err(AppError::Conflict("This maintenance isn't running".into()));
    }
    engine::refresh_maintenance(&app).await;
    app.emit(json!({ "type": "maintenance" }));
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    if app.db.call(move |c| Ok(c.execute("DELETE FROM maintenances WHERE id=?", [id])?)).await? == 0 {
        return Err(AppError::NotFound);
    }
    engine::refresh_maintenance(&app).await;
    app.emit(json!({ "type": "maintenance" }));
    Ok(Json(json!({ "ok": true })))
}

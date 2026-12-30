use crate::app::*;
use crate::auth::{CurrentUser, Role};
use crate::engine;
use crate::db::fresh_id;
use crate::error::{ApiResult, AppError};
use crate::models::*;
use crate::util::{day_of, now_ms, random_token, DAY_MS};
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use rusqlite::OptionalExtension;
use serde_json::{json, Value};
use std::collections::HashMap;

/// Every monitor with live state and 24h figures, all from memory.
pub async fn overview(app: &AppState, role: Role) -> ApiResult<Value> {
    let monitors = app.db.call(|c| Monitor::load_all(c)).await?;
    let now = now_ms();
    let unknown = Live::default();
    let live = app.live.read();
    let mut summary: HashMap<&str, i64> = HashMap::new();
    let list: Vec<Value> = monitors
        .into_iter()
        .map(|mut m| {
            if role < Role::Editor {
                m.hide_secrets();
            }
            let l = live.get(&m.id).unwrap_or(&unknown);
            let status = if m.paused { PAUSED } else { l.status };
            *summary.entry(status_label(status)).or_default() += 1;
            let (up, down, latency) = l.day.totals(now);
            json!({ "monitor": m, "status": status, "live": l.brief(), "uptime_24h": ratio(up, down), "avg_latency_24h": latency })
        })
        .collect();
    Ok(json!({ "monitors": list, "summary": summary, "total": list.len() }))
}

pub fn ratio(up: i64, down: i64) -> Option<f64> {
    let t = up + down;
    (t > 0).then(|| ((up as f64 / t as f64) * 100_000.0).round() / 1000.0)
}

pub async fn list(State(app): State<AppState>, u: CurrentUser) -> ApiResult<Json<Value>> {
    let mut v = overview(&app, u.role).await?;
    let s = app.settings.read();
    v["second_location"] = json!(if s.location_url.is_empty() { None } else { Some(&s.location_name) });
    Ok(Json(v))
}

/// Just what the menu needs, so an open tab doesn't have to load every monitor to show two numbers.
pub async fn counts(State(app): State<AppState>, _u: CurrentUser) -> ApiResult<Json<Value>> {
    let (status, mut down): (HashMap<i64, i8>, Vec<(i64, i64)>) = {
        let live = app.live.read();
        (live.iter().map(|(id, l)| (*id, l.status)).collect(), live.iter().filter(|(_, l)| l.status == 0).map(|(id, l)| (l.since, *id)).collect())
    };
    // The newest problem first.
    down.sort_unstable_by(|a, b| b.cmp(a));
    let (open, down) = app
        .db
        .call(move |c| {
            let open: i64 = c.query_row("SELECT COUNT(*) FROM incidents WHERE status!='resolved'", [], |r| r.get(0))?;
            let mut st = c.prepare_cached("SELECT name FROM monitors WHERE id=?")?;
            let mut list = vec![];
            for (since, id) in down {
                if let Some(name) = st.query_row([id], |r| r.get::<_, String>(0)).optional()? {
                    list.push(json!({ "id": id, "name": name, "since": since }));
                }
            }
            Ok((open, list))
        })
        .await?;
    Ok(Json(json!({ "status": status, "open_incidents": open, "down": down })))
}

/// 24h aggregates: (ok checks, failed checks, avg latency, min, max).
type H24 = (Option<i64>, Option<i64>, Option<f64>, Option<i64>, Option<i64>);

pub async fn detail_value(app: &AppState, id: i64, role: Role) -> ApiResult<Value> {
    let now = now_ms();
    let today = day_of(now);
    let (mut m, h24, days, events, incidents) = app
        .db
        .call(move |c| {
            let m = Monitor::load(c, id)?;
            let h24: H24 = c.query_row(
                "SELECT SUM(status IN (1,2)), SUM(status=0), AVG(CASE WHEN status=1 THEN latency_ms END), MIN(CASE WHEN status=1 THEN latency_ms END), MAX(CASE WHEN status=1 THEN latency_ms END) FROM heartbeats WHERE monitor_id=? AND ts>=?",
                (id, now - DAY_MS),
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            let mut st = c.prepare_cached("SELECT day, up, down, CAST(latency_sum AS INTEGER), latency_n FROM daily_stats WHERE monitor_id=? AND day>? ORDER BY day")?;
            let days: Vec<(i64, i64, i64, i64, i64)> =
                st.query_map((id, today - 90), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<Result<_, _>>()?;
            let mut st = c.prepare_cached("SELECT ts, status, message FROM monitor_events WHERE monitor_id=? ORDER BY ts DESC LIMIT 25")?;
            let events: Vec<Value> = st
                .query_map([id], |r| Ok(json!({ "t": r.get::<_, i64>(0)?, "s": r.get::<_, i8>(1)?, "msg": r.get::<_, String>(2)? })))?
                .collect::<Result<_, _>>()?;
            let mut st = c.prepare_cached(&format!(
                "SELECT {INCIDENT_COLS} FROM incidents WHERE id IN (SELECT incident_id FROM incident_monitors WHERE monitor_id=?) ORDER BY created_at DESC LIMIT 10"
            ))?;
            let incidents: Vec<Incident> = st.query_map([id], Incident::from_row)?.collect::<Result<_, _>>()?;
            Ok((m, h24, days, events, incidents))
        })
        .await?;
    let window = |n: i64| {
        let (u, d) = days.iter().filter(|x| x.0 > today - n).fold((0, 0), |a, x| (a.0 + x.1, a.1 + x.2));
        ratio(u, d)
    };
    let daily: Vec<Value> = days
        .iter()
        .map(|d| json!({ "day": d.0 * DAY_MS, "uptime": ratio(d.1, d.2), "avg_latency": if d.4 > 0 { Some(d.3 / d.4) } else { None } }))
        .collect();
    let mut l = app.live.read().get(&id).cloned().unwrap_or_default();
    if m.paused {
        l.status = PAUSED;
    }
    if role < Role::Editor {
        m.hide_secrets();
    }
    let share_url = m.share_token.as_ref().map(|t| format!("{}/s/m/{t}", app.public_url()));
    let push_url = m.push_token.as_ref().map(|t| format!("{}/api/push/{t}", app.public_url()));
    let in_maintenance = app.maintenance.read().contains(&id);
    Ok(json!({
        "monitor": m,
        "status": l.status,
        "live": l,
        "in_maintenance": in_maintenance,
        "stats": {
            "uptime_24h": ratio(h24.0.unwrap_or(0), h24.1.unwrap_or(0)),
            "uptime_7d": window(7),
            "uptime_30d": window(30),
            "uptime_90d": window(90),
            "avg_latency_24h": h24.2.map(|v| v.round() as i64),
            "min_latency_24h": h24.3,
            "max_latency_24h": h24.4,
        },
        "daily": daily,
        "events": events,
        "incidents": incidents,
        "share_url": share_url,
        "push_url": push_url,
    }))
}

pub async fn get(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    Ok(Json(detail_value(&app, id, u.role).await?))
}

#[derive(Deserialize)]
pub struct BeatQuery {
    pub hours: Option<i64>,
    pub points: Option<i64>,
}

/// Bucketed heartbeat series for charts: at most `points` buckets over the window.
pub async fn heartbeats(State(app): State<AppState>, _u: CurrentUser, Path(id): Path<i64>, Query(q): Query<BeatQuery>) -> ApiResult<Json<Value>> {
    let hours = q.hours.unwrap_or(24).clamp(1, 24 * 90);
    let points = q.points.unwrap_or(240).clamp(20, 1000);
    let now = now_ms();
    let from = now - hours * 3_600_000;
    let bucket = ((hours * 3_600_000) / points).max(1);
    let rows = app
        .db
        .call(move |c| {
            let mut st = c.prepare_cached(
                "SELECT (ts - ?1) / ?2 AS b, MIN(ts), AVG(CASE WHEN status=1 THEN latency_ms END), SUM(status=0), SUM(status IN (1,2)), MAX(status=3), COUNT(*)
                 FROM heartbeats WHERE monitor_id=?3 AND ts>=?1 GROUP BY b ORDER BY b",
            )?;
            let v: Vec<Value> = st
                .query_map((from, bucket, id), |r| {
                    let down: i64 = r.get(3)?;
                    let maint: i64 = r.get(5)?;
                    let s = if down > 0 { DOWN } else if maint > 0 { MAINTENANCE } else { UP };
                    Ok(json!({ "t": r.get::<_, i64>(1)?, "l": r.get::<_, Option<f64>>(2)?.map(|x| x.round() as i64), "s": s, "down": down, "up": r.get::<_, i64>(4)?, "n": r.get::<_, i64>(6)? }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(json!({ "from": from, "to": now, "bucket_ms": bucket, "points": rows })))
}

/// Sends the alerts of a new monitor to these channels, or to the default ones.
pub fn link_channels(c: &rusqlite::Connection, monitor: i64, channels: Option<Vec<i64>>) -> Result<(), AppError> {
    let channels: Vec<i64> = match channels {
        Some(v) => v,
        None => c.prepare_cached("SELECT id FROM channels WHERE is_default=1")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?,
    };
    for ch in channels {
        c.execute("INSERT OR IGNORE INTO monitor_channels(monitor_id,channel_id) SELECT ?,id FROM channels WHERE id=?", (monitor, ch))?;
    }
    Ok(())
}

pub async fn create_monitor(app: &AppState, mut input: MonitorInput) -> ApiResult<Monitor> {
    input.validate()?;
    let now = now_ms();
    let id = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let push = (input.kind == "push").then(|| random_token(16));
            let id = fresh_id(&tx, "monitors")?;
            tx.execute(
                "INSERT INTO monitors(id,name,kind,target,interval_s,timeout_s,retries,config,paused,group_name,push_token,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?)",
                rusqlite::params![
                    id, input.name, input.kind, input.target, input.interval_s, input.timeout_s, input.retries,
                    input.config.to_string(), input.paused.unwrap_or(false), input.group_name, push, now, now
                ],
            )?;
            link_channels(&tx, id, input.channel_ids)?;
            tx.commit()?;
            Ok(id)
        })
        .await?;
    engine::reload_monitor(app, id).await;
    app.db.call(move |c| Monitor::load(c, id)).await
}

pub async fn create(State(app): State<AppState>, u: CurrentUser, Json(input): Json<MonitorInput>) -> ApiResult<Json<Monitor>> {
    u.require(Role::Editor)?;
    Ok(Json(create_monitor(&app, input).await?))
}

pub async fn update(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(mut input): Json<MonitorInput>) -> ApiResult<Json<Monitor>> {
    u.require(Role::Editor)?;
    input.validate()?;
    let now = now_ms();
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            let existing = Monitor::load(&tx, id)?;
            let push = if input.kind == "push" { existing.push_token.or_else(|| Some(random_token(16))) } else { None };
            tx.execute(
                "UPDATE monitors SET name=?,kind=?,target=?,interval_s=?,timeout_s=?,retries=?,config=?,group_name=?,push_token=?,updated_at=?, paused=COALESCE(?,paused) WHERE id=?",
                rusqlite::params![
                    input.name, input.kind, input.target, input.interval_s, input.timeout_s, input.retries,
                    input.config.to_string(), input.group_name, push, now, input.paused, id
                ],
            )?;
            if let Some(chs) = input.channel_ids {
                tx.execute("DELETE FROM monitor_channels WHERE monitor_id=?", [id])?;
                for ch in chs {
                    tx.execute("INSERT OR IGNORE INTO monitor_channels(monitor_id,channel_id) SELECT ?,id FROM channels WHERE id=?", (id, ch))?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    engine::reload_monitor(&app, id).await;
    Ok(Json(app.db.call(move |c| Monitor::load(c, id)).await?))
}

pub async fn delete(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    let now = now_ms();
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            // Without the monitor nothing would ever close the incident nadi opened for it.
            tx.execute(
                "INSERT INTO incident_updates(incident_id,status,body,created_at) SELECT id,'resolved','Closed because the monitor was deleted.',? FROM incidents WHERE source='auto' AND monitor_id=? AND status!='resolved'",
                (now, id),
            )?;
            tx.execute("UPDATE incidents SET status='resolved', resolved_at=?1, updated_at=?1 WHERE source='auto' AND monitor_id=?2 AND status!='resolved'", (now, id))?;
            let n = tx.execute("DELETE FROM monitors WHERE id=?", [id])?;
            if n == 0 {
                return Err(AppError::NotFound);
            }
            tx.execute("DELETE FROM heartbeats WHERE monitor_id=?", [id])?;
            tx.execute("DELETE FROM daily_stats WHERE monitor_id=?", [id])?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    engine::reload_monitor(&app, id).await;
    Ok(Json(json!({ "ok": true })))
}

pub async fn set_paused(app: &AppState, id: i64, paused: bool) -> ApiResult<()> {
    let now = now_ms();
    let n = app.db.call(move |c| Ok(c.execute("UPDATE monitors SET paused=?, updated_at=? WHERE id=?", (paused, now, id))?)).await?;
    if n == 0 {
        return Err(AppError::NotFound);
    }
    engine::reload_monitor(app, id).await;
    Ok(())
}

pub async fn pause(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    set_paused(&app, id, true).await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn resume(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    set_paused(&app, id, false).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct ShareInput {
    pub enabled: bool,
}

pub async fn share(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(i): Json<ShareInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    let token = i.enabled.then(|| random_token(12));
    let t2 = token.clone();
    let n = app.db.call(move |c| Ok(c.execute("UPDATE monitors SET share_token=? WHERE id=?", (t2, id))?)).await?;
    if n == 0 {
        return Err(AppError::NotFound);
    }
    let url = token.map(|t| format!("{}/s/m/{t}", app.public_url()));
    Ok(Json(json!({ "share_url": url })))
}

/// Run a check right now (used by the "Test" button on the monitor form).
pub async fn test_check(State(_app): State<AppState>, u: CurrentUser, Json(mut input): Json<MonitorInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    input.validate()?;
    if input.kind == "push" {
        return Ok(Json(json!({ "ok": true, "message": "Push monitors wait for your service to call them." })));
    }
    let m = input.unsaved();
    let r = engine::checks::Checker::new(&m).check(&m).await;
    Ok(Json(json!({ "ok": r.ok, "latency_ms": r.latency_ms, "message": r.message, "cert_expires_at": engine::tls::soonest(&r.certs).map(|c| c.expires_at), "certs": r.certs, "domain": r.domain, "unsure": r.unsure })))
}

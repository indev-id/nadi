//! The numbers behind the dashboard's front page that no other endpoint already has.
use super::monitors::ratio;
use crate::app::AppState;
use crate::auth::{CurrentUser, Role};
use crate::engine::state::Day;
use crate::error::ApiResult;
use crate::util::{day_of, now_ms, DAY_MS};
use axum::extract::State;
use axum::Json;
use serde_json::{json, Value};
use std::collections::BTreeMap;

pub async fn get(State(app): State<AppState>, u: CurrentUser) -> ApiResult<Json<Value>> {
    let now = now_ms();
    let details = u.role >= Role::Editor;
    // Average response time of every monitor together, in half-hour steps.
    let mut steps: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
    for s in app.live.read().values().flat_map(|l| l.day.slots(now)) {
        let e = steps.entry(s.at).or_default();
        *e = (e.0 + s.latency_sum, e.1 + i64::from(s.latency_n));
    }
    let latency: Vec<Value> =
        steps.iter().filter(|(_, v)| v.1 > 0).map(|(at, v)| json!({ "t": at * Day::STEP_MS, "l": (v.0 as f64 / v.1 as f64).round() as i64 })).collect();
    let v = app
        .db
        .call(move |c| {
            let today = day_of(now);
            // Every monitor together, one row per day.
            let days: Vec<(i64, i64, i64)> = c
                .prepare_cached("SELECT day, SUM(up), SUM(down) FROM daily_stats WHERE day>? GROUP BY day ORDER BY day")?
                .query_map([today - 30], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<Result<_, _>>()?;
            let (up, down) = days.iter().fold((0, 0), |a, d| (a.0 + d.1, a.1 + d.2));
            let daily: Vec<Value> = days.iter().map(|d| json!({ "day": d.0 * DAY_MS, "uptime": ratio(d.1, d.2) })).collect();

            let events: Vec<Value> = c
                .prepare_cached(
                    "SELECT e.ts, e.status, e.message, m.id, m.name FROM monitor_events e JOIN monitors m ON m.id=e.monitor_id ORDER BY e.ts DESC LIMIT 8",
                )?
                .query_map([], |r| {
                    Ok(json!({ "t": r.get::<_, i64>(0)?, "s": r.get::<_, i8>(1)?, "msg": r.get::<_, String>(2)?, "monitor_id": r.get::<_, i64>(3)?, "monitor": r.get::<_, String>(4)? }))
                })?
                .collect::<Result<_, _>>()?;

            // When incidents opened, so the browser can group them by its own local days.
            let opened: Vec<Value> = c
                .prepare_cached("SELECT created_at, severity FROM incidents WHERE created_at>=? ORDER BY created_at")?
                .query_map([now - 31 * DAY_MS], |r| Ok(json!({ "t": r.get::<_, i64>(0)?, "severity": r.get::<_, String>(1)? })))?
                .collect::<Result<_, _>>()?;
            let mttr: Option<f64> = c.query_row("SELECT AVG(resolved_at-created_at) FROM incidents WHERE resolved_at>=?", [now - 30 * DAY_MS], |r| r.get(0))?;

            // Channels whose latest delivery failed.
            let failing: Vec<Value> = c
                .prepare_cached(
                    "SELECT ch.id, ch.name, l.error FROM channels ch JOIN notification_log l ON l.id=(SELECT id FROM notification_log WHERE channel_id=ch.id ORDER BY ts DESC, id DESC LIMIT 1)
                     WHERE ch.enabled=1 AND l.ok=0 ORDER BY ch.name",
                )?
                .query_map([], |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "error": if details { r.get::<_, String>(2)? } else { String::new() } })))?
                .collect::<Result<_, _>>()?;
            Ok(json!({
                "uptime_30d": ratio(up, down),
                "daily": daily,
                "latency_24h": latency,
                "events": events,
                "incidents_opened": opened,
                "time_to_resolve_ms": mttr.map(|m| m.round() as i64),
                "failing_channels": failing,
            }))
        })
        .await?;
    Ok(Json(v))
}

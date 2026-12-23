use crate::app::AppState;
use crate::auth::{CurrentUser, Role};
use crate::db::placeholders;
use crate::error::{ApiResult, AppError};
use crate::markdown;
use crate::models::*;
use crate::notify::{self, Alert, Audience};
use crate::util::{now_ms, random_token};
use axum::extract::{Path, Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

/// Filters for the incident list. Times are Unix milliseconds and match when the incident was opened.
#[derive(Deserialize, Default, Clone)]
pub struct ListQuery {
    pub status: Option<String>,
    /// Matches the title, report, tags and affected monitors.
    pub q: Option<String>,
    /// One or more tags, separated by commas. An incident matches if it has any of them.
    pub tag: Option<String>,
    pub from: Option<i64>,
    pub to: Option<i64>,
    pub limit: Option<i64>,
}

impl ListQuery {
    /// Everything but the status, so the same filter can also count the tabs.
    fn filter(&self) -> (String, Vec<rusqlite::types::Value>) {
        let (mut sql, mut args) = (String::from("1"), vec![]);
        if let Some(q) = self.q.as_deref().map(str::trim).filter(|q| !q.is_empty()) {
            let like = format!("%{}%", q.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_"));
            sql.push_str(
                " AND (i.title LIKE ? ESCAPE '\\' OR i.body LIKE ? ESCAPE '\\' OR i.tags LIKE ? ESCAPE '\\'
                   OR EXISTS (SELECT 1 FROM incident_monitors im JOIN monitors m ON m.id=im.monitor_id WHERE im.incident_id=i.id AND m.name LIKE ? ESCAPE '\\'))",
            );
            args.extend(vec![rusqlite::types::Value::from(like); 4]);
        }
        let tags = self.tag.as_deref().map(|t| clean_tags(t.split(','))).unwrap_or_default();
        if !tags.is_empty() {
            sql.push_str(&format!(" AND EXISTS (SELECT 1 FROM json_each(i.tags) WHERE value IN {})", placeholders(tags.len())));
            args.extend(tags.into_iter().map(Into::into));
        }
        for (op, ts) in [(">=", self.from), ("<", self.to)] {
            if let Some(ts) = ts {
                sql.push_str(&format!(" AND i.created_at {op} ?"));
                args.push(ts.into());
            }
        }
        (sql, args)
    }
}

/// Tags are lowercase, without `#`, and unique: "#Database" and "database" are the same tag.
fn clean_tags<'a>(tags: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for t in tags {
        let t = t.replace(['#', ','], " ").split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
        let t: String = t.chars().take(32).collect();
        if !t.is_empty() && !out.contains(&t) {
            out.push(t);
        }
    }
    out.truncate(10);
    out
}

pub async fn list_incidents(app: &AppState, q: &ListQuery) -> ApiResult<Vec<Value>> {
    let status = match q.status.as_deref() {
        Some("open") => "i.status!='resolved' AND ",
        Some("resolved") => "i.status='resolved' AND ",
        _ => "",
    };
    let (filter, mut args) = q.filter();
    args.push(q.limit.unwrap_or(100).clamp(1, 500).into());
    let sql = format!(
        "SELECT {cols}, (SELECT COUNT(*) FROM incident_updates WHERE incident_id=i.id),
           (SELECT GROUP_CONCAT(m.name, '||') FROM incident_monitors im JOIN monitors m ON m.id=im.monitor_id WHERE im.incident_id=i.id),
           (SELECT name FROM users WHERE id=i.acknowledged_by)
         FROM incidents i WHERE {status}{filter} ORDER BY i.created_at DESC LIMIT ?",
        cols = INCIDENT_COLS.split(',').map(|c| format!("i.{c}")).collect::<Vec<_>>().join(",")
    );
    app.db
        .call(move |c| {
            let mut st = c.prepare(&sql)?;
            let v = st
                .query_map(rusqlite::params_from_iter(args), |r| {
                    let i = Incident::from_row(r)?;
                    let n: i64 = r.get(17)?;
                    let monitors: Option<String> = r.get(18)?;
                    let ack: Option<String> = r.get(19)?;
                    Ok(json!({
                        "incident": i,
                        "update_count": n,
                        "monitors": monitors.map(|s| s.split("||").map(String::from).collect::<Vec<_>>()).unwrap_or_default(),
                        "acknowledged_by_name": ack,
                    }))
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .await
}

pub async fn list(State(app): State<AppState>, _u: CurrentUser, Query(q): Query<ListQuery>) -> ApiResult<Json<Value>> {
    let v = list_incidents(&app, &q).await?;
    let (filter, args) = q.filter();
    let (open, resolved, tags) = app
        .db
        .call(move |c| {
            let (open, resolved): (i64, i64) = c.query_row(
                &format!("SELECT COALESCE(SUM(i.status!='resolved'),0), COALESCE(SUM(i.status='resolved'),0) FROM incidents i WHERE {filter}"),
                rusqlite::params_from_iter(args),
                |r| Ok((r.get(0)?, r.get(1)?)),
            )?;
            // Every tag in use, most used first.
            let tags: Vec<Value> = c
                .prepare_cached("SELECT value, COUNT(*) n FROM incidents, json_each(incidents.tags) GROUP BY value ORDER BY n DESC, value")?
                .query_map([], |r| Ok(json!({ "name": r.get::<_, String>(0)?, "count": r.get::<_, i64>(1)? })))?
                .collect::<Result<_, _>>()?;
            Ok((open, resolved, tags))
        })
        .await?;
    Ok(Json(json!({ "incidents": v, "counts": { "open": open, "resolved": resolved, "all": open + resolved }, "tags": tags })))
}

pub async fn detail_value(app: &AppState, id: i64) -> ApiResult<Value> {
    let (i, updates, monitors, ack, author, pages) = app
        .db
        .call(move |c| {
            let i = Incident::load(c, id)?;
            let updates = Incident::updates(c, id)?;
            let sql = format!("SELECT id, name FROM monitors WHERE id IN {}", placeholders(i.monitor_ids.len()));
            let monitors: Vec<Value> = c
                .prepare(&sql)?
                .query_map(rusqlite::params_from_iter(i.monitor_ids.iter()), |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)? })))?
                .collect::<Result<_, _>>()?;
            let name = |uid: Option<i64>| -> Option<String> { uid.and_then(|u| c.query_row("SELECT name FROM users WHERE id=?", [u], |r| r.get(0)).ok()) };
            let ack = name(i.acknowledged_by);
            let author = name(i.created_by);
            // Public status pages this incident appears on.
            let sql = format!(
                "SELECT DISTINCT p.slug FROM status_pages p LEFT JOIN status_page_monitors spm ON spm.page_id=p.id WHERE p.is_public=1 AND p.show_incidents=1 AND ({} OR spm.monitor_id IN {})",
                i.everywhere as i64,
                placeholders(i.monitor_ids.len())
            );
            let pages: Vec<String> = c.prepare(&sql)?.query_map(rusqlite::params_from_iter(i.monitor_ids.iter()), |r| r.get(0))?.collect::<Result<_, _>>()?;
            Ok((i, updates, monitors, ack, author, pages))
        })
        .await?;
    let public = app.public_url();
    let updates: Vec<Value> = updates
        .into_iter()
        .map(|u| {
            let html = markdown::render(&u.body);
            let mut v = serde_json::to_value(u).unwrap_or_default();
            v["body_html"] = Value::String(html);
            v
        })
        .collect();
    let public_urls: Vec<String> = if i.visibility == "public" { pages.iter().map(|s| format!("{public}/status/{s}/incidents/{id}")).collect() } else { vec![] };
    Ok(json!({
        "body_html": markdown::render(&i.body),
        "share_url": i.share_token.as_ref().map(|t| format!("{public}/s/i/{t}")),
        "public_urls": public_urls,
        "incident": i,
        "updates": updates,
        "monitors": monitors,
        "acknowledged_by_name": ack,
        "created_by_name": author,
    }))
}

pub async fn get(State(app): State<AppState>, _u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    Ok(Json(detail_value(&app, id).await?))
}

#[derive(Deserialize, Clone)]
pub struct IncidentInput {
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default = "d_status")]
    pub status: String,
    #[serde(default = "d_severity")]
    pub severity: String,
    #[serde(default = "d_visibility")]
    pub visibility: String,
    /// None chosen: the incident concerns every status page. Left out on an update, they stay as they are, like the tags.
    pub monitor_ids: Option<Vec<i64>>,
    pub tags: Option<Vec<String>>,
    #[serde(default = "d_true")]
    pub notify: bool,
}
fn d_status() -> String {
    "investigating".into()
}
fn d_severity() -> String {
    "major".into()
}
fn d_visibility() -> String {
    "internal".into()
}
fn d_true() -> bool {
    true
}

impl IncidentInput {
    fn validate(&mut self) -> ApiResult<()> {
        self.title = self.title.trim().to_string();
        if self.title.is_empty() {
            return Err(AppError::bad("Title is required"));
        }
        if self.title.chars().count() > 300 {
            return Err(AppError::bad("Keep the title under 300 characters"));
        }
        if !INCIDENT_STATUSES.contains(&self.status.as_str()) {
            return Err(AppError::bad("Unknown status"));
        }
        if !SEVERITIES.contains(&self.severity.as_str()) {
            return Err(AppError::bad("Severity must be minor, major or critical"));
        }
        if self.visibility != "public" && self.visibility != "internal" {
            return Err(AppError::bad("Visibility must be public or internal"));
        }
        self.tags = self.tags.take().map(|t| clean_tags(t.iter().map(String::as_str)));
        Ok(())
    }
}

fn tags_json(tags: &Option<Vec<String>>) -> Option<String> {
    tags.as_ref().map(|t| json!(t).to_string())
}

fn opening_line(status: &str) -> &'static str {
    match status {
        "identified" => "The issue has been identified and a fix is being worked on.",
        "monitoring" => "A fix has been implemented and we're monitoring the results.",
        "resolved" => "This incident has been resolved.",
        _ => "We're investigating this issue.",
    }
}

fn severity_level(sev: &str, status: &str) -> &'static str {
    if status == "resolved" {
        "success"
    } else if sev == "critical" {
        "critical"
    } else {
        "warning"
    }
}

fn incident_alert(app: &AppState, event: &str, i: &Incident, title: String, message: String) -> Alert {
    Alert::new(event, title, message, severity_level(&i.severity, &i.status))
        .incident(json!({ "id": i.id, "title": i.title, "status": i.status, "severity": i.severity, "visibility": i.visibility, "tags": i.tags, "monitor_ids": i.monitor_ids }))
        .dedup(format!("nadi-incident-{}", i.id))
        .url(format!("{}/incidents/{}", app.base_url(), i.id))
}

async fn fan_out(app: &AppState, i: &Incident, alert: Alert) {
    if i.visibility == "public" {
        let audience = if i.everywhere { Audience::Everyone } else { Audience::Monitors(&i.monitor_ids) };
        notify::notify_subscribers(app, audience, &alert).await;
    }
    notify::send_for_monitors(app, &i.monitor_ids, alert).await;
}

pub async fn create_incident(app: &AppState, user: &CurrentUser, mut input: IncidentInput) -> ApiResult<Incident> {
    user.require(Role::Editor)?;
    input.validate()?;
    let now = now_ms();
    let uid = user.id;
    let inp = input.clone();
    let id = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let resolved = (inp.status == "resolved").then_some(now);
            let monitors = inp.monitor_ids.unwrap_or_default();
            tx.execute(
                "INSERT INTO incidents(title,status,severity,visibility,body,source,created_by,created_at,updated_at,resolved_at,tags,everywhere) VALUES(?,?,?,?,?,'manual',?,?,?,?,?,?)",
                rusqlite::params![inp.title, inp.status, inp.severity, inp.visibility, inp.body, uid, now, now, resolved, tags_json(&inp.tags).unwrap_or_else(|| "[]".into()), monitors.is_empty()],
            )?;
            let id = tx.last_insert_rowid();
            for m in &monitors {
                tx.execute("INSERT OR IGNORE INTO incident_monitors(incident_id,monitor_id) SELECT ?,id FROM monitors WHERE id=?", (id, m))?;
            }
            tx.execute(
                "INSERT INTO incident_updates(incident_id,status,body,created_by,created_at) VALUES(?,?,?,?,?)",
                (id, &inp.status, opening_line(&inp.status), uid, now),
            )?;
            tx.commit()?;
            Ok(id)
        })
        .await?;
    let i = app.db.call(move |c| Incident::load(c, id)).await?;
    if input.notify {
        let a = incident_alert(app, "incident.created", &i, format!("Incident: {}", i.title), format!("Status: {}. Severity: {}.", i.status, i.severity));
        fan_out(app, &i, a).await;
    }
    app.emit(json!({ "type": "incident", "id": id }));
    Ok(i)
}

pub async fn create(State(app): State<AppState>, u: CurrentUser, Json(input): Json<IncidentInput>) -> ApiResult<Json<Incident>> {
    Ok(Json(create_incident(&app, &u, input).await?))
}

pub async fn update(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(mut input): Json<IncidentInput>) -> ApiResult<Json<Incident>> {
    u.require(Role::Editor)?;
    input.validate()?;
    let now = now_ms();
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            let n = tx.execute(
                "UPDATE incidents SET title=?, body=?, severity=?, visibility=?, tags=COALESCE(?,tags), updated_at=? WHERE id=?",
                rusqlite::params![input.title, input.body, input.severity, input.visibility, tags_json(&input.tags), now, id],
            )?;
            if n == 0 {
                return Err(AppError::NotFound);
            }
            if let Some(monitors) = input.monitor_ids {
                let had: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM incident_monitors WHERE incident_id=?)", [id], |r| r.get(0))?;
                tx.execute("DELETE FROM incident_monitors WHERE incident_id=?", [id])?;
                for m in &monitors {
                    tx.execute("INSERT OR IGNORE INTO incident_monitors(incident_id,monitor_id) SELECT ?,id FROM monitors WHERE id=?", (id, m))?;
                }
                // Nothing chosen before and after is no decision: its monitors may have been deleted.
                if had || !monitors.is_empty() {
                    tx.execute("UPDATE incidents SET everywhere=? WHERE id=?", (monitors.is_empty(), id))?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.emit(json!({ "type": "incident", "id": id }));
    Ok(Json(app.db.call(move |c| Incident::load(c, id)).await?))
}

#[derive(Deserialize)]
pub struct UpdateInput {
    pub status: String,
    #[serde(default)]
    pub body: String,
    #[serde(default = "d_true")]
    pub notify: bool,
}

pub async fn add_update(app: &AppState, user: &CurrentUser, id: i64, input: UpdateInput) -> ApiResult<Incident> {
    user.require(Role::Editor)?;
    if !INCIDENT_STATUSES.contains(&input.status.as_str()) {
        return Err(AppError::bad("Unknown status"));
    }
    if input.body.trim().is_empty() {
        return Err(AppError::bad("Write a short update message"));
    }
    let now = now_ms();
    let uid = user.id;
    let (status, body) = (input.status.clone(), input.body.clone());
    let was_resolved = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let before: Option<i64> = tx.query_row("SELECT resolved_at FROM incidents WHERE id=?", [id], |r| r.get(0))?;
            // A note added later, such as a postmortem, doesn't change when it was resolved.
            let resolved = (status == "resolved").then_some(before.unwrap_or(now));
            tx.execute("UPDATE incidents SET status=?, updated_at=?, resolved_at=? WHERE id=?", rusqlite::params![status, now, resolved, id])?;
            tx.execute("INSERT INTO incident_updates(incident_id,status,body,created_by,created_at) VALUES(?,?,?,?,?)", (id, &status, &body, uid, now))?;
            tx.commit()?;
            Ok(before.is_some())
        })
        .await?;
    let i = app.db.call(move |c| Incident::load(c, id)).await?;
    if input.notify {
        let resolved_now = i.status == "resolved" && !was_resolved;
        let event = if resolved_now { "incident.resolved" } else { "incident.updated" };
        let title = if resolved_now { format!("Resolved: {}", i.title) } else { format!("Update ({}): {}", i.status, i.title) };
        let a = incident_alert(app, event, &i, title, input.body.clone());
        fan_out(app, &i, a).await;
    }
    app.emit(json!({ "type": "incident", "id": id }));
    Ok(i)
}

pub async fn post_update(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(input): Json<UpdateInput>) -> ApiResult<Json<Incident>> {
    Ok(Json(add_update(&app, &u, id, input).await?))
}

pub async fn acknowledge_incident(app: &AppState, user: &CurrentUser, id: i64) -> ApiResult<()> {
    user.require(Role::Editor)?;
    let (now, uid) = (now_ms(), user.id);
    let name = user.name.clone();
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            tx.query_row("SELECT 1 FROM incidents WHERE id=?", [id], |_| Ok(()))?;
            let n = tx.execute("UPDATE incidents SET acknowledged_by=?, acknowledged_at=?, updated_at=? WHERE id=? AND acknowledged_at IS NULL", (uid, now, now, id))?;
            if n > 0 {
                tx.execute(
                    "INSERT INTO incident_updates(incident_id,status,body,created_by,created_at,internal) SELECT id,status,?,?,?,1 FROM incidents WHERE id=?",
                    (format!("Acknowledged by {name}."), uid, now, id),
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.emit(json!({ "type": "incident", "id": id }));
    Ok(())
}

pub async fn ack(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    acknowledge_incident(&app, &u, id).await?;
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
    let n = app.db.call(move |c| Ok(c.execute("UPDATE incidents SET share_token=? WHERE id=?", (t2, id))?)).await?;
    if n == 0 {
        return Err(AppError::NotFound);
    }
    Ok(Json(json!({ "share_url": token.map(|t| format!("{}/s/i/{t}", app.public_url())) })))
}

pub async fn delete(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    let n = app.db.call(move |c| Ok(c.execute("DELETE FROM incidents WHERE id=?", [id])?)).await?;
    if n == 0 {
        return Err(AppError::NotFound);
    }
    app.emit(json!({ "type": "incident", "id": id, "deleted": true }));
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_normalized() {
        assert_eq!(clean_tags(["#Database", "database ", "third  party", "", "#"]), ["database", "third party"]);
        assert_eq!(clean_tags(["x".repeat(50).as_str()])[0].len(), 32);
    }

    #[test]
    fn filters_escape_wildcards_and_match() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE monitors(id INTEGER, name TEXT); CREATE TABLE incident_monitors(incident_id INTEGER, monitor_id INTEGER);
             CREATE TABLE incidents(id INTEGER, title TEXT, body TEXT, tags TEXT, created_at INTEGER);
             INSERT INTO monitors VALUES(1,'Checkout'); INSERT INTO incident_monitors VALUES(2,1);
             INSERT INTO incidents VALUES(1,'Disk at 91%','', '[\"database\"]', 100), (2,'Payments fail','', '[\"network\",\"payments\"]', 200);",
        )
        .unwrap();
        let ids = |q: ListQuery| -> Vec<i64> {
            let (sql, args) = q.filter();
            let mut st = c.prepare(&format!("SELECT i.id FROM incidents i WHERE {sql} ORDER BY i.id")).unwrap();
            let v = st.query_map(rusqlite::params_from_iter(args), |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
            v
        };
        let q = |s: &str| ListQuery { q: Some(s.into()), ..Default::default() };
        assert_eq!(ids(q("91%")), [1]);
        assert_eq!(ids(q("%")), [1]);
        assert_eq!(ids(q("checkout")), [2]);
        assert_eq!(ids(ListQuery { tag: Some("network,database".into()), ..Default::default() }), [1, 2]);
        assert_eq!(ids(ListQuery { tag: Some("pay".into()), ..Default::default() }), Vec::<i64>::new());
        assert_eq!(ids(ListQuery { from: Some(150), to: Some(250), ..Default::default() }), [2]);
    }
}

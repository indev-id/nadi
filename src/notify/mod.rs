//! Alerts: fan-out to notification channels and to status-page subscribers.

pub mod channels;
pub mod email;
pub mod outside;
pub mod template;

use crate::app::AppState;
use crate::brand::Brand;
use crate::db::placeholders;
use crate::error::AppError;
use crate::models::{Channel, CHANNEL_COLS};
use crate::util::{now_ms, DAY_MS};
use futures_util::StreamExt;
use parking_lot::Mutex;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Alert {
    /// monitor.down | monitor.reminder | monitor.up | monitor.cert_expiring | maintenance.scheduled | maintenance.started |
    /// maintenance.completed | incident.created | incident.updated | incident.resolved | test
    pub event: String,
    pub title: String,
    pub message: String,
    /// critical | warning | success | info
    pub severity: String,
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub incident: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub maintenance: Option<Value>,
    pub dedup_key: Option<String>,
    pub timestamp: i64,
}

impl Alert {
    pub fn new(event: &str, title: impl Into<String>, message: impl Into<String>, severity: &str) -> Self {
        Alert {
            event: event.into(),
            title: title.into(),
            message: message.into(),
            severity: severity.into(),
            url: None,
            monitor: None,
            incident: None,
            maintenance: None,
            dedup_key: None,
            timestamp: now_ms(),
        }
    }
    pub fn url(mut self, u: String) -> Self {
        self.url = Some(u);
        self
    }
    pub fn monitor(mut self, v: Value) -> Self {
        self.monitor = Some(v);
        self
    }
    pub fn incident(mut self, v: Value) -> Self {
        self.incident = Some(v);
        self
    }
    pub fn maintenance(mut self, v: Value) -> Self {
        self.maintenance = Some(v);
        self
    }
    pub fn dedup(mut self, key: String) -> Self {
        self.dedup_key = Some(key);
        self
    }

    /// What strangers who subscribed to a status page may read: no targets, errors, tags or dashboard links.
    pub fn public(&self) -> Alert {
        let keep = |v: &Option<Value>, keys: &[&str]| {
            v.as_ref().map(|v| Value::Object(keys.iter().map(|k| (k.to_string(), v[*k].clone())).collect()))
        };
        let message = match self.event.as_str() {
            "monitor.down" => "We noticed a problem with this service and are looking into it.".into(),
            "monitor.up" => "This service is working again.".into(),
            _ => self.message.clone(),
        };
        Alert {
            message,
            url: None,
            monitor: None,
            dedup_key: None,
            incident: keep(&self.incident, &["id", "title", "status", "severity"]),
            maintenance: keep(&self.maintenance, &["id", "title", "starts_at", "ends_at"]),
            ..self.clone()
        }
    }

    pub fn emoji(&self) -> &'static str {
        match self.severity.as_str() {
            "critical" => "🔴",
            "warning" => "🟠",
            "success" => "🟢",
            _ => "🔵",
        }
    }
    pub fn color(&self) -> &'static str {
        match self.severity.as_str() {
            "critical" => "#E5484D",
            "warning" => "#F5A524",
            "success" => "#2BD576",
            _ => "#6E8BFF",
        }
    }
}

/// Why a delivery failed, and whether trying again can help.
#[derive(Clone, Debug)]
pub struct Fail {
    pub message: String,
    /// The other side understood and said no. The same message will get the same answer.
    pub permanent: bool,
    /// How long the other side asked us to wait.
    pub wait: Option<Duration>,
    /// Email recipients that still have to get the message.
    pub only: Vec<String>,
}

impl Fail {
    pub fn new(message: impl Into<String>) -> Self {
        Fail { message: message.into(), permanent: false, wait: None, only: vec![] }
    }
    pub fn permanent(message: impl Into<String>) -> Self {
        Fail { permanent: true, ..Fail::new(message) }
    }
}

/// An alert for one channel. It is also stored until it is delivered or given up, so a restart can't lose it.
struct Letter {
    /// Its row in the outbox. None when the database could not be written: it still has to go out.
    id: Option<i64>,
    alert: Arc<Alert>,
    only: Vec<String>,
}

type Batch = (Vec<Subscriber>, Arc<Alert>);

/// Everything on its way out. Each channel has its own queue, so "down" always arrives before "up"
/// and a slow or broken channel never holds up the others.
#[derive(Default)]
pub struct Outbox {
    channels: Mutex<HashMap<i64, mpsc::Sender<Letter>>>,
    subscribers: Mutex<HashMap<&'static str, mpsc::UnboundedSender<Batch>>>,
    waiting: Arc<AtomicUsize>,
}

impl Outbox {
    /// Give alerts that were raised just before a restart a moment to go out.
    pub async fn drain(&self, limit: Duration) {
        let end = tokio::time::Instant::now() + limit;
        while self.waiting.load(Ordering::Relaxed) > 0 && tokio::time::Instant::now() < end {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    }
}

const RETRY_AFTER_S: [u64; 5] = [3, 15, 60, 180, 600];

/// Store an alert for these channels and queue it.
pub async fn send(app: &AppState, channel_ids: &[i64], alert: Alert) {
    if channel_ids.is_empty() {
        return;
    }
    let (ids, now) = (channel_ids.to_vec(), now_ms());
    let stored = match serde_json::to_string(&alert) {
        Ok(json) => app.db.call(move |c| store(c, &ids, &json, now)).await,
        Err(e) => Err(e.into()),
    };
    let alert = Arc::new(alert);
    let letters = stored.map(|v| v.into_iter().map(|(channel, row)| (channel, Some(row))).collect::<Vec<_>>()).unwrap_or_else(|e| {
        // People still need to hear about it.
        tracing::error!("could not store \"{}\" before sending it: {e}", alert.title);
        channel_ids.iter().map(|id| (*id, None)).collect()
    });
    for (channel, id) in letters {
        enqueue(app, channel, Letter { id, alert: alert.clone(), only: vec![] });
    }
}

/// One row for each channel that exists and is turned on.
fn store(c: &mut Connection, channel_ids: &[i64], alert: &str, now: i64) -> Result<Vec<(i64, i64)>, AppError> {
    let tx = c.transaction()?;
    let mut out = Vec::with_capacity(channel_ids.len());
    {
        let mut st = tx.prepare_cached("INSERT INTO outbox(channel_id,alert,created_at) SELECT id,?,? FROM channels WHERE id=? AND enabled=1")?;
        for id in channel_ids {
            if st.execute((alert, now, id))? > 0 {
                out.push((*id, tx.last_insert_rowid()));
            }
        }
    }
    tx.commit()?;
    Ok(out)
}

fn enqueue(app: &AppState, channel: i64, letter: Letter) {
    let mut queues = app.outbox.channels.lock();
    let queue = queues.entry(channel).or_insert_with(|| {
        let (tx, rx) = mpsc::channel(500);
        tokio::spawn(channel_worker(app.clone(), channel, rx));
        tx
    });
    app.outbox.waiting.fetch_add(1, Ordering::Relaxed);
    if let Err(e) = queue.try_send(letter) {
        app.outbox.waiting.fetch_sub(1, Ordering::Relaxed);
        let letter = e.into_inner();
        tracing::error!(channel, "too many alerts are waiting for this channel, dropped: {}", letter.alert.title);
        let app = app.clone();
        tokio::spawn(async move { forget(&app, letter.id).await });
    }
}

/// Delivered, or given up.
async fn forget(app: &AppState, id: Option<i64>) {
    let Some(id) = id else { return };
    if let Err(e) = app.db.call(move |c| Ok(c.execute("DELETE FROM outbox WHERE id=?", [id])?)).await {
        tracing::warn!("a delivered alert stays in the outbox and may arrive again after a restart: {e}");
    }
}

/// Send what was still waiting when nadi stopped. News from more than a day ago would only confuse.
pub async fn resume(app: &AppState) {
    type Row = (i64, i64, String, String, i64, String);
    let found = app
        .db
        .call(|c| {
            let v = c
                .prepare("SELECT o.id,o.channel_id,o.alert,o.only_to,o.created_at,c.name FROM outbox o JOIN channels c ON c.id=o.channel_id ORDER BY o.id")?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
                .collect::<Result<Vec<Row>, _>>()?;
            Ok(v)
        })
        .await;
    let rows = match found {
        Ok(rows) => rows,
        Err(e) => return tracing::error!("could not read the alerts that were waiting: {e}"),
    };
    if !rows.is_empty() {
        tracing::info!("{} alerts were still waiting when nadi stopped", rows.len());
    }
    for (id, channel, alert, only, created, name) in rows {
        let Ok(alert) = serde_json::from_str::<Alert>(&alert) else {
            forget(app, Some(id)).await;
            continue;
        };
        if created < now_ms() - DAY_MS {
            log(app, Some(channel), name, &alert.event, Some(&"Not sent: nadi was off for more than a day".to_string())).await;
            forget(app, Some(id)).await;
            continue;
        }
        enqueue(app, channel, Letter { id: Some(id), alert: Arc::new(alert), only: serde_json::from_str(&only).unwrap_or_default() });
    }
}

/// Channels attached to any of these monitors, plus the default channels.
pub async fn send_for_monitors(app: &AppState, monitor_ids: &[i64], alert: Alert) {
    for attempt in 1..=3u64 {
        let ids = monitor_ids.to_vec();
        let found = app
            .db
            .call(move |c| {
                let sql = format!(
                    "SELECT id FROM channels WHERE enabled=1 AND (is_default=1 OR id IN (SELECT channel_id FROM monitor_channels WHERE monitor_id IN {}))",
                    placeholders(ids.len())
                );
                let v = c.prepare(&sql)?.query_map(rusqlite::params_from_iter(ids), |r| r.get(0))?.collect::<Result<Vec<i64>, _>>()?;
                Ok(v)
            })
            .await;
        match found {
            Ok(ids) => return send(app, &ids, alert).await,
            Err(e) if attempt == 3 => tracing::error!("could not look up who to alert about \"{}\": {e}", alert.title),
            Err(_) => tokio::time::sleep(Duration::from_millis(500 * attempt)).await,
        }
    }
}

async fn channel_worker(app: AppState, id: i64, mut queue: mpsc::Receiver<Letter>) {
    while let Some(letter) = queue.recv().await {
        deliver_with_retries(&app, id, &letter).await;
        forget(&app, letter.id).await;
        app.outbox.waiting.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn deliver_with_retries(app: &AppState, id: i64, letter: &Letter) {
    let alert = &*letter.alert;
    let mut only = letter.only.clone();
    for attempt in 0.. {
        // Read again every time: a fixed address should help the alerts that are already waiting.
        let ch = app.db.call(move |c| Ok(c.query_row(&format!("SELECT {CHANNEL_COLS} FROM channels WHERE id=?"), [id], Channel::from_row)?)).await;
        let res = match ch {
            Ok(ch) if !ch.enabled => return,
            Ok(ch) => (channels::deliver(app, &ch, alert, &only).await, ch.name),
            Err(AppError::NotFound) => return,
            Err(e) => (Err(Fail { only: only.clone(), ..Fail::new(e.to_string()) }), String::new()),
        };
        let (Err(f), name) = res else {
            return log(app, Some(id), res.1, &alert.event, None).await;
        };
        tracing::warn!(channel = id, attempt = attempt + 1, "notification failed: {}", f.message);
        let wait = match RETRY_AFTER_S.get(attempt) {
            Some(s) if !f.permanent => f.wait.unwrap_or_default().max(Duration::from_secs(*s)).min(Duration::from_secs(900)),
            _ => return log(app, Some(id), name, &alert.event, Some(&f.message)).await,
        };
        if f.only != only {
            // Those who have it already must not get it again after a restart.
            if let (Some(row), Ok(json)) = (letter.id, serde_json::to_string(&f.only)) {
                let _ = app.db.call(move |c| Ok(c.execute("UPDATE outbox SET only_to=? WHERE id=?", (json, row))?)).await;
            }
        }
        only = f.only;
        tokio::time::sleep(wait).await;
    }
}

/// One try, for the Test button.
pub async fn deliver_now(app: &AppState, ch: &Channel, alert: &Alert) -> Result<(), String> {
    let res = channels::deliver(app, ch, alert, &[]).await.map_err(|f| f.message);
    log(app, Some(ch.id), ch.name.clone(), &alert.event, res.as_ref().err()).await;
    res
}

async fn log(app: &AppState, channel_id: Option<i64>, target: String, event: &str, error: Option<&String>) {
    let (event, ok, err) = (event.to_string(), error.is_none(), error.cloned().unwrap_or_default());
    let stored = app
        .db
        .call(move |c| {
            c.execute(
                "INSERT INTO notification_log(channel_id,target,event,ok,error,ts) VALUES(?,?,?,?,?,?)",
                (channel_id, target, event, ok, err, now_ms()),
            )?;
            Ok(())
        })
        .await;
    if let Err(e) = stored {
        tracing::warn!("could not store the delivery log: {e}");
    }
}

// ---------------------------------------------------------------- status page subscribers

struct Subscriber {
    kind: String,
    target: String,
    token: String,
    slug: String,
    page: String,
    brand: Brand,
}

/// Who should hear about something on the public status pages.
pub enum Audience<'a> {
    Monitors(&'a [i64]),
    /// Every public page.
    Everyone,
}

/// Tell the confirmed subscribers of public pages that show any of these monitors.
pub async fn notify_subscribers(app: &AppState, audience: Audience<'_>, alert: &Alert) {
    let (everyone, ids) = match audience {
        Audience::Monitors([]) => return,
        Audience::Monitors(ids) => (false, ids.to_vec()),
        Audience::Everyone => (true, vec![]),
    };
    // A page that doesn't show incidents doesn't announce them either.
    let incident = alert.event.starts_with("incident.");
    let found = app
        .db
        .call(move |c| {
            let sql = format!(
                "SELECT s.kind, s.target, s.token, p.slug, p.title, p.brand FROM subscribers s JOIN status_pages p ON p.id=s.page_id
                 WHERE s.confirmed=1 AND p.is_public=1 AND (p.show_incidents=1 OR {}) AND ({} OR p.id IN (SELECT page_id FROM status_page_monitors WHERE monitor_id IN {}))
                 GROUP BY s.kind, s.target",
                !incident as i64,
                everyone as i64,
                placeholders(ids.len())
            );
            let v = c
                .prepare(&sql)?
                .query_map(rusqlite::params_from_iter(ids), |r| {
                    Ok(Subscriber {
                        kind: r.get(0)?,
                        target: r.get(1)?,
                        token: r.get(2)?,
                        slug: r.get(3)?,
                        page: r.get(4)?,
                        brand: Brand::parse(&r.get::<_, String>(5)?),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            Ok(v)
        })
        .await;
    let (mails, hooks): (Vec<_>, Vec<_>) = match found {
        Ok(subs) => subs.into_iter().partition(|s| s.kind == "email"),
        Err(e) => return tracing::error!("could not look up subscribers: {e}"),
    };
    let alert = Arc::new(alert.public());
    // Mail and webhooks wait separately, so strangers' slow servers can't delay everyone's email.
    for (kind, list) in [("email", mails), ("webhook", hooks)] {
        if list.is_empty() {
            continue;
        }
        app.outbox.waiting.fetch_add(1, Ordering::Relaxed);
        let mut queues = app.outbox.subscribers.lock();
        let queue = queues.entry(kind).or_insert_with(|| {
            let (tx, rx) = mpsc::unbounded_channel();
            tokio::spawn(subscriber_worker(app.clone(), if kind == "email" { 5 } else { 16 }, rx));
            tx
        });
        let _ = queue.send((list, alert.clone()));
    }
}

async fn subscriber_worker(app: AppState, at_once: usize, mut queue: mpsc::UnboundedReceiver<Batch>) {
    while let Some((list, alert)) = queue.recv().await {
        futures_util::stream::iter(list)
            .for_each_concurrent(at_once, |s| {
                let (app, alert) = (&app, &alert);
                async move { tell_subscriber(app, &s, alert).await }
            })
            .await;
        app.outbox.waiting.fetch_sub(1, Ordering::Relaxed);
    }
}

async fn tell_subscriber(app: &AppState, s: &Subscriber, alert: &Alert) {
    let base = app.public_url();
    let page_url = format!("{base}/status/{}", s.slug);
    let unsubscribe = format!("{base}/unsubscribe/{}", s.token);
    let a = alert.clone().url(page_url.clone());
    let mut res = Ok(());
    for attempt in 0..3u64 {
        res = if s.kind == "email" {
            let settings = app.settings.read().clone();
            let html = email::render(&a, &s.page, &s.brand.clone().or(&settings.brand), &base, Some(&unsubscribe));
            let text = format!("{}\n\n{}\n\nStatus page: {page_url}\nUnsubscribe: {unsubscribe}", a.title, a.message);
            let mail = email::Mail { subject: &format!("[{}] {}", s.page, a.title), text: &text, html: &html, unsubscribe: Some(&unsubscribe) };
            email::send(&settings, std::slice::from_ref(&s.target), &mail).await
        } else {
            let body = json!({
                "event": a.event, "title": a.title, "message": a.message, "severity": a.severity, "url": page_url, "timestamp": a.timestamp,
                "incident": a.incident, "maintenance": a.maintenance,
                "status_page": { "title": s.page, "url": page_url }, "unsubscribe_url": unsubscribe,
            });
            outside::post(app, &s.target, &body).await
        };
        match &res {
            Err(f) if !f.permanent && attempt < 2 => tokio::time::sleep(Duration::from_secs(3 + attempt * 20)).await,
            _ => break,
        }
    }
    log(app, None, format!("subscriber:{}", s.target), &a.event, res.err().map(|f| f.message).as_ref()).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_public_never_sees_internal_details() {
        let a = Alert::new("monitor.down", "API is down", "Connection failed: 10.0.0.5 refused", "critical")
            .monitor(json!({ "id": 1, "name": "API", "target": "http://10.0.0.5/?key=SECRET", "group": "Secret group" }))
            .url("http://nadi.internal/monitors/1".into());
        let text = serde_json::to_string(&a.public()).unwrap();
        for secret in ["10.0.0.5", "SECRET", "Secret group", "nadi.internal"] {
            assert!(!text.contains(secret), "{text}");
        }
        assert!(text.contains("API is down"));

        let i = Alert::new("incident.created", "Incident: x", "Status: investigating", "warning")
            .incident(json!({ "id": 1, "title": "x", "status": "investigating", "severity": "major", "tags": ["vendor-y"], "monitor_ids": [7], "visibility": "public" }));
        let v = i.public().incident.unwrap();
        assert_eq!(v, json!({ "id": 1, "title": "x", "status": "investigating", "severity": "major" }));
    }
}

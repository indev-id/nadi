//! Scheduler: one lightweight task per monitor, a batching database writer,
//! state transitions → alerts / auto-incidents, maintenance and retention tickers.

pub mod checks;
pub mod domain;
pub mod json_value;
pub mod state;
pub mod tls;

use crate::app::*;
use crate::error::AppError;
use crate::models::{channel_ids_for, Monitor};
use crate::notify::{self, Alert, Audience};
use crate::util::{day_of, fmt_duration, now_ms, DAY_MS};
use checks::{CheckResult, Checker};
use futures_util::FutureExt;
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;
use domain::Registration;
use state::{Beat, Change, ExpiryWarning, Day, Slot, RECENT_CAP};
use std::collections::{HashMap, HashSet};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, oneshot};

/// Changes worth recording, in the order they happened. One worker handles them, so an outage is always recorded before
/// its recovery, and editing a monitor at the wrong moment can't lose an alert.
pub enum ChangeOp {
    Status { monitor: Arc<Monitor>, at: i64, change: Change, message: String },
    Expiring { monitor: Arc<Monitor>, warning: ExpiryWarning, what: Expiring },
    /// Look for outages nobody reacted to. Handled here, so a reminder can't overtake the recovery.
    Remind,
    Flush(oneshot::Sender<()>),
}

pub enum Expiring {
    Cert(tls::Cert),
    Domain(Registration),
}

/// What the database remembers about a monitor from before a restart.
struct Past {
    beats: Vec<Beat>,
    message: String,
    /// The last time it went down or came back.
    last_change: Option<(i64, i8)>,
    since: Option<i64>,
    day: Vec<Slot>,
}

impl Past {
    fn load(c: &Connection, id: i64, now: i64) -> rusqlite::Result<Self> {
        let mut message = String::new();
        let mut beats: Vec<Beat> = c
            .prepare_cached("SELECT ts,status,latency_ms,message FROM heartbeats WHERE monitor_id=? ORDER BY ts DESC LIMIT ?")?
            .query_map((id, RECENT_CAP as i64), |r| {
                if message.is_empty() {
                    message = r.get(3)?;
                }
                Ok(Beat { t: r.get(0)?, s: r.get(1)?, l: r.get(2)? })
            })?
            .collect::<Result<_, _>>()?;
        beats.reverse();
        let day = c
            .prepare_cached(
                "SELECT ts/?1, SUM(status!=0), SUM(status=0), TOTAL(CASE WHEN status=1 THEN latency_ms END), COUNT(CASE WHEN status=1 THEN latency_ms END)
                 FROM heartbeats WHERE monitor_id=?2 AND ts>=?3 AND status!=3 GROUP BY 1 ORDER BY 1",
            )?
            .query_map((Day::STEP_MS, id, now - DAY_MS), |r| {
                Ok(Slot { at: r.get(0)?, up: r.get(1)?, down: r.get(2)?, latency_sum: r.get::<_, f64>(3)? as i64, latency_n: r.get(4)? })
            })?
            .collect::<Result<_, _>>()?;
        let last_change = c
            .prepare_cached("SELECT ts,status FROM monitor_events WHERE monitor_id=? AND status IN (0,1) ORDER BY ts DESC, id DESC LIMIT 1")?
            .query_row([id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        let since = c.prepare_cached("SELECT MAX(ts) FROM monitor_events WHERE monitor_id=?")?.query_row([id], |r| r.get(0))?;
        Ok(Past { beats, message, last_change, since, day })
    }

    fn into_live(self) -> Live {
        let mut l = Live::default();
        if let Some(last) = self.beats.last() {
            l.status = last.s;
            l.last_check = last.t;
            l.latency_ms = last.l;
            l.message = self.message;
        }
        l.outage = match self.last_change {
            Some((at, DOWN)) => Some(at),
            Some(_) => None,
            None => (l.status == DOWN).then_some(l.last_check),
        };
        l.since = self.since.or(self.beats.first().map(|b| b.t)).unwrap_or(l.since);
        l.recent = self.beats.into();
        l.day = Day::restore(self.day);
        l
    }
}

pub async fn start(app: &AppState) -> anyhow::Result<()> {
    let now = now_ms();
    let monitors = app
        .db
        .call(move |c| {
            let warned: HashMap<i64, (i64, i64)> = c
                .prepare("SELECT id,cert_warned_exp,cert_warned_days FROM monitors WHERE cert_warned_exp IS NOT NULL")?
                .query_map([], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?))))?
                .collect::<Result<_, _>>()?;
            let mut out = Vec::new();
            for m in Monitor::load_all(c)? {
                let mut live = Past::load(c, m.id, now)?.into_live();
                live.expiry_warned = warned.get(&m.id).copied();
                if m.paused {
                    live.status = PAUSED;
                }
                out.push((m, live));
            }
            Ok(out)
        })
        .await
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let mut start = Vec::with_capacity(monitors.len());
    {
        let mut live = app.live.write();
        for (m, l) in monitors {
            live.insert(m.id, l);
            if !m.paused {
                start.push(m);
            }
        }
    }
    refresh_maintenance(app).await;
    for m in start {
        // Spread the checks over the interval, or hundreds of monitors would all fire in the same second, every time.
        let spread = (m.interval_s.clamp(1, 60) * 1000) as u64;
        spawn_monitor(app, m, Duration::from_millis(rand::random::<u64>() % spread));
    }
    Ok(())
}

fn spawn_monitor(app: &AppState, m: Monitor, delay: Duration) {
    let (stop, stopped) = oneshot::channel();
    app.tasks.lock().insert(m.id, stop);
    tokio::spawn(run_monitor(app.clone(), Arc::new(m), delay, stopped));
}

/// Starts monitors that were added together, spread out so they don't all check in the same second.
pub async fn start_added(app: &AppState, ids: &[i64]) {
    let _one_at_a_time = app.reloading.lock().await;
    let ids: std::collections::HashSet<i64> = ids.iter().copied().collect();
    let all = match app.db.call(|c| Monitor::load_all(c)).await {
        Ok(all) => all,
        Err(e) => return tracing::error!("could not start the imported monitors: {e}"),
    };
    let spread = (ids.len() as u64 * 50).clamp(300, 30_000);
    for m in all.into_iter().filter(|m| ids.contains(&m.id)) {
        {
            let mut live = app.live.write();
            let l = live.entry(m.id).or_default();
            l.status = if m.paused { PAUSED } else { UNKNOWN };
            l.since = now_ms();
        }
        if !m.paused {
            spawn_monitor(app, m, Duration::from_millis(rand::random::<u64>() % spread));
        }
    }
    app.emit(json!({ "type": "resync" }));
}

/// Re-read a monitor after it was created, edited, paused or deleted.
pub async fn reload_monitor(app: &AppState, id: i64) {
    let _one_at_a_time = app.reloading.lock().await;
    let found = app.db.call(move |c| Monitor::load(c, id)).await;
    app.tasks.lock().remove(&id);
    match found {
        Ok(m) => {
            {
                let mut live = app.live.write();
                let l = live.entry(id).or_default();
                if m.paused != (l.status == PAUSED) {
                    l.status = if m.paused { PAUSED } else { UNKNOWN };
                    l.since = now_ms();
                    l.fails = 0;
                    l.last_push = None;
                }
            }
            if !m.paused {
                spawn_monitor(app, m, Duration::from_millis(rand::random::<u64>() % 300));
            }
        }
        Err(crate::error::AppError::NotFound) => {
            app.live.write().remove(&id);
        }
        Err(e) => tracing::error!(monitor = id, "could not reload the monitor: {e}"),
    }
    app.emit(json!({ "type": "monitor", "id": id }));
}

async fn run_monitor(app: AppState, m: Arc<Monitor>, delay: Duration, mut stop: oneshot::Receiver<()>) {
    // Only waiting and checking can be interrupted. Once there is a result, it is always handled completely.
    macro_rules! or_stop {
        ($f:expr) => {
            tokio::select! { _ = &mut stop => return, r = $f => r }
        };
    }
    let interval = Duration::from_secs(m.interval_s.max(10) as u64);
    if m.kind == "push" && !crate::demo::active() {
        let started = now_ms();
        let grace_ms = m.cfg_i64("grace_s").unwrap_or(m.interval_s / 2).clamp(5, 7 * 86_400) * 1000;
        loop {
            let last = app.live.read().get(&m.id).and_then(|l| l.last_push).unwrap_or(started);
            let left = last + interval.as_millis() as i64 + grace_ms - now_ms();
            if left > 0 {
                or_stop!(tokio::time::sleep(Duration::from_millis(left as u64)));
                continue;
            }
            // The grace period is the tolerance here, so the first miss is an outage.
            let res = CheckResult::down(format!("No heartbeat received for {}", fmt_duration(now_ms() - last)));
            process_result(&app, &m, res, 0).await;
            or_stop!(tokio::time::sleep(interval));
        }
    }

    // Registries are not made for being asked every few minutes.
    let slowest = Duration::from_secs(if m.kind == "domain" { 1800 } else { 600 });
    or_stop!(tokio::time::sleep(delay));
    let checker = Checker::new(&m);
    // Since when only this server has the problem, and not the second location.
    let mut alone_since = None;
    loop {
        let began = tokio::time::Instant::now();
        // One broken check must not end the monitoring of this service.
        let mut res = or_stop!(AssertUnwindSafe(checker.check(&m)).catch_unwind()).unwrap_or_else(|_| {
            tracing::error!(monitor = m.id, "the check crashed");
            CheckResult::down("nadi could not run this check. Please report it with the server log")
        });
        if res.ok {
            alone_since = None;
        } else if !res.unsure && about_to_alert(&app, &m) {
            or_stop!(crate::elsewhere::second_opinion(&app, &m, &mut res, &mut alone_since));
        }
        let status = process_result(&app, &m, res, m.retries).await;
        // Re-check sooner while we're confirming a failure.
        let wait = if status == Some(PENDING) { (interval / 3).clamp(Duration::from_secs(10), slowest) } else { interval };
        or_stop!(tokio::time::sleep(wait.saturating_sub(began.elapsed()).max(Duration::from_secs(1))));
    }
}

/// How many days before a certificate or domain name expires to say so.
fn warn_days(m: &Monitor) -> i64 {
    if m.kind == "domain" { m.cfg_i64("domain_expiry_days").unwrap_or(30) } else { m.cfg_i64("cert_expiry_days").unwrap_or(14) }
}

/// Whether one more failure would make this an outage.
fn about_to_alert(app: &AppState, m: &Monitor) -> bool {
    !app.maintenance.read().contains(&m.id)
        && app.live.read().get(&m.id).is_some_and(|l| l.status != PAUSED && l.outage.is_none() && i64::from(l.fails) + 1 > m.retries)
}

/// Apply a result: update live state, store it, tell open dashboards, and queue what changed. Returns the new status,
/// or nothing when the monitor was paused or deleted in the meantime.
pub async fn process_result(app: &AppState, m: &Arc<Monitor>, res: CheckResult, retries: i64) -> Option<i8> {
    let now = now_ms();
    let in_maintenance = app.maintenance.read().contains(&m.id);
    let done = {
        let mut live = app.live.write();
        let l = live.get_mut(&m.id).filter(|l| l.status != PAUSED)?;
        let done = l.apply(now, &res, retries, in_maintenance, warn_days(m));
        // Queued under the lock, so two results at once can't swap places.
        if let Some(change) = done.change {
            let _ = app.changes.send(ChangeOp::Status { monitor: m.clone(), at: now, change, message: res.message.clone() });
        }
        done
    };
    let what = tls::soonest(&res.certs).cloned().map(Expiring::Cert).or(res.domain.clone().map(Expiring::Domain));
    if let (Some(warning), Some(what)) = (done.expiry, what) {
        let _ = app.changes.send(ChangeOp::Expiring { monitor: m.clone(), warning, what });
    }
    app.emit(json!({ "type": "beat", "id": m.id, "s": done.status, "l": res.latency_ms, "t": now, "msg": res.message }));
    let _ = app.writer.send(WriteOp::Beat { monitor_id: m.id, ts: now, status: done.status, latency_ms: res.latency_ms, message: res.message }).await;
    Some(done.status)
}

/// Records changes, keeps automatic incidents in step, and sends the alerts.
pub async fn change_loop(app: AppState, mut rx: mpsc::UnboundedReceiver<ChangeOp>) {
    while let Some(op) = rx.recv().await {
        match op {
            ChangeOp::Status { monitor, at, change, message } => on_change(&app, &monitor, at, change, message).await,
            ChangeOp::Expiring { monitor, warning, what } => on_expiring(&app, &monitor, warning, what).await,
            ChangeOp::Remind => remind(&app).await,
            ChangeOp::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

async fn on_expiring(app: &AppState, m: &Monitor, w: ExpiryWarning, what: Expiring) {
    let id = m.id;
    let saved = app
        .db
        .call(move |c| {
            c.execute("UPDATE monitors SET cert_warned_exp=?, cert_warned_days=? WHERE id=?", (w.expires_at, w.level, id))?;
            channel_ids_for(c, id)
        })
        .await;
    let channels = saved.unwrap_or_else(|e| {
        tracing::error!(monitor = id, "could not store the expiry warning: {e}");
        m.channel_ids.clone()
    });
    let when = match w.days_left {
        i64::MIN..=-1 => "has expired".to_string(),
        0 => "expires today".to_string(),
        1 => "expires in 1 day".to_string(),
        n => format!("expires in {n} days"),
    };
    let until = crate::util::fmt_date(w.expires_at);
    let (key, title, message) = match what {
        Expiring::Cert(c) => (
            "cert",
            format!("SSL certificate for {} {when}", m.name),
            format!("The certificate of {} is valid until {until}. It was issued by {}.", c.host, c.issuer),
        ),
        Expiring::Domain(r) => {
            let at = if r.registrar.is_empty() { "your registrar".into() } else { r.registrar };
            ("domain", format!("The domain name {} {when}", m.target), format!("It is registered until {until}. Renew it at {at}, or make sure that it renews by itself."))
        }
    };
    let alert = Alert::new(&format!("monitor.{key}_expiring"), title, message, "warning")
    .monitor(m.summary())
    .dedup(format!("nadi-{key}-{id}"))
    .url(format!("{}/monitors/{id}", app.base_url()));
    notify::send(app, &channels, alert).await;
}

/// The automatic incident a change belongs to, and the channels to alert.
fn store_change(c: &mut Connection, m: &Monitor, at: i64, change: Change, message: &str, auto_incidents: bool) -> Result<(Option<i64>, Vec<i64>), AppError> {
    let tx = c.transaction()?;
    // It may have been deleted since.
    let exists = tx.query_row("SELECT 1 FROM monitors WHERE id=?", [m.id], |_| Ok(())).optional()?.is_some();
    if !exists {
        return Err(AppError::NotFound);
    }
    let (status, note) = match change {
        Change::Down => (DOWN, message),
        Change::Up { .. } => (UP, message),
        Change::MaintenanceStarted => (MAINTENANCE, "Maintenance window started"),
        Change::MaintenanceEnded => (UP, "Maintenance window ended"),
    };
    tx.execute("INSERT INTO monitor_events(monitor_id,ts,status,message) VALUES(?,?,?,?)", (m.id, at, status, note))?;
    let open: Option<i64> = tx
        .query_row(
            "SELECT id FROM incidents WHERE source='auto' AND monitor_id=? AND status!='resolved' ORDER BY id DESC LIMIT 1",
            [m.id],
            |r| r.get(0),
        )
        .optional()?;
    let incident = match (change, open) {
        (Change::Down, None) if auto_incidents => {
            let name = &m.name;
            tx.execute(
                "INSERT INTO incidents(title,status,severity,visibility,body,source,monitor_id,share_token,created_at,updated_at) VALUES(?,'investigating','major','internal',?,'auto',?,NULL,?,?)",
                (format!("{name} is down"), format!("nadi detected that **{name}** stopped responding.\n\n> {message}"), m.id, at, at),
            )?;
            let id = tx.last_insert_rowid();
            tx.execute("INSERT INTO incident_monitors(incident_id,monitor_id) VALUES(?,?)", (id, m.id))?;
            tx.execute("INSERT INTO incident_updates(incident_id,status,body,created_at,internal) VALUES(?,'investigating',?,?,1)", (id, format!("Monitor failed: {message}"), at))?;
            Some(id)
        }
        // Closed even when automatic incidents were turned off meanwhile: nothing else would ever close it.
        (Change::Up { after_ms }, Some(id)) => {
            tx.execute("UPDATE incidents SET status='resolved', resolved_at=?, updated_at=? WHERE id=?", (at, at, id))?;
            tx.execute(
                "INSERT INTO incident_updates(incident_id,status,body,created_at) VALUES(?,'resolved',?,?)",
                (id, format!("Monitor recovered automatically after {}.", fmt_duration(after_ms)), at),
            )?;
            Some(id)
        }
        (Change::Down, open) => open,
        _ => None,
    };
    let mut channels = channel_ids_for(&tx, m.id)?;
    if let Change::Up { after_ms } = change {
        // Whoever was alerted because nobody reacted also has to hear that it's over, even when the incident was closed by hand.
        let more: Option<Option<String>> = tx
            .query_row(
                "SELECT escalated_to FROM incidents WHERE source='auto' AND monitor_id=? AND (resolved_at IS NULL OR resolved_at>=?) ORDER BY id DESC LIMIT 1",
                (m.id, at - after_ms),
                |r| r.get(0),
            )
            .optional()?;
        add_missing(&mut channels, &escalated(more.flatten().as_deref()));
    }
    tx.commit()?;
    Ok((incident, channels))
}

async fn on_change(app: &AppState, m: &Arc<Monitor>, at: i64, change: Change, message: String) {
    let auto = app.settings.read().auto_incidents;
    let (monitor, msg) = (m.clone(), message.clone());
    let stored = app.db.call(move |c| store_change(c, &monitor, at, change, &msg, auto)).await;
    let (incident, channels) = match stored {
        Ok(v) => v,
        Err(AppError::NotFound) => return,
        Err(e) => {
            // People still need to hear about it.
            tracing::error!(monitor = m.id, "could not store a status change: {e}");
            (None, m.channel_ids.clone())
        }
    };
    if let Some(id) = incident {
        app.emit(json!({ "type": "incident", "id": id }));
    }
    let (title, body, severity, event) = match change {
        Change::Down => (format!("{} is down", m.name), message, "critical", "monitor.down"),
        Change::Up { after_ms } => {
            (format!("{} is back up", m.name), format!("Recovered after {} of downtime. {message}", fmt_duration(after_ms)), "success", "monitor.up")
        }
        Change::MaintenanceStarted | Change::MaintenanceEnded => return,
    };
    tracing::info!(monitor = m.id, "{title}: {body}");
    let base = app.base_url();
    let alert = Alert::new(event, title, body, severity)
        .monitor(m.summary())
        .dedup(format!("nadi-monitor-{}", m.id))
        .url(incident.map_or_else(|| format!("{base}/monitors/{}", m.id), |id| format!("{base}/incidents/{id}")));
    notify::send(app, &channels, alert.clone()).await;
    notify::notify_subscribers(app, Audience::Monitors(&[m.id]), &alert).await;
}

fn escalated(json: Option<&str>) -> Vec<i64> {
    json.and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
}

fn add_missing(to: &mut Vec<i64>, more: &[i64]) {
    for id in more {
        if !to.contains(id) {
            to.push(*id);
        }
    }
}

const MINUTE_MS: i64 = 60_000;

/// Whether it is time to repeat the alert, and to bring in the second channel.
fn reminder_due(now: i64, opened: i64, reminded: Option<i64>, was_escalated: bool, every_min: i64, escalate_after_min: i64) -> (bool, bool) {
    // After a day of silence, six hours apart is often enough.
    let gap = if now - opened > DAY_MS { every_min.max(360) } else { every_min } * MINUTE_MS;
    let remind = every_min > 0 && now - reminded.unwrap_or(opened) >= gap;
    let escalate = escalate_after_min > 0 && !was_escalated && now - opened >= escalate_after_min * MINUTE_MS;
    (remind, escalate)
}

struct Reminder {
    monitor: Monitor,
    incident: i64,
    opened: i64,
    channels: Vec<i64>,
}

/// Which outages to remind about now. They are marked at once, so a crash can't repeat them endlessly.
fn take_reminders(c: &mut Connection, now: i64, down: &HashSet<i64>, every: i64, after: i64, second: &[i64]) -> Result<Vec<Reminder>, AppError> {
    let tx = c.transaction()?;
    // Someone who wrote an update is on it, like someone who acknowledged.
    type Open = (i64, i64, i64, Option<i64>, Option<String>);
    let open: Vec<Open> = tx
        .prepare_cached(
            "SELECT id,monitor_id,created_at,reminded_at,escalated_to FROM incidents i WHERE status!='resolved' AND source='auto' AND monitor_id IS NOT NULL
             AND acknowledged_at IS NULL AND NOT EXISTS (SELECT 1 FROM incident_updates u WHERE u.incident_id=i.id AND u.created_by IS NOT NULL)",
        )?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<Result<_, _>>()?;
    let mut out = vec![];
    for (incident, monitor, opened, reminded, already) in open {
        let (remind, escalate) = reminder_due(now, opened, reminded, already.is_some(), every, if second.is_empty() { 0 } else { after });
        if !down.contains(&monitor) || !(remind || escalate) {
            continue;
        }
        let mut channels = vec![];
        if remind {
            channels = channel_ids_for(&tx, monitor)?;
            add_missing(&mut channels, &escalated(already.as_deref()));
            // Where the first alert hasn't arrived yet, reminders would only pile up behind it.
            let mut waiting = tx.prepare_cached("SELECT EXISTS(SELECT 1 FROM outbox WHERE channel_id=?)")?;
            let mut free = Vec::with_capacity(channels.len());
            for id in channels {
                if !waiting.query_row([id], |r| r.get::<_, bool>(0))? {
                    free.push(id);
                }
            }
            channels = free;
            tx.execute("UPDATE incidents SET reminded_at=? WHERE id=?", (now, incident))?;
        }
        if escalate {
            add_missing(&mut channels, second);
            tx.execute("UPDATE incidents SET escalated_to=? WHERE id=?", (serde_json::to_string(second)?, incident))?;
        }
        out.push(Reminder { monitor: Monitor::load(&tx, monitor)?, incident, opened, channels });
    }
    tx.commit()?;
    Ok(out)
}

/// Repeats the alerts of outages that nobody acknowledged, and brings in the second channel.
async fn remind(app: &AppState) {
    let (every, after, second) = {
        let s = app.settings.read();
        (s.remind_every_min, s.escalate_after_min, s.escalate_channels.clone())
    };
    // Paused monitors and those in maintenance are not down, so they stay quiet.
    let down: HashMap<i64, String> = app.live.read().iter().filter(|(_, l)| l.status == DOWN).map(|(id, l)| (*id, l.message.clone())).collect();
    if down.is_empty() || (every == 0 && after == 0) {
        return;
    }
    let (ids, now) = (down.keys().copied().collect::<HashSet<_>>(), now_ms());
    let due = match app.db.call(move |c| take_reminders(c, now, &ids, every, after, &second)).await {
        Ok(due) => due,
        Err(e) => return tracing::error!("could not look for outages to remind about: {e}"),
    };
    for r in due {
        let m = &r.monitor;
        let why = down.get(&m.id).map(String::as_str).unwrap_or_default();
        let text = format!("Down for {}, and nobody has acknowledged it yet. {why}", fmt_duration(now - r.opened));
        tracing::info!(monitor = m.id, "{} is still down: {text}", m.name);
        let alert = Alert::new("monitor.reminder", format!("{} is still down", m.name), text, "critical")
            .monitor(m.summary())
            .dedup(format!("nadi-monitor-{}", m.id))
            .url(format!("{}/incidents/{}", app.base_url(), r.incident));
        notify::send(app, &r.channels, alert).await;
    }
}

/// Stop checking, store what is on its way to the database and send alerts that were just raised.
/// Together with the servers this stays under the 10 seconds that Docker waits before it kills.
pub async fn shut_down(app: &AppState) {
    app.tasks.lock().clear();
    let (a, stored) = oneshot::channel();
    let (b, handled) = oneshot::channel();
    let _ = app.writer.send(WriteOp::Flush(a)).await;
    let _ = app.changes.send(ChangeOp::Flush(b));
    let _ = tokio::time::timeout(Duration::from_secs(3), async { tokio::join!(stored, handled) }).await;
    app.outbox.drain(Duration::from_secs(3)).await;
}

type Row = (i64, i64, i8, Option<i64>, String);

fn write_beats(c: &mut Connection, batch: &[Row]) -> Result<(), AppError> {
    let tx = c.transaction()?;
    {
        // A monitor deleted a moment ago must not leave rows behind.
        let mut ins = tx.prepare_cached(
            "INSERT OR REPLACE INTO heartbeats(monitor_id,ts,status,latency_ms,message) SELECT ?1,?2,?3,?4,?5 WHERE EXISTS(SELECT 1 FROM monitors WHERE id=?1)",
        )?;
        let mut agg = tx.prepare_cached(
            "INSERT INTO daily_stats(monitor_id,day,up,down,latency_sum,latency_n) VALUES(?,?,?,?,?,?)
             ON CONFLICT(monitor_id,day) DO UPDATE SET up=up+excluded.up, down=down+excluded.down,
             latency_sum=latency_sum+excluded.latency_sum, latency_n=latency_n+excluded.latency_n",
        )?;
        for (monitor_id, ts, status, latency_ms, message) in batch {
            if ins.execute((monitor_id, ts, status, latency_ms, message))? == 0 || *status == MAINTENANCE {
                continue;
            }
            let down = i64::from(*status == DOWN);
            let (sum, n) = match latency_ms {
                Some(l) if *status == UP => (*l, 1),
                _ => (0, 0),
            };
            agg.execute((monitor_id, day_of(*ts), 1 - down, down, sum, n))?;
        }
    }
    tx.commit()?;
    Ok(())
}

/// Batches heartbeat inserts into one transaction per flush.
pub async fn writer_loop(app: AppState, mut rx: mpsc::Receiver<WriteOp>) {
    let mut buf = Vec::with_capacity(512);
    while rx.recv_many(&mut buf, 1024).await > 0 {
        let mut waiting = Vec::new();
        let mut batch: Vec<Row> = Vec::with_capacity(buf.len());
        for op in buf.drain(..) {
            match op {
                WriteOp::Beat { monitor_id, ts, status, latency_ms, message } => batch.push((monitor_id, ts, status, latency_ms, message)),
                WriteOp::Flush(done) => waiting.push(done),
            }
        }
        let batch = Arc::new(batch);
        for attempt in 1..=3u64 {
            let rows = batch.clone();
            match app.db.call(move |c| write_beats(c, &rows)).await {
                Ok(()) => break,
                Err(e) if attempt == 3 => tracing::error!("lost {} checks, the database could not be written: {e}", batch.len()),
                Err(_) => tokio::time::sleep(Duration::from_millis(500 * attempt)).await,
            }
        }
        let flushing = !waiting.is_empty();
        waiting.into_iter().for_each(|w| {
            let _ = w.send(());
        });
        if !flushing {
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

/// Recompute which monitors are under maintenance and send start/end alerts.
pub async fn refresh_maintenance(app: &AppState) {
    let now = now_ms();
    let res = app
        .db
        .call(move |c| {
            let mut active = HashSet::new();
            let mut st = c.prepare_cached(
                "SELECT mm.monitor_id FROM maintenances m JOIN maintenance_monitors mm ON mm.maintenance_id=m.id WHERE m.starts_at<=? AND m.ends_at>?",
            )?;
            for id in st.query_map((now, now), |r| r.get::<_, i64>(0))? {
                active.insert(id?);
            }
            let mut st = c.prepare_cached(
                "SELECT id,title,description,starts_at,ends_at,notified_start,notified_end FROM maintenances
                 WHERE notify=1 AND ((notified_start=0 AND starts_at<=?) OR (notified_end=0 AND ends_at<=?))",
            )?;
            let due: Vec<(i64, String, String, i64, i64, bool, bool)> = st
                .query_map((now, now), |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
                .collect::<Result<_, _>>()?;
            let mut out = Vec::new();
            for (id, title, desc, starts, ends, ns, ne) in due {
                let monitors: Vec<i64> = c
                    .prepare_cached("SELECT monitor_id FROM maintenance_monitors WHERE maintenance_id=?")?
                    .query_map([id], |r| r.get(0))?
                    .collect::<Result<_, _>>()?;
                let ended = ends <= now;
                if !ns && !ended {
                    out.push(("maintenance.started", id, title.clone(), desc.clone(), starts, ends, monitors.clone()));
                }
                if ended && !ne {
                    out.push(("maintenance.completed", id, title, desc, starts, ends, monitors));
                }
                c.execute("UPDATE maintenances SET notified_start=1, notified_end=? WHERE id=?", (ended, id))?;
            }
            Ok((active, out))
        })
        .await;
    let Ok((active, due)) = res else { return };
    let changed = { *app.maintenance.read() != active };
    if changed {
        *app.maintenance.write() = active;
        app.emit(json!({ "type": "maintenance" }));
    }
    let base = app.base_url();
    for (event, id, title, desc, starts, ends, monitors) in due {
        let started = event == "maintenance.started";
        let alert = Alert::new(
            event,
            if started { format!("Maintenance started: {title}") } else { format!("Maintenance completed: {title}") },
            if started { format!("Expected to last until {}. {desc}", crate::util::fmt_time(ends)) } else { "All affected services are back to normal monitoring.".into() },
            "info",
        )
        .maintenance(json!({ "id": id, "title": title, "starts_at": starts, "ends_at": ends, "monitor_ids": monitors }))
        .url(format!("{base}/maintenance"));
        notify::notify_subscribers(app, Audience::Monitors(&monitors), &alert).await;
        notify::send_for_monitors(app, &monitors, alert).await;
    }
}

pub async fn background_loops(app: AppState) {
    let mut maint = tokio::time::interval(Duration::from_secs(15));
    let mut prune = tokio::time::interval(Duration::from_secs(3600));
    loop {
        tokio::select! {
            _ = maint.tick() => {
                refresh_maintenance(&app).await;
                let _ = app.changes.send(ChangeOp::Remind);
            }
            _ = prune.tick() => prune_old(&app).await,
        }
    }
}

async fn prune_old(app: &AppState) {
    let days = app.settings.read().retention_days.clamp(1, 3650);
    let now = now_ms();
    let cutoff = now - days * DAY_MS;
    let ids: Vec<i64> = app.live.read().keys().copied().collect();
    let r = app
        .db
        .call(move |c| {
            // A day of one monitor at a time: after shortening the history there can be millions of rows, and one big
            // delete would keep every other write waiting.
            let mut n = 0;
            for id in ids {
                loop {
                    let oldest: Option<i64> = c.prepare_cached("SELECT MIN(ts) FROM heartbeats WHERE monitor_id=?")?.query_row([id], |r| r.get(0))?;
                    let Some(oldest) = oldest.filter(|o| *o < cutoff) else { break };
                    n += c.prepare_cached("DELETE FROM heartbeats WHERE monitor_id=? AND ts<?")?.execute((id, cutoff.min(oldest + DAY_MS)))?;
                }
            }
            c.execute("DELETE FROM daily_stats WHERE day < ?", [day_of(now) - 400])?;
            c.execute("DELETE FROM monitor_events WHERE ts < ? AND id NOT IN (SELECT MAX(id) FROM monitor_events GROUP BY monitor_id)", [now - 400 * DAY_MS])?;
            c.execute("DELETE FROM sessions WHERE expires_at < ?", [now])?;
            c.execute("DELETE FROM notification_log WHERE ts < ?", [now - 30 * DAY_MS])?;
            crate::brand::prune(c)?;
            c.execute("DELETE FROM subscribers WHERE confirmed=0 AND created_at < ?", [now - 7 * DAY_MS])?;
            Ok(n)
        })
        .await;
    match r {
        Ok(n) if n > 0 => tracing::info!("pruned {n} checks older than {days} days"),
        Err(e) => tracing::warn!("prune failed: {e}"),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reminders_come_on_time_and_slow_down() {
        let due = |min: i64, last: Option<i64>, second: bool| reminder_due(min * MINUTE_MS, 0, last.map(|m| m * MINUTE_MS), second, 10, 30);
        assert_eq!(due(9, None, false), (false, false));
        assert_eq!(due(10, None, false), (true, false));
        assert_eq!(due(19, Some(10), false), (false, false));
        assert_eq!(due(30, Some(20), false), (true, true));
        assert_eq!(due(40, Some(30), true), (true, false));
        // After a day, every six hours.
        assert_eq!(due(1500, Some(1450), true), (false, false));
        assert_eq!(due(1810, Some(1450), true), (true, false));
        // Each of the two works alone, and both can be off.
        assert_eq!(reminder_due(60 * MINUTE_MS, 0, None, false, 0, 30), (false, true));
        assert_eq!(reminder_due(60 * MINUTE_MS, 0, None, false, 0, 0), (false, false));
    }
}

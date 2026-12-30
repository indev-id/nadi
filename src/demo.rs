//! `nadi demo`: a throwaway instance full of realistic sample data.
//!
//! Every check and notification is simulated from the monitor's `demo` config key, so the demo
//! works offline and never contacts the (reserved, non-existent) `.test` hosts it shows.

use crate::app::{Settings, DOWN, MAINTENANCE, PENDING, UP};
use crate::brand::{self, Brand};
use crate::engine::checks::CheckResult;
use crate::engine::domain::Registration;
use crate::models::{Channel, Monitor};
use crate::util::{day_of, now_ms, sha256_hex, DAY_MS};
use rand::rngs::StdRng;
use rand::{RngExt, SeedableRng};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

static ACTIVE: AtomicBool = AtomicBool::new(false);
pub const PASSWORD: &str = "nadi-demo";

const MIN: i64 = 60_000;
const HOUR: i64 = 60 * MIN;

pub fn active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// Recreate the demo database in its own `demo` folder; real data next to it is never touched.
pub fn prepare(data: &Path) -> anyhow::Result<PathBuf> {
    let dir = data.join("demo");
    std::fs::create_dir_all(&dir)?;
    for f in ["nadi.db", "nadi.db-wal", "nadi.db-shm"] {
        match std::fs::remove_file(dir.join(f)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    let db = crate::db::Db::open(&dir.join("nadi.db"))?;
    let mut conn = db.0.get()?;
    let tx = conn.transaction()?;
    seed(&tx).map_err(|e| anyhow::anyhow!("could not create demo data: {e}"))?;
    tx.commit()?;
    ACTIVE.store(true, Ordering::Relaxed);
    Ok(dir)
}

pub fn banner(listen: &str, public: Option<&str>) {
    let port = |l: &str| l.rsplit(':').next().unwrap_or("3001").to_string();
    let (a, p) = (port(listen), port(public.unwrap_or(listen)));
    println!("\n  nadi demo · sample data, simulated checks, reset on every start\n");
    println!("  Dashboard     http://localhost:{a}   (admin@acme.test / {PASSWORD})");
    for (slug, what) in [
        ("acme", "partial outage, default look"),
        ("aurora", "all good, violet"),
        ("lumen", "major outage, orange"),
        ("harbor", "maintenance, teal, wide logo"),
        ("kopi", "degraded, brown, in Indonesian"),
    ] {
        println!("  Status page   http://localhost:{p}/status/{slug:<8} {what}");
    }
    println!();
}

// ---------------------------------------------------------------- simulation

/// Response time with a gentle daily rhythm and some noise.
fn latency(base: i64, ts: i64, r: f64) -> i64 {
    let day = (ts % DAY_MS) as f64 / DAY_MS as f64 * std::f64::consts::TAU;
    let spike = if r > 0.985 { 1.9 } else { 1.0 };
    ((base as f64) * (1.0 + 0.18 * day.sin() + 0.35 * (r - 0.4)) * spike).max(1.0) as i64
}

fn ok_message(kind: &str) -> &'static str {
    match kind {
        "http" => "HTTP 200",
        "keyword" => "HTTP 200, keyword found",
        "json" => "status is ok",
        "domain" => "Registered. The registry of .de doesn't publish until when",
        "tls" => "The certificate is valid",
        "tcp" => "Connected",
        "ping" => "Reply received",
        "dns" => "93.184.216.34",
        _ => "Heartbeat received",
    }
}

pub fn check(m: &Monitor) -> CheckResult {
    let r: f64 = rand::random();
    let mode = m.cfg_str("demo").unwrap_or("up");
    let failing = mode == "down" || mode == "degraded" || (mode == "flaky" && r < 0.08);
    let mut res = if failing {
        CheckResult::down(m.cfg_str("demo_msg").unwrap_or("Timed out after 10s"))
    } else {
        let ms = latency(m.cfg_i64("demo_ms").unwrap_or(70), now_ms(), r);
        CheckResult::up(Duration::from_millis(ms as u64), ok_message(&m.kind))
    };
    if matches!(m.kind.as_str(), "push" | "domain") {
        res.latency_ms = None;
    }
    if mode == "alone" {
        res = CheckResult { unsure: true, ..CheckResult::down(m.cfg_str("demo_msg").unwrap_or_default()) };
    }
    if let Some(days) = m.cfg_i64("demo_domain_days") {
        let expires_at = now_ms() + days * DAY_MS;
        res.message = format!("{} {}", if days < 0 { "The domain name expired on" } else { "Registered until" }, crate::util::fmt_date(expires_at));
        res.domain = Some(Registration { expires_at, registrar: "Example Registrar".into() });
    }
    if let Some(days) = m.cfg_i64("demo_cert_days") {
        let address = m.target.split("://").last().unwrap_or_default();
        let host = address.split(['/', ':']).next().unwrap_or_default().to_string();
        if days < 0 {
            res.message = format!("The SSL certificate of {host} expired on {}", crate::util::fmt_date(now_ms() + days * DAY_MS));
        }
        let names = vec![host.clone()];
        res.certs.push(crate::engine::tls::Cert { host, expires_at: now_ms() + days * DAY_MS, issuer: "Let's Encrypt".into(), names });
    }
    res
}

/// Pretend to deliver a notification.
pub async fn deliver(ch: &Channel) -> Result<(), String> {
    tokio::time::sleep(Duration::from_millis(350)).await;
    match ch.config.get("demo_error").and_then(|v| v.as_str()) {
        Some(e) => Err(e.to_string()),
        None => Ok(()),
    }
}

// ---------------------------------------------------------------- data

struct Mon {
    name: &'static str,
    group: &'static str,
    kind: &'static str,
    target: &'static str,
    interval: i64,
    mode: &'static str,
    ms: i64,
    msg: &'static str,
    cert: Option<i64>,
    /// Days until the domain name expires.
    domain: Option<i64>,
    /// Current state started this many minutes ago (only for monitors that aren't up).
    since_min: i64,
    /// Past outages: (minutes ago it started, minutes it lasted).
    outages: &'static [(i64, i64)],
    /// Days of history to generate.
    days: i64,
}

const D: Mon = Mon { name: "", group: "", kind: "http", target: "", interval: 60, mode: "up", ms: 80, msg: "", cert: None, domain: None, since_min: 0, outages: &[], days: 90 };
const DAY: i64 = 1440;

#[rustfmt::skip]
const MONITORS: &[Mon] = &[
    // Production: ids 1-5
    Mon { name: "Website", group: "Production", target: "https://www.acme.test", ms: 84, cert: Some(63), outages: &[(41 * DAY, 18)], ..D },
    Mon { name: "Public API", group: "Production", target: "https://api.acme.test/v1/health", interval: 30, ms: 46, cert: Some(63), outages: &[(12 * DAY + 300, 74), (55 * DAY, 9)], ..D },
    Mon { name: "Checkout", group: "Production", target: "https://pay.acme.test/health", interval: 30, mode: "down", ms: 130, msg: "HTTP 503 (expected 200-299). Singapore can't reach it either", cert: Some(63), since_min: 42, outages: &[(8 * DAY, 22), (30 * DAY, 200)], ..D },
    Mon { name: "Dashboard login", group: "Production", kind: "keyword", target: "https://app.acme.test/login", ms: 210, cert: Some(63), outages: &[(20 * DAY, 35)], ..D },
    Mon { name: "Search", group: "Production", target: "https://search.acme.test/ping", mode: "degraded", ms: 320, msg: "Timed out after 10s", cert: Some(63), since_min: 6, outages: &[(3 * DAY, 48), (17 * DAY, 15), (18 * DAY, 20)], ..D },
    // Infrastructure: 6-10
    Mon { name: "Postgres primary", group: "Infrastructure", kind: "tcp", target: "db-1.acme.test:5432", ms: 3, outages: &[(33 * DAY, 6)], ..D },
    Mon { name: "Redis cache", group: "Infrastructure", kind: "tcp", target: "redis.acme.test:6379", mode: "maintenance", ms: 2, since_min: 30, ..D },
    Mon { name: "Edge gateway", group: "Infrastructure", kind: "ping", target: "203.0.113.10", ms: 18, outages: &[(26 * DAY, 11)], ..D },
    Mon { name: "acme.test A record", group: "Infrastructure", kind: "dns", target: "acme.test", interval: 300, ms: 24, ..D },
    Mon { name: "CDN", group: "Infrastructure", target: "https://cdn.acme.test/pixel.gif", mode: "flaky", ms: 35, msg: "Connection reset by peer", cert: Some(6), outages: &[(2 * DAY, 4), (5 * DAY, 7), (9 * DAY, 3), (14 * DAY, 12), (21 * DAY, 5)], ..D },
    // Jobs: 11-12
    Mon { name: "Nightly backup", group: "Jobs", kind: "push", interval: 3600, ..D },
    Mon { name: "Invoice worker", group: "Jobs", kind: "push", interval: 300, mode: "down", msg: "No heartbeat received for 3h 12m", since_min: 192, outages: &[(15 * DAY, 90)], ..D },
    // Third-party and edge cases: 13-16
    Mon { name: "Payments provider", group: "Third-party", target: "https://api.payments.test/status", ms: 2300, cert: Some(9), outages: &[(6 * DAY, 30)], ..D },
    Mon { name: "Legacy SOAP bridge", group: "Third-party", target: "https://soap.partner.test/v2", mode: "paused", ms: 640, outages: &[(48 * DAY, 400)], ..D },
    Mon { name: "Customer data export service (EU Central, read replica)", group: "Third-party", target: "https://exports.eu-central-1.internal.acme.test/api/v3/customers/health?deep=true", ms: 410, ..D },
    Mon { name: "Webhooks v2 (new)", group: "Third-party", target: "https://hooks.acme.test/v2/health", ms: 58, cert: Some(88), days: 3, ..D },
    // Aurora: 17-19, all operational
    Mon { name: "Console", group: "Aurora Cloud", target: "https://console.aurora.test", ms: 92, cert: Some(71), ..D },
    Mon { name: "Object storage", group: "Aurora Cloud", target: "https://storage.aurora.test/health", ms: 38, cert: Some(71), outages: &[(3 * DAY + 200, 26)], ..D },
    Mon { name: "Functions", group: "Aurora Cloud", target: "https://fn.aurora.test/health", ms: 61, cert: Some(71), ..D },
    // Lumen: 20-21, major outage
    Mon { name: "Card payments", group: "Lumen Pay", target: "https://cards.lumen.test/health", interval: 30, mode: "down", ms: 120, msg: "TLS handshake failed", since_min: 17, outages: &[(10 * DAY, 40)], ..D },
    Mon { name: "Bank transfers", group: "Lumen Pay", target: "https://transfers.lumen.test/health", interval: 30, mode: "down", ms: 180, msg: "Connection refused", since_min: 15, outages: &[(10 * DAY, 35)], ..D },
    // Harbor: 22-23, maintenance
    Mon { name: "Booking engine", group: "Harbor Lines", target: "https://book.harbor.test", mode: "maintenance", ms: 150, cert: Some(40), since_min: 12, ..D },
    Mon { name: "Boarding API", group: "Harbor Lines", target: "https://boarding.harbor.test/health", ms: 75, cert: Some(40), outages: &[(22 * DAY, 60)], ..D },
    // Kopi: 24-25, degraded
    Mon { name: "Pesanan online", group: "Kopi Senja", target: "https://order.kopi.test", mode: "degraded", ms: 260, msg: "HTTP 504 (expected 200-299)", cert: Some(33), since_min: 4, outages: &[(4 * DAY, 55), (28 * DAY, 25)], ..D },
    Mon { name: "Aplikasi poin", group: "Kopi Senja", target: "https://app.kopi.test/health", ms: 140, cert: Some(33), ..D },
    // 26: on no status page
    Mon { name: "Mail certificate", group: "Infrastructure", kind: "tls", target: "mail.acme.test:465", interval: 3600, ms: 64, cert: Some(12), ..D },
    // JSON values: 27-28
    Mon { name: "API health report", group: "Production", kind: "json", target: "https://api.acme.test/v1/status", ms: 52, cert: Some(63), outages: &[(12 * DAY + 296, 70)], ..D },
    Mon { name: "Order queue", group: "Jobs", kind: "json", target: "https://api.acme.test/v1/queues", mode: "down", ms: 61, msg: "queues.orders.waiting is 1840 (expected at most 500)", since_min: 26, outages: &[(19 * DAY, 45)], ..D },
    // Domain names: 29-32, one of each kind of answer
    Mon { name: "acme.test", group: "Domain names", kind: "domain", target: "acme.test", interval: 86400, domain: Some(412), ..D },
    Mon { name: "kopisenja.test", group: "Domain names", kind: "domain", target: "kopisenja.test", interval: 86400, domain: Some(12), ..D },
    Mon { name: "Summer campaign", group: "Domain names", kind: "domain", target: "acme-summer.test", interval: 86400, mode: "down", msg: "The domain name expired", domain: Some(-2), since_min: 2 * DAY, ..D },
    Mon { name: "German shop", group: "Domain names", kind: "domain", target: "acme-shop.de", interval: 86400, ..D },
    // 33: only this server has the problem. 34: a certificate that has expired
    Mon { name: "Partner API", group: "Third-party", target: "https://api.partner.test/v3/ping", mode: "alone", ms: 190, msg: "Works from Singapore, but not from here: Timed out after 10s", cert: Some(54), since_min: 5, ..D },
    Mon { name: "Old mail server", group: "Infrastructure", kind: "tls", target: "mail-old.acme.test:993", interval: 3600, mode: "down", ms: 70, msg: "The SSL certificate of mail-old.acme.test expired", cert: Some(-1), since_min: DAY, ..D },
];

fn seed(c: &Connection) -> Result<(), crate::error::AppError> {
    let now = now_ms();
    let mut rng = StdRng::seed_from_u64(42);
    people(c, now)?;
    channels(c, now)?;
    for (i, m) in MONITORS.iter().enumerate() {
        monitor(c, i as i64 + 1, m, now, &mut rng)?;
    }
    maintenance(c, now)?;
    incidents(c, now)?;
    pages(c, now)?;

    let settings = Settings {
        site_name: "Acme".into(),
        // Makes email subscriptions available; sending is simulated.
        smtp_host: "smtp.acme.test".into(),
        smtp_from: "Acme Status <status@acme.test>".into(),
        // What guards nadi itself. Nothing is called for real.
        heartbeat_url: "https://hc-ping.test/5f0cb1f2-acme".into(),
        location_url: "https://nadi-sg.acme.test".into(),
        location_name: "Singapore".into(),
        location_key: "demo".into(),
        location_for_others: sha256_hex(&crate::util::random_token(20)),
        remind_every_min: 30,
        escalate_after_min: 60,
        escalate_channels: vec![6],
        ..Default::default()
    };
    c.execute("INSERT INTO settings(key,value) VALUES('app',?)", [serde_json::to_string(&settings)?])?;
    Ok(())
}

fn people(c: &Connection, now: i64) -> Result<(), crate::error::AppError> {
    let hash = crate::auth::hash_password(PASSWORD)?;
    for (i, (email, name, role)) in [
        ("admin@acme.test", "Ayu Lestari", "admin"),
        ("editor@acme.test", "Ben Carter", "editor"),
        ("viewer@acme.test", "Chloe Martin", "viewer"),
        ("dimas@acme.test", "Dimas Pratama", "viewer"),
    ]
    .into_iter()
    .enumerate()
    {
        let seen = [Some(now - 5 * MIN), Some(now - 3 * HOUR), Some(now - 6 * DAY_MS), None][i];
        c.execute(
            "INSERT INTO users(email,name,password_hash,role,created_at,last_login_at) VALUES(?,?,?,?,?,?)",
            params![email, name, hash, role, now - (120 - i as i64 * 20) * DAY_MS, seen],
        )?;
    }
    c.execute("INSERT INTO teams(name,description,role,created_at) VALUES('Platform','Owns infrastructure and on-call','editor',?), ('Support','Watches status and talks to customers','viewer',?)", [now - 100 * DAY_MS; 2])?;
    c.execute("INSERT INTO team_members(team_id,user_id) VALUES(1,1),(1,4),(2,3)", [])?;
    // Listed for looks only: these hashes don't belong to any usable token.
    for (name, uid, used) in [("Claude (MCP)", 1, Some(now - 12 * MIN)), ("Deploy script", 2, Some(now - 2 * DAY_MS)), ("Old laptop", 1, None)] {
        let h = sha256_hex(&crate::util::random_token(20));
        c.execute(
            "INSERT INTO api_tokens(user_id,name,token_hash,prefix,created_at,last_used_at) VALUES(?,?,?,?,?,?)",
            params![uid, name, h, format!("nadi_{}", &h[..5]), now - 40 * DAY_MS, used],
        )?;
    }
    Ok(())
}

fn channels(c: &Connection, now: i64) -> Result<(), crate::error::AppError> {
    let list: [(&str, &str, Value, bool, bool); 8] = [
        ("#incidents", "slack", json!({ "webhook_url": "https://hooks.slack.test/services/T000/B000/demo", "mention": "@here" }), true, true),
        ("Triage pipeline", "webhook", json!({ "url": "https://triage.acme.test/hooks/nadi", "method": "POST", "secret": "demo-secret" }), true, true),
        ("On-call", "pagerduty", json!({ "routing_key": "R0DEMO" }), false, true),
        ("Ops mailbox", "email", json!({ "to": "ops@acme.test, cto@acme.test" }), false, true),
        ("Founders", "telegram", json!({ "bot_token": "000:demo", "chat_id": "-1000000" }), false, true),
        ("My phone", "ntfy", json!({ "server": "https://ntfy.test", "topic": "acme-alerts" }), false, true),
        ("Community server", "discord", json!({ "webhook_url": "https://discord.test/api/webhooks/demo" }), false, false),
        ("Old Teams room", "teams", json!({ "webhook_url": "https://teams.test/webhook/demo", "demo_error": "HTTP 404 Not Found: this webhook was removed" }), false, true),
    ];
    for (i, (name, kind, cfg, default, enabled)) in list.into_iter().enumerate() {
        let id = i as i64 + 1;
        let err = cfg.get("demo_error").and_then(|v| v.as_str()).unwrap_or("").to_string();
        c.execute(
            "INSERT INTO channels(id,name,kind,config,is_default,enabled,created_at) VALUES(?,?,?,?,?,?,?)",
            params![id, name, kind, cfg.to_string(), default, enabled, now - (90 - i as i64) * DAY_MS],
        )?;
        for (event, ago) in [("monitor.down", 42 * MIN), ("incident.created", 41 * MIN), ("maintenance.started", 30 * MIN), ("monitor.up", 3 * DAY_MS), ("monitor.down", 3 * DAY_MS + 48 * MIN), ("test", 20 * DAY_MS)] {
            if enabled {
                c.execute("INSERT INTO notification_log(channel_id,target,event,ok,error,ts) VALUES(?,?,?,?,?,?)", params![id, name, event, err.is_empty(), err, now - ago])?;
            }
        }
    }
    Ok(())
}

fn monitor(c: &Connection, id: i64, m: &Mon, now: i64, rng: &mut StdRng) -> Result<(), crate::error::AppError> {
    let mut cfg = json!({ "demo": m.mode, "demo_ms": m.ms });
    if !m.msg.is_empty() {
        cfg["demo_msg"] = m.msg.into();
    }
    if let Some(d) = m.cert {
        cfg["demo_cert_days"] = d.into();
    }
    if let Some(d) = m.domain {
        cfg["demo_domain_days"] = d.into();
    }
    match m.kind {
        "keyword" => cfg["keyword"] = "Sign in".into(),
        "dns" => cfg["record_type"] = "A".into(),
        "json" if m.mode == "down" => {
            cfg["json_path"] = "queues.orders.waiting".into();
            cfg["json_rule"] = "at_most".into();
            cfg["json_value"] = "500".into();
        }
        "json" => {
            cfg["json_path"] = "status".into();
            cfg["json_rule"] = "equals".into();
            cfg["json_value"] = "ok".into();
        }
        _ => {}
    }
    // An unreachable retry limit keeps a monitor in the "degraded" state for as long as the demo runs.
    let retries = if m.mode == "degraded" { 1_000_000 } else { 1 };
    let paused = m.mode == "paused";
    let created = now - m.days * DAY_MS;
    let share = matches!(id, 2 | 3 | 10).then(|| format!("demo-{}", crate::util::slugify(m.name)));
    let push = (m.kind == "push").then(|| crate::util::random_token(16));
    c.execute(
        "INSERT INTO monitors(id,name,kind,target,interval_s,timeout_s,retries,config,paused,group_name,share_token,push_token,created_at,updated_at) VALUES(?,?,?,?,?,10,?,?,?,?,?,?,?,?)",
        params![id, m.name, m.kind, m.target, m.interval, retries, cfg.to_string(), paused, m.group, share, push, created, created],
    )?;
    for ch in if id == 3 || id == 6 { vec![1, 2, 3, 4] } else { vec![1, 2] } {
        c.execute("INSERT INTO monitor_channels(monitor_id,channel_id) VALUES(?,?)", [id, ch])?;
    }

    // Status at any point in time, in minutes before now.
    let current = match m.mode {
        "down" => DOWN,
        "degraded" | "alone" => PENDING,
        "maintenance" => MAINTENANCE,
        _ => UP,
    };
    let end = if paused { 3 * DAY } else { 0 };
    let status_at = |min: i64| {
        if min <= m.since_min && current != UP {
            current
        } else if m.outages.iter().any(|(s, len)| min <= *s && min > s - len) {
            DOWN
        } else {
            UP
        }
    };

    let mut ev = c.prepare_cached("INSERT INTO monitor_events(monitor_id,ts,status,message) VALUES(?,?,?,?)")?;
    ev.execute(params![id, created, UP, "First check succeeded"])?;
    let reason = if m.msg.is_empty() { "Connection timed out" } else { m.msg };
    for (start, len) in m.outages.iter().rev() {
        ev.execute(params![id, now - start * MIN, DOWN, reason])?;
        ev.execute(params![id, now - (start - len) * MIN, UP, ok_message(m.kind)])?;
    }
    if current != UP && current != PENDING {
        ev.execute(params![id, now - m.since_min * MIN, current, if current == DOWN { m.msg } else { "Maintenance window started" }])?;
    }

    // Raw checks: every minute for a day, then every 15 minutes for a month.
    let step = (m.interval / 60).max(1);
    let mut hb = c.prepare_cached("INSERT INTO heartbeats(monitor_id,ts,status,latency_ms,message) VALUES(?,?,?,?,?)")?;
    let mut min = (m.days * DAY).min(30 * DAY);
    while min > end {
        let ts = now - min * MIN + rng.random_range(0..20_000);
        let s = status_at(min);
        let l = (s == UP && !matches!(m.kind, "push" | "domain")).then(|| latency(m.ms, ts, rng.random()));
        let msg = if s == UP { ok_message(m.kind) } else { reason };
        hb.execute(params![id, ts, s, l, if s == MAINTENANCE { "Under maintenance" } else { msg }])?;
        min -= if min > DAY { 15.max(step) } else { step };
    }

    // Daily summaries behind the 90-day bars.
    let today = day_of(now);
    let mut ds = c.prepare_cached("INSERT INTO daily_stats(monitor_id,day,up,down,latency_sum,latency_n) VALUES(?,?,?,?,?,?)")?;
    for day in (today - m.days + 1)..=today {
        let first = (now - day * DAY_MS) / MIN; // minutes ago the day began
        let last = (first - DAY).max(end);
        if first <= last {
            continue;
        }
        let total = first - last;
        let down = (last + 1..=first).filter(|x| status_at(*x) == DOWN).count() as i64;
        let up = total - down;
        ds.execute(params![id, day, up, down, up * latency(m.ms, day * DAY_MS, rng.random()), up])?;
    }
    Ok(())
}

fn maintenance(c: &Connection, now: i64) -> Result<(), crate::error::AppError> {
    let list: [(&str, &str, i64, i64, &[i64]); 13] = [
        ("Redis 8 upgrade", "Rolling the cache cluster to **Redis 8**. Pages may load slightly slower until caches warm up.", -30, 90, &[7]),
        ("Booking engine migration", "We're moving bookings to new hardware. **New bookings are paused** until we're done. Existing tickets stay valid.", -12, 108, &[22]),
        ("Website CDN switch", "No downtime expected. DNS changes may take a few minutes to reach you.", 2 * DAY, 2 * DAY + 60, &[1, 10]),
        ("Quarterly database maintenance", "Primary failover and index rebuild.\n\n- Read-only for up to 10 minutes\n- API writes return `503` with `Retry-After`", 9 * DAY, 9 * DAY + 180, &[2, 6]),
        ("TLS certificate rotation", "Rotated certificates on all public hosts.", -6 * DAY, -6 * DAY + 45, &[1, 2, 3]),
        ("Search index rebuild", "Results may be incomplete while the index rebuilds.", 2 * DAY + 240, 2 * DAY + 330, &[5]),
        ("Payment gateway failover test", "We'll switch to the second data center and back. Card payments may need one retry.", 5 * DAY, 5 * DAY + 30, &[20, 21]),
        ("Edge router firmware", "Each router restarts once. Traffic moves to the other one first.", 16 * DAY, 16 * DAY + 120, &[8]),
        ("Load balancer upgrade", "Moved to the new load balancers without downtime.", -6 * DAY - 180, -6 * DAY - 120, &[1, 2]),
        ("Customer export migration", "Exports moved to a read replica.", -13 * DAY, -13 * DAY + 150, &[15]),
        ("PostgreSQL 17 upgrade", "Minor version upgrade with one short failover.", -34 * DAY, -34 * DAY + 90, &[6]),
        ("Website server move", "Moved to larger servers. Pages were read-only for a few minutes.", -52 * DAY, -52 * DAY + 75, &[1, 3]),
        ("Pembaruan sistem kasir", "Pemesanan online **ditutup sementara**. Semua gerai tetap buka seperti biasa.", 3 * DAY, 3 * DAY + 90, &[24, 25]),
    ];
    for (i, (title, desc, start, end, mons)) in list.into_iter().enumerate() {
        c.execute(
            "INSERT INTO maintenances(id,title,description,starts_at,ends_at,notify,notified_start,notified_end,created_by,created_at) VALUES(?,?,?,?,?,1,?,?,2,?)",
            params![i as i64 + 1, title, desc, now + start * MIN, now + end * MIN, start < 0, end < 0, now - 7 * DAY_MS],
        )?;
        for m in mons {
            c.execute("INSERT INTO maintenance_monitors(maintenance_id,monitor_id) VALUES(?,?)", [i as i64 + 1, *m])?;
        }
    }
    Ok(())
}

struct Inc {
    title: &'static str,
    severity: &'static str,
    visibility: &'static str,
    auto: bool,
    acked: bool,
    start: i64,
    monitors: &'static [i64],
    tags: &'static [&'static str],
    body: &'static str,
    /// (minutes after the start, status, text)
    updates: &'static [(i64, &'static str, &'static str)],
}

const POSTMORTEM: &str = "## Summary\n\nFor **74 minutes** the public API returned errors for about 30% of requests. No data was lost.\n\n## What happened\n\nA configuration change lowered the database connection limit. Under normal evening traffic the API ran out of connections and requests queued until they timed out.\n\n## Timeline (UTC)\n\n1. **18:02** Config change rolled out\n2. **18:09** nadi alerted the on-call engineer\n3. **18:41** Cause identified\n4. **19:16** Change reverted, error rate back to normal\n\n## What we're changing\n\n- Connection limits are now validated in CI\n- Alerts fire at `80%` of the pool instead of `100%`\n- Config changes roll out to one region first\n\n> We're sorry for the disruption. If you still see errors, please contact support.";

const INCIDENTS: &[Inc] = &[
    Inc { title: "API connection pool exhausted", severity: "major", visibility: "public", auto: false, acked: true, start: 12 * DAY + 300, monitors: &[2], tags: &["api", "database", "postmortem"], body: POSTMORTEM, updates: &[(4, "investigating", "We're seeing elevated error rates on the API and are investigating."), (39, "identified", "A configuration change reduced the number of database connections. We're rolling it back."), (74, "monitoring", "The rollback is complete and error rates are back to normal."), (110, "resolved", "Everything has been stable for 30 minutes. A full report is above.")] },
    Inc { title: "Delayed webhook deliveries", severity: "minor", visibility: "public", auto: false, acked: true, start: 5 * DAY, monitors: &[2], tags: &["api", "queue"], body: "Webhooks were delivered up to **15 minutes late**. All delayed events have since been sent.", updates: &[(5, "investigating", "Some webhooks are arriving late."), (50, "resolved", "The queue has drained and deliveries are on time again.")] },
    Inc { title: "Slow uploads in eu-west", severity: "minor", visibility: "public", auto: false, acked: true, start: 3 * DAY + 200, monitors: &[18], tags: &["network", "eu-west"], body: "Uploads to object storage in `eu-west` were slower than usual.", updates: &[(3, "investigating", "We're looking into slow uploads."), (26, "resolved", "A faulty network switch was replaced.")] },
    Inc { title: "Database disk at 91%", severity: "major", visibility: "internal", auto: false, acked: true, start: 26 * 60, monitors: &[6], tags: &["database", "capacity"], body: "Disk usage on `db-1` grew faster than forecast.\n\n- [x] Archive audit logs older than 90 days\n- [ ] Resize the volume during Thursday's window\n\nRunbook: https://wiki.acme.test/runbooks/disk", updates: &[(10, "identified", "The audit log table is responsible for most of the growth."), (95, "monitoring", "Archived 210 GB. Usage is down to **68%**.")] },
    Inc { title: "Invoice worker is down", severity: "major", visibility: "internal", auto: true, acked: true, start: 192, monitors: &[12], tags: &["jobs"], body: "nadi detected that **Invoice worker** stopped responding.\n\n> No heartbeat received for 7m", updates: &[(0, "investigating", "Monitor failed: No heartbeat received for 7m")] },
    Inc { title: "Checkout is failing for some customers", severity: "critical", visibility: "public", auto: false, acked: true, start: 41, monitors: &[3], tags: &["payments", "deploy"], body: "Some customers can't complete a purchase.\n\n**What works:** browsing, carts and saved items.\n\n**What doesn't:** card payments and gift cards.\n\nNo payments are lost. If you were charged without a confirmation, the charge is reversed automatically within 24 hours.", updates: &[(0, "investigating", "We're investigating failed payments at checkout."), (14, "identified", "The payment service is rejecting requests after a certificate change. We're deploying a fix."), (33, "identified", "The fix is deployed to **2 of 3** regions. Expect full recovery within 20 minutes.")] },
    Inc { title: "Search is slower than usual", severity: "minor", visibility: "public", auto: false, acked: false, start: 6, monitors: &[5], tags: &["performance"], body: "Search results may take several seconds to load.", updates: &[(1, "investigating", "We're investigating slow search results.")] },
    Inc { title: "Card and bank payments are unavailable", severity: "critical", visibility: "public", auto: false, acked: true, start: 16, monitors: &[20, 21], tags: &["payments", "network"], body: "Lumen Pay can't process **card payments** or **bank transfers** right now. Please don't retry payments that show as pending.", updates: &[(1, "investigating", "We're aware of a full outage and all teams are working on it."), (11, "identified", "Our network provider confirmed a fault in the primary data center. We're failing over.")] },
    Inc { title: "Pesanan online sering gagal", severity: "major", visibility: "public", auto: false, acked: false, start: 4, monitors: &[24], tags: &["performance"], body: "Pesanan online bisa gagal atau lebih lama dari biasanya. Anda tetap bisa memesan langsung di semua gerai.", updates: &[(1, "investigating", "Kami sedang mencari penyebab pesanan yang lambat.")] },
    Inc { title: "Checkout returned errors after a deploy", severity: "critical", visibility: "public", auto: false, acked: true, start: 8 * DAY + 190, monitors: &[3], tags: &["payments", "deploy", "postmortem"], body: "A release removed a field the payment form still used. We rolled back within **23 minutes**.", updates: &[(2, "investigating", "Payments are failing at checkout."), (9, "identified", "The latest release is the cause. We're rolling back."), (23, "resolved", "The rollback is complete and payments work again.")] },
    Inc { title: "Payments provider is slow to respond", severity: "minor", visibility: "internal", auto: false, acked: true, start: 6 * DAY + 20, monitors: &[13], tags: &["payments", "third-party"], body: "Their status page confirms degraded performance. Nothing for us to do but wait.", updates: &[(3, "monitoring", "Reported by the provider. We're watching it."), (34, "resolved", "Response times are back to normal.")] },
    Inc { title: "CDN is down", severity: "major", visibility: "internal", auto: true, acked: true, start: 5 * DAY + 400, monitors: &[10], tags: &["network"], body: "nadi detected that **CDN** stopped responding.\n\n> Connection reset by peer", updates: &[(0, "investigating", "Monitor failed: Connection reset by peer"), (7, "resolved", "Monitor recovered automatically after 7m.")] },
    Inc { title: "Sign-in emails were delayed", severity: "minor", visibility: "public", auto: false, acked: true, start: 14 * DAY + 90, monitors: &[4], tags: &["email", "third-party"], body: "Our email provider queued messages for up to 20 minutes.", updates: &[(5, "investigating", "Some sign-in emails arrive late."), (48, "resolved", "The provider cleared its queue.")] },
    Inc { title: "Invoice worker ran out of memory", severity: "major", visibility: "internal", auto: false, acked: true, start: 15 * DAY, monitors: &[12], tags: &["jobs", "capacity"], body: "A very large customer export used all available memory. Exports now run in batches.", updates: &[(6, "identified", "One export needs more memory than the worker has."), (90, "resolved", "The export now runs in batches and the queue is empty.")] },
    Inc { title: "Dashboard sign-in unavailable", severity: "critical", visibility: "public", auto: false, acked: true, start: 20 * DAY, monitors: &[4], tags: &["deploy", "postmortem"], body: "An expired signing key blocked every new session for **35 minutes**. Keys now rotate automatically.", updates: &[(3, "investigating", "Nobody can sign in. We're on it."), (18, "identified", "A signing key expired. We're replacing it."), (35, "resolved", "Sign-in works again for everyone.")] },
    Inc { title: "Packet loss at the edge", severity: "major", visibility: "internal", auto: false, acked: true, start: 26 * DAY, monitors: &[8, 10], tags: &["network"], body: "One upstream carrier dropped about 4% of packets. Traffic was moved to the second carrier.", updates: &[(4, "investigating", "Seeing packet loss on one carrier."), (11, "resolved", "Traffic moved to the other carrier.")] },
    Inc { title: "Order queue is down", severity: "major", visibility: "internal", auto: true, acked: false, start: 26, monitors: &[28], tags: &["queue"], body: "nadi detected that **Order queue** stopped responding.\n\n> queues.orders.waiting is 1840 (expected at most 500)", updates: &[(0, "investigating", "Monitor failed: queues.orders.waiting is 1840 (expected at most 500)")] },
    Inc { title: "Summer campaign is down", severity: "major", visibility: "internal", auto: true, acked: true, start: 2 * DAY, monitors: &[31], tags: &["domain"], body: "nadi detected that **Summer campaign** stopped responding.\n\n> The domain name expired", updates: &[(0, "investigating", "Monitor failed: The domain name expired")] },
    Inc { title: "Old mail server is down", severity: "major", visibility: "internal", auto: true, acked: true, start: DAY, monitors: &[34], tags: &["email"], body: "nadi detected that **Old mail server** stopped responding.\n\n> The SSL certificate of mail-old.acme.test expired", updates: &[(0, "investigating", "Monitor failed: The SSL certificate of mail-old.acme.test expired")] },
    // Older ones, with a quiet month in between, to page through on the status page.
    Inc { title: "Image previews missing on the website", severity: "minor", visibility: "public", auto: false, acked: true, start: 46 * DAY, monitors: &[1], tags: &["network"], body: "Product pages loaded without their pictures.", updates: &[(6, "investigating", "Pictures don't load on product pages."), (55, "resolved", "The pictures are back. A cache rule was wrong.")] },
    Inc { title: "Search returned no results", severity: "major", visibility: "public", auto: false, acked: true, start: 108 * DAY, monitors: &[5], tags: &["deploy"], body: "The search index was empty after a release. We restored it from the last copy.", updates: &[(4, "investigating", "Every search comes back empty."), (17, "identified", "The index is empty. We're restoring it."), (62, "resolved", "Search finds everything again.")] },
];

fn incidents(c: &Connection, now: i64) -> Result<(), crate::error::AppError> {
    for (n, i) in INCIDENTS.iter().enumerate() {
        let id = n as i64 + 1;
        let start = now - i.start * MIN;
        let last = i.updates.last().map(|u| (start + u.0 * MIN, u.1)).unwrap_or((start, "investigating"));
        let resolved = (last.1 == "resolved").then_some(last.0);
        let by = (!i.auto).then_some(2);
        c.execute(
            "INSERT INTO incidents(id,title,status,severity,visibility,body,source,monitor_id,share_token,acknowledged_by,acknowledged_at,created_by,created_at,updated_at,resolved_at,tags,everywhere) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?,?)",
            params![id, i.title, last.1, i.severity, i.visibility, i.body, if i.auto { "auto" } else { "manual" }, i.auto.then(|| i.monitors[0]), (id == 4).then_some("demo-disk"),
                i.acked.then_some(1), i.acked.then_some(start + 3 * MIN), by, start, last.0, resolved, json!(i.tags).to_string(), i.monitors.is_empty()],
        )?;
        for m in i.monitors {
            c.execute("INSERT INTO incident_monitors(incident_id,monitor_id) VALUES(?,?)", [id, *m])?;
        }
        for (after, status, text) in i.updates {
            c.execute("INSERT INTO incident_updates(incident_id,status,body,created_by,created_at) VALUES(?,?,?,?,?)", params![id, status, text, by, start + after * MIN])?;
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- brands and pages

const AURORA: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><defs><linearGradient id="g" x1="0" y1="0" x2="1" y2="1"><stop stop-color="#A78BFA"/><stop offset="1" stop-color="#6D4AFF"/></linearGradient></defs><rect width="64" height="64" rx="18" fill="url(#g)"/><path d="M14 44c4-18 10-26 18-26s14 8 18 26" fill="none" stroke="#fff" stroke-width="5" stroke-linecap="round"/><path d="M23 46c2-10 5-15 9-15s7 5 9 15" fill="none" stroke="#fff" stroke-opacity=".65" stroke-width="5" stroke-linecap="round"/></svg>"##;
const LUMEN: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64"><circle cx="32" cy="32" r="13" fill="#F97316"/><g stroke="#F97316" stroke-width="6" stroke-linecap="round"><path d="M32 5v6M32 53v6M5 32h6M53 32h6M13 13l4 4M47 47l4 4M13 51l4-4M47 17l4-4"/></g></svg>"##;
const KOPI_BEAN: &str = r##"<ellipse cx="32" cy="32" rx="18" ry="25" transform="rotate(35 32 32)" fill="BEAN"/><path d="M44 12c-14 9-9 29-24 40" fill="none" stroke="LINE" stroke-width="4" stroke-linecap="round"/>"##;

/// A wordmark logo, wide enough to stand on its own.
fn harbor(ink: &str) -> String {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 250 56"><path d="M6 36h44l-7 12H13zM26 6h5v26h-5zM34 11l14 19H34z" fill="#0E9AA7"/><path d="M3 52c5 3 10 3 15 0s10-3 15 0 10 3 15 0" fill="none" stroke="#0E9AA7" stroke-width="3" stroke-linecap="round"/><text x="66" y="38" font-family="Avenir Next, Segoe UI, Helvetica, Arial, sans-serif" font-size="29" font-weight="700" letter-spacing="-.5" fill="{ink}">Harbor Lines</text></svg>"##
    )
}

fn kopi(bean: &str, line: &str) -> String {
    format!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64">{}</svg>"#, KOPI_BEAN.replace("BEAN", bean).replace("LINE", line))
}

fn pages(c: &Connection, now: i64) -> Result<(), crate::error::AppError> {
    let put = |svg: &str| brand::store(c, svg.as_bytes());
    let one = |accent: &str, logo: String| Brand { accent: accent.into(), logo, ..Default::default() };
    let kopi_brand = Brand { accent: "#8b5a2b".into(), logo: put(&kopi("#6F4320", "#fff"))?, logo_dark: put(&kopi("#D9A066", "#1b1209"))?, ..Default::default() };
    let harbor_brand = Brand { accent: "#0e7c86".into(), logo: put(&harbor("#0B2B33"))?, logo_dark: put(&harbor("#F1FAFB"))?, logo_only: true, ..Default::default() };

    type Page<'a> = (&'a str, &'a str, &'a str, bool, bool, &'a str, Brand, &'a [(&'a str, i64)]);
    let list: [Page; 7] = [
        ("acme", "Acme", "Live status of Acme's website, API and integrations.", true, true, "Questions? support@acme.test", Brand::default(),
            &[("Website & apps", 1), ("Website & apps", 4), ("Website & apps", 3), ("Website & apps", 5), ("API & delivery", 2), ("API & delivery", 27), ("API & delivery", 10), ("API & delivery", 7)]),
        ("aurora", "Aurora Cloud", "Compute, storage and functions in every region.", true, true, "© Aurora Cloud", one("#6d4aff", put(AURORA)?), &[("", 17), ("", 18), ("", 19)]),
        ("lumen", "Lumen Pay", "", true, true, "Call us: +62 21 555 0100", one("#f97316", put(LUMEN)?), &[("Payments", 20), ("Payments", 21)]),
        ("harbor", "Harbor Lines", "Ferries, bookings and boarding.", true, false, "", harbor_brand, &[("Travel", 22), ("Travel", 23)]),
        ("kopi", "Kopi Senja", "Dapur buka? Cek dulu sebelum memesan.", true, true, "Sampai jumpa!", kopi_brand, &[("Pemesanan", 24), ("Pemesanan", 25)]),
        ("internal", "Internal systems", "Only visible to signed-in members.", false, false, "", Brand::default(), &[("Data", 6), ("Data", 7), ("Network", 8), ("Network", 9), ("Jobs", 11), ("Jobs", 12)]),
        ("soon", "Coming soon", "A page with nothing on it yet.", true, true, "", Brand::default(), &[]),
    ];
    for (n, (slug, title, desc, public, subs, footer, brand, mons)) in list.into_iter().enumerate() {
        let id = n as i64 + 1;
        let (text, url) = match slug {
            "acme" => ("Contact us", "https://acme.test/contact"),
            "lumen" => ("Call us", "tel:+62215550100"),
            "kopi" => ("Hubungi kami", "mailto:halo@kopisenja.test"),
            _ => ("", ""),
        };
        c.execute(
            "INSERT INTO status_pages(id,slug,title,description,is_public,show_incidents,allow_subscribe,footer,brand,language,button_text,button_url,created_at) VALUES(?,?,?,?,?,1,?,?,?,?,?,?,?)",
            params![id, slug, title, desc, public, subs, footer, serde_json::to_string(&brand)?, if slug == "kopi" { "id" } else { "" }, text, url, now - 80 * DAY_MS],
        )?;
        for (pos, (section, m)) in mons.iter().enumerate() {
            c.execute("INSERT INTO status_page_monitors(page_id,monitor_id,section,position) VALUES(?,?,?,?)", params![id, m, section, pos as i64])?;
        }
    }
    for (page, kind, target, ok, ago) in [
        (1, "email", "maya@customer.test", true, 60),
        (1, "email", "ops@bigretailer.test", true, 41),
        (1, "webhook", "https://hooks.partner.test/acme-status", true, 22),
        (1, "email", "new.person@example.test", false, 0),
        (2, "email", "cto@startup.test", true, 12),
        (3, "webhook", "https://merchant.test/lumen", true, 9),
        (5, "email", "pelanggan@kopi.test", true, 15),
    ] {
        c.execute(
            "INSERT INTO subscribers(page_id,kind,target,token,confirmed,created_at) VALUES(?,?,?,?,?,?)",
            params![page, kind, target, crate::util::random_token(16), ok, now - ago * DAY_MS - HOUR],
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// The demo has to keep working whenever the schema changes.
    #[test]
    fn seeds_a_fresh_database() {
        let dir = std::env::temp_dir().join(format!("nadi-demo-test-{}", std::process::id()));
        let demo = super::prepare(&dir).unwrap();
        super::ACTIVE.store(false, std::sync::atomic::Ordering::Relaxed);
        let c = rusqlite::Connection::open(demo.join("nadi.db")).unwrap();
        let count = |t: &str| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(count("monitors"), super::MONITORS.len() as i64);
        assert_eq!(count("incidents"), super::INCIDENTS.len() as i64);
        assert_eq!(count("brand_assets"), 6);
        assert!(count("heartbeats") > 50_000 && count("daily_stats") > 2_000);
        drop(c);
        std::fs::remove_dir_all(dir).unwrap();
    }
}

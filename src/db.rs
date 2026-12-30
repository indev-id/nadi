//! SQLite storage: a small r2d2 pool in WAL mode, schema migrations and an
//! async helper that runs blocking queries off the async runtime.

use crate::error::AppError;
use r2d2::Pool;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::{Connection, TransactionBehavior};
use std::path::Path;

pub type DbPool = Pool<SqliteConnectionManager>;

#[derive(Clone)]
pub struct Db(pub DbPool);

impl Db {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let mgr = SqliteConnectionManager::file(path).with_init(|c| {
            // Take the write lock when a transaction starts. SQLite refuses to upgrade a read
            // transaction once another connection has written, and busy_timeout doesn't help there.
            c.set_transaction_behavior(TransactionBehavior::Immediate);
            c.execute_batch(
                "PRAGMA journal_mode=WAL;
                 PRAGMA synchronous=NORMAL;
                 PRAGMA foreign_keys=ON;
                 PRAGMA busy_timeout=5000;
                 PRAGMA temp_store=MEMORY;
                 PRAGMA cache_size=-4000;
                 PRAGMA journal_size_limit=67108864;",
            )
        });
        let pool = Pool::builder().max_size(8).min_idle(Some(1)).build(mgr)?;
        migrate(&mut *pool.get()?)?;
        Ok(Db(pool))
    }

    /// Run a closure with a pooled connection on the blocking thread pool.
    pub async fn call<F, T>(&self, f: F) -> Result<T, AppError>
    where
        F: FnOnce(&mut Connection) -> Result<T, AppError> + Send + 'static,
        T: Send + 'static,
    {
        let pool = self.0.clone();
        tokio::task::spawn_blocking(move || {
            let mut conn = pool.get().map_err(|e| AppError::Internal(e.to_string()))?;
            f(&mut conn)
        })
        .await
        .map_err(|e| AppError::Internal(e.to_string()))?
    }
}

const MIGRATIONS: &[&str] = &[
    // v1 — initial schema
    r#"
CREATE TABLE users (
  id INTEGER PRIMARY KEY,
  email TEXT NOT NULL UNIQUE COLLATE NOCASE,
  name TEXT NOT NULL,
  password_hash TEXT NOT NULL,
  role TEXT NOT NULL DEFAULT 'viewer',
  created_at INTEGER NOT NULL,
  last_login_at INTEGER
);
CREATE TABLE teams (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE COLLATE NOCASE,
  description TEXT NOT NULL DEFAULT '',
  role TEXT NOT NULL DEFAULT 'viewer',
  created_at INTEGER NOT NULL
);
CREATE TABLE team_members (
  team_id INTEGER NOT NULL REFERENCES teams(id) ON DELETE CASCADE,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  PRIMARY KEY (team_id, user_id)
);
CREATE TABLE sessions (
  token_hash TEXT PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
CREATE TABLE api_tokens (
  id INTEGER PRIMARY KEY,
  user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  token_hash TEXT NOT NULL UNIQUE,
  prefix TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  last_used_at INTEGER
);
CREATE TABLE monitors (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  target TEXT NOT NULL DEFAULT '',
  interval_s INTEGER NOT NULL DEFAULT 60,
  timeout_s INTEGER NOT NULL DEFAULT 10,
  retries INTEGER NOT NULL DEFAULT 1,
  config TEXT NOT NULL DEFAULT '{}',
  paused INTEGER NOT NULL DEFAULT 0,
  group_name TEXT NOT NULL DEFAULT '',
  share_token TEXT UNIQUE,
  push_token TEXT UNIQUE,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE channels (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  config TEXT NOT NULL DEFAULT '{}',
  is_default INTEGER NOT NULL DEFAULT 0,
  enabled INTEGER NOT NULL DEFAULT 1,
  created_at INTEGER NOT NULL
);
CREATE TABLE monitor_channels (
  monitor_id INTEGER NOT NULL REFERENCES monitors(id) ON DELETE CASCADE,
  channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
  PRIMARY KEY (monitor_id, channel_id)
);
CREATE TABLE heartbeats (
  id INTEGER PRIMARY KEY,
  monitor_id INTEGER NOT NULL,
  ts INTEGER NOT NULL,
  status INTEGER NOT NULL,
  latency_ms INTEGER,
  message TEXT NOT NULL DEFAULT ''
);
CREATE INDEX heartbeats_monitor_ts ON heartbeats(monitor_id, ts);
CREATE INDEX heartbeats_ts ON heartbeats(ts);
CREATE TABLE daily_stats (
  monitor_id INTEGER NOT NULL,
  day INTEGER NOT NULL,
  up INTEGER NOT NULL DEFAULT 0,
  down INTEGER NOT NULL DEFAULT 0,
  latency_sum INTEGER NOT NULL DEFAULT 0,
  latency_n INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (monitor_id, day)
) WITHOUT ROWID;
CREATE TABLE monitor_events (
  id INTEGER PRIMARY KEY,
  monitor_id INTEGER NOT NULL REFERENCES monitors(id) ON DELETE CASCADE,
  ts INTEGER NOT NULL,
  status INTEGER NOT NULL,
  message TEXT NOT NULL DEFAULT ''
);
CREATE INDEX monitor_events_monitor ON monitor_events(monitor_id, ts);
CREATE TABLE incidents (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'investigating',
  severity TEXT NOT NULL DEFAULT 'major',
  visibility TEXT NOT NULL DEFAULT 'internal',
  body TEXT NOT NULL DEFAULT '',
  source TEXT NOT NULL DEFAULT 'manual',
  monitor_id INTEGER REFERENCES monitors(id) ON DELETE SET NULL,
  share_token TEXT UNIQUE,
  acknowledged_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
  acknowledged_at INTEGER,
  created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL,
  resolved_at INTEGER
);
CREATE INDEX incidents_created ON incidents(created_at);
CREATE TABLE incident_updates (
  id INTEGER PRIMARY KEY,
  incident_id INTEGER NOT NULL REFERENCES incidents(id) ON DELETE CASCADE,
  status TEXT NOT NULL,
  body TEXT NOT NULL DEFAULT '',
  created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL
);
CREATE TABLE incident_monitors (
  incident_id INTEGER NOT NULL REFERENCES incidents(id) ON DELETE CASCADE,
  monitor_id INTEGER NOT NULL REFERENCES monitors(id) ON DELETE CASCADE,
  PRIMARY KEY (incident_id, monitor_id)
);
CREATE TABLE maintenances (
  id INTEGER PRIMARY KEY,
  title TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  starts_at INTEGER NOT NULL,
  ends_at INTEGER NOT NULL,
  notify INTEGER NOT NULL DEFAULT 1,
  notified_start INTEGER NOT NULL DEFAULT 0,
  notified_end INTEGER NOT NULL DEFAULT 0,
  created_by INTEGER REFERENCES users(id) ON DELETE SET NULL,
  created_at INTEGER NOT NULL
);
CREATE TABLE maintenance_monitors (
  maintenance_id INTEGER NOT NULL REFERENCES maintenances(id) ON DELETE CASCADE,
  monitor_id INTEGER NOT NULL REFERENCES monitors(id) ON DELETE CASCADE,
  PRIMARY KEY (maintenance_id, monitor_id)
);
CREATE TABLE status_pages (
  id INTEGER PRIMARY KEY,
  slug TEXT NOT NULL UNIQUE COLLATE NOCASE,
  title TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  is_public INTEGER NOT NULL DEFAULT 1,
  show_incidents INTEGER NOT NULL DEFAULT 1,
  allow_subscribe INTEGER NOT NULL DEFAULT 1,
  footer TEXT NOT NULL DEFAULT '',
  created_at INTEGER NOT NULL
);
CREATE TABLE status_page_monitors (
  page_id INTEGER NOT NULL REFERENCES status_pages(id) ON DELETE CASCADE,
  monitor_id INTEGER NOT NULL REFERENCES monitors(id) ON DELETE CASCADE,
  section TEXT NOT NULL DEFAULT '',
  position INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY (page_id, monitor_id)
);
CREATE TABLE subscribers (
  id INTEGER PRIMARY KEY,
  page_id INTEGER NOT NULL REFERENCES status_pages(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  target TEXT NOT NULL,
  token TEXT NOT NULL UNIQUE,
  confirmed INTEGER NOT NULL DEFAULT 0,
  created_at INTEGER NOT NULL,
  UNIQUE (page_id, kind, target)
);
CREATE TABLE notification_log (
  id INTEGER PRIMARY KEY,
  channel_id INTEGER,
  target TEXT NOT NULL DEFAULT '',
  event TEXT NOT NULL,
  ok INTEGER NOT NULL,
  error TEXT NOT NULL DEFAULT '',
  ts INTEGER NOT NULL
);
CREATE INDEX notification_log_channel ON notification_log(channel_id, ts);
CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
"#,
    // v2 — custom branding: uploaded images, and per-page overrides
    r#"
CREATE TABLE brand_assets (
  id TEXT PRIMARY KEY,
  mime TEXT NOT NULL,
  bytes BLOB NOT NULL,
  created_at INTEGER NOT NULL
);
ALTER TABLE status_pages ADD COLUMN brand TEXT NOT NULL DEFAULT '{}';
"#,
    // v3 — incident tags, a JSON array of lowercase words
    r#"
ALTER TABLE incidents ADD COLUMN tags TEXT NOT NULL DEFAULT '[]';
"#,
    // v4 — invite links; only a hash of the token is kept
    r#"
CREATE TABLE invites (
  id INTEGER PRIMARY KEY,
  token_hash TEXT NOT NULL UNIQUE,
  email TEXT NOT NULL UNIQUE COLLATE NOCASE,
  role TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  expires_at INTEGER NOT NULL
);
"#,
    // v5 — checks stored in the order they are read (one monitor, by time): a month of history loads many times
    // faster and takes less space. Certificate warnings survive restarts. Indexes for lookups by monitor.
    r#"
CREATE TABLE checks (
  monitor_id INTEGER NOT NULL,
  ts INTEGER NOT NULL,
  status INTEGER NOT NULL,
  latency_ms INTEGER,
  message TEXT NOT NULL DEFAULT '',
  PRIMARY KEY (monitor_id, ts)
) WITHOUT ROWID;
INSERT OR REPLACE INTO checks SELECT monitor_id, ts, status, latency_ms, message FROM heartbeats
  WHERE monitor_id IN (SELECT id FROM monitors) ORDER BY monitor_id, ts;
DROP TABLE heartbeats;
ALTER TABLE checks RENAME TO heartbeats;
ALTER TABLE monitors ADD COLUMN cert_warned_exp INTEGER;
ALTER TABLE monitors ADD COLUMN cert_warned_days INTEGER;
CREATE INDEX incident_monitors_monitor ON incident_monitors(monitor_id);
CREATE INDEX incident_updates_incident ON incident_updates(incident_id, created_at);
CREATE INDEX monitor_events_ts ON monitor_events(ts);
-- "Concerns every page" used to mean "has no monitors", which also became true once its monitors were deleted.
ALTER TABLE incidents ADD COLUMN everywhere INTEGER NOT NULL DEFAULT 0;
UPDATE incidents SET everywhere=1 WHERE source='manual' AND id NOT IN (SELECT incident_id FROM incident_monitors);
-- Notes for the team that never appear on a status page.
ALTER TABLE incident_updates ADD COLUMN internal INTEGER NOT NULL DEFAULT 0;
UPDATE incident_updates SET internal=1 WHERE body LIKE 'Acknowledged by %' OR (created_by IS NULL AND body LIKE 'Monitor failed: %');
-- Older versions stored the full address, often a secret, with a failed delivery.
UPDATE notification_log SET error='Could not connect' WHERE error LIKE '%for url (%';
CREATE INDEX incidents_auto ON incidents(monitor_id) WHERE source='auto';
"#,
    // v6 — alerts on their way out survive a restart. Reminders and the second channel for outages nobody reacts to.
    r#"
CREATE TABLE outbox (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  channel_id INTEGER NOT NULL REFERENCES channels(id) ON DELETE CASCADE,
  alert TEXT NOT NULL,
  only_to TEXT NOT NULL DEFAULT '[]',
  created_at INTEGER NOT NULL
);
CREATE INDEX outbox_channel ON outbox(channel_id);
ALTER TABLE incidents ADD COLUMN reminded_at INTEGER;
ALTER TABLE incidents ADD COLUMN escalated_to TEXT;
CREATE INDEX incidents_open ON incidents(id) WHERE status!='resolved';
"#,
    // v7 — messages to subscribers survive a restart. Status pages in other languages.
    r#"
CREATE TABLE subscriber_alerts (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  alert TEXT NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE TABLE subscriber_outbox (
  alert_id INTEGER NOT NULL REFERENCES subscriber_alerts(id) ON DELETE CASCADE,
  subscriber_id INTEGER NOT NULL REFERENCES subscribers(id) ON DELETE CASCADE,
  PRIMARY KEY (alert_id, subscriber_id)
) WITHOUT ROWID;
CREATE INDEX subscriber_outbox_subscriber ON subscriber_outbox(subscriber_id);
ALTER TABLE status_pages ADD COLUMN language TEXT NOT NULL DEFAULT '';
"#,
    // v8 — a button of your own on a status page, such as "Contact us".
    r#"
ALTER TABLE status_pages ADD COLUMN button_text TEXT NOT NULL DEFAULT '';
ALTER TABLE status_pages ADD COLUMN button_url TEXT NOT NULL DEFAULT '';
"#,
];

pub fn migrate(conn: &mut Connection) -> anyhow::Result<()> {
    let version = conn.query_row("PRAGMA user_version", [], |r| r.get::<_, u32>(0))? as usize;
    for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
        let tx = conn.transaction()?;
        tx.execute_batch(sql)?;
        tx.execute_batch(&format!("PRAGMA user_version = {}", i + 1))?;
        tx.commit()?;
        tracing::info!("applied migration v{}", i + 1);
    }
    Ok(())
}

/// The id for a new row. SQLite would hand out a deleted row's id again, and whatever was still on its way
/// for the old one (a check, a delivery) would then land on the new one.
pub fn fresh_id(c: &Connection, table: &str) -> rusqlite::Result<i64> {
    c.query_row(
        &format!(
            "INSERT INTO settings(key,value) SELECT 'last_id_{table}', COALESCE(MAX(id),0)+1 FROM {table} WHERE true
             ON CONFLICT(key) DO UPDATE SET value=MAX(CAST(value AS INTEGER)+1, CAST(excluded.value AS INTEGER)) RETURNING CAST(value AS INTEGER)"
        ),
        [],
        |r| r.get(0),
    )
}

/// `(?, ?, ?)` placeholder list for IN clauses.
pub fn placeholders(n: usize) -> String {
    let mut s = String::with_capacity(n * 2 + 2);
    s.push('(');
    for i in 0..n {
        if i > 0 {
            s.push(',');
        }
        s.push('?');
    }
    if n == 0 {
        s.push_str("NULL");
    }
    s.push(')');
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Transactions that read before they write must wait their turn instead of failing with "database is locked".
    #[test]
    fn concurrent_transactions_wait_for_each_other() {
        let dir = std::env::temp_dir().join(format!("nadi-test-{}", crate::util::random_token(6)));
        std::fs::create_dir_all(&dir).unwrap();
        let db = Db::open(&dir.join("t.db")).unwrap();
        db.0.get().unwrap().execute_batch("CREATE TABLE n(v INTEGER); INSERT INTO n VALUES(0);").unwrap();
        std::thread::scope(|s| {
            for _ in 0..6 {
                s.spawn(|| {
                    for _ in 0..20 {
                        let mut c = db.0.get().unwrap();
                        let tx = c.transaction().unwrap();
                        let v: i64 = tx.query_row("SELECT v FROM n", [], |r| r.get(0)).unwrap();
                        tx.execute("UPDATE n SET v=?", [v + 1]).unwrap();
                        tx.commit().unwrap();
                    }
                });
            }
        });
        let v: i64 = db.0.get().unwrap().query_row("SELECT v FROM n", [], |r| r.get(0)).unwrap();
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(v, 120);
    }

    #[test]
    fn ids_are_never_used_twice() {
        let mut c = Connection::open_in_memory().unwrap();
        migrate(&mut c).unwrap();
        let add = |c: &Connection| {
            let id = fresh_id(c, "channels").unwrap();
            c.execute("INSERT INTO channels(id,name,kind,config,created_at) VALUES(?,'x','webhook','{}',0)", [id]).unwrap();
            id
        };
        assert_eq!((add(&c), add(&c)), (1, 2));
        c.execute("DELETE FROM channels WHERE id=2", []).unwrap();
        assert_eq!(add(&c), 3);
        c.execute("INSERT INTO channels(id,name,kind,config,created_at) VALUES(9,'x','webhook','{}',0)", []).unwrap();
        assert_eq!(add(&c), 10);
    }
}

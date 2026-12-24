//! A second location: another nadi that is asked before this one calls something down. It answers whether a problem
//! is really there, or only between this server and the internet.

use crate::alive::Call;
use crate::app::{App, AppState};
use crate::engine::checks::{read_up_to, root_cause, CheckResult, Checker};
use crate::error::{ApiResult, AppError};
use crate::models::{Monitor, MonitorInput};
use crate::notify::outside::is_public;
use crate::util::{now_ms, sha256_hex};
use axum::extract::State;
use axum::http::{header, HeaderMap};
use axum::Json;
use parking_lot::RwLock;
use serde_json::{json, Value};
use std::net::IpAddr;
use std::time::Duration;

/// What a monitor says about the second location in its `second_location` setting.
pub const CHOICES: &[&str] = &["auto", "never"];

/// A problem that only this server has is worth an alert too, but only when it stays.
const ALONE_LIMIT_MS: i64 = 10 * 60_000;

#[derive(Default)]
pub struct Elsewhere {
    last: RwLock<Option<Call>>,
}

impl Elsewhere {
    /// For the demo.
    pub fn pretend(&self, last: Option<Call>) {
        *self.last.write() = last;
    }
}

impl App {
    /// When the second location was last asked, and what went wrong.
    pub fn last_second_opinion(&self) -> Option<Call> {
        self.elsewhere.last.read().clone()
    }
}

/// The host that a monitor connects to.
fn host(m: &Monitor) -> Option<String> {
    match m.kind.as_str() {
        "http" | "keyword" | "json" => reqwest::Url::parse(&m.target).ok()?.host_str().map(str::to_string),
        "tls" => crate::engine::tls::address(&m.target).map(|(host, _)| host),
        "tcp" => m.target.rsplit_once(':').map(|(host, _)| host.to_string()),
        "ping" => Some(m.target.clone()),
        // The name isn't contacted, only the DNS server.
        "dns" => Some(m.cfg_str("resolver").map(str::trim).filter(|r| !r.is_empty()).unwrap_or("1.1.1.1").to_string()),
        _ => None,
    }
}

/// Another server can only judge what the whole internet can reach: 192.168.1.10 is a different machine there.
/// This also keeps those who have the key out of the network that this server is in.
async fn anyone_can_reach(host: &str) -> bool {
    // The live tests run everything on one machine.
    if cfg!(debug_assertions) && std::env::var_os("NADI_TEST_PRIVATE_LOCATIONS").is_some() {
        return true;
    }
    let host = host.trim_start_matches('[').trim_end_matches(']').trim_end_matches('.').to_lowercase();
    if let Ok(ip) = host.parse::<IpAddr>() {
        return is_public(ip);
    }
    if !host.contains('.') || [".local", ".internal", ".lan", ".test", ".localhost", ".home.arpa"].iter().any(|end| host.ends_with(end)) {
        return false;
    }
    let found = tokio::time::timeout(Duration::from_secs(3), tokio::net::lookup_host((host.as_str(), 0))).await;
    // Without an answer it may still be public: the DNS may be the very thing that only fails here.
    found.ok().and_then(Result::ok).is_none_or(|mut found| found.all(|a| is_public(a.ip())))
}

/// Whether to ask about this monitor at all.
async fn applies(m: &Monitor) -> bool {
    match host(m) {
        Some(host) if m.cfg_str("second_location") != Some("never") => anyone_can_reach(&host).await,
        _ => false,
    }
}

/// Asked before a failed check counts as an outage. Changes the result when the second location sees something else.
pub async fn second_opinion(app: &AppState, m: &Monitor, res: &mut CheckResult, alone_since: &mut Option<i64>) {
    let (name, url, key) = {
        let s = app.settings.read();
        (s.location_name.clone(), s.location_url.clone(), s.location_key.clone())
    };
    if url.is_empty() || crate::demo::active() || !applies(m).await {
        return;
    }
    let answer = ask(app, &url, &key, m).await;
    if let Err(e) = &answer {
        tracing::warn!(monitor = m.id, "the second location could not be asked: {e}");
    }
    *app.elsewhere.last.write() = Some(Call { at: now_ms(), error: answer.as_ref().err().cloned() });
    // Without an answer, this server has to decide alone, as it does without a second location.
    if let Ok(up) = answer {
        weigh(res, up, &name, now_ms(), alone_since);
    }
}

fn weigh(res: &mut CheckResult, up_there: bool, name: &str, now: i64, alone_since: &mut Option<i64>) {
    if !up_there {
        *alone_since = None;
        res.message = format!("{}. {name} can't reach it either", res.message.trim_end_matches('.'));
        return;
    }
    let since = *alone_since.get_or_insert(now);
    if now - since < ALONE_LIMIT_MS {
        res.unsure = true;
        res.message = format!("Works from {name}, but not from here: {}", res.message);
    } else {
        res.message = format!("Not reachable from here for {}, although it works from {name}: {}", crate::util::fmt_duration(now - since), res.message);
    }
}

/// Whether the other nadi sees it up.
async fn ask(app: &App, url: &str, key: &str, m: &Monitor) -> Result<bool, String> {
    let body = json!({ "name": "check", "kind": m.kind, "target": m.target, "timeout_s": m.timeout_s, "config": m.config });
    let answer = post(app, url, key, &body, Duration::from_secs(m.timeout_s.clamp(1, 120) as u64 + 10)).await?;
    answer["ok"].as_bool().ok_or_else(|| "It did not answer like a nadi".to_string())
}

async fn post(app: &App, url: &str, key: &str, body: &Value, timeout: Duration) -> Result<Value, String> {
    let sent = app.http.post(format!("{}/api/location/check", url.trim_end_matches('/'))).bearer_auth(key).timeout(timeout).json(body).send().await;
    let mut r = sent.map_err(|e| if e.is_timeout() { "It did not answer in time".to_string() } else { format!("Could not connect: {}", root_cause(&e)) })?;
    let code = r.status().as_u16();
    let answer: Value = read_up_to(&mut r, 1 << 20).await.ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    match code {
        200 => Ok(answer),
        401 => Err("It did not accept the key".into()),
        404 => Err("There is no nadi at this address, or it is older than 0.3.0".into()),
        _ => Err(answer["error"].as_str().map_or_else(|| format!("It answered HTTP {code}"), str::to_string)),
    }
}

/// For the Test button: whether the other nadi answers and accepts the key.
pub async fn try_out(app: &App, url: &str, key: &str) -> Result<(), String> {
    let answer = post(app, url, key, &json!({}), Duration::from_secs(15)).await?;
    if answer["nadi"].is_string() { Ok(()) } else { Err("It did not answer like a nadi".into()) }
}

/// The other side: check something for a nadi that has the key. An empty question only tests the connection.
/// The answer comes from this server alone, so two locations that point at each other don't go in circles.
pub async fn check_for_another(State(app): State<AppState>, headers: HeaderMap, Json(body): Json<Value>) -> ApiResult<Json<Value>> {
    static AT_ONCE: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(64);
    let wanted = app.settings.read().location_for_others.clone();
    if wanted.is_empty() {
        return Err(AppError::NotFound);
    }
    let given = headers.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).unwrap_or_default();
    if sha256_hex(given.trim()) != wanted {
        return Err(AppError::Unauthorized);
    }
    if body.as_object().is_none_or(|o| o.is_empty()) {
        return Ok(Json(json!({ "nadi": env!("CARGO_PKG_VERSION") })));
    }
    let mut input: MonitorInput = serde_json::from_value(body).map_err(|_| AppError::bad("That is not a check"))?;
    input.validate()?;
    let m = input.unsaved();
    match host(&m) {
        Some(host) if anyone_can_reach(&host).await => {}
        _ => return Err(AppError::bad("Only addresses on the public internet can be checked from another location")),
    }
    let _turn = AT_ONCE.acquire().await.map_err(|e| AppError::Internal(e.to_string()))?;
    let r = Checker::new(&m).check(&m).await;
    Ok(Json(json!({ "ok": r.ok, "message": r.message, "latency_ms": r.latency_ms })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_second_location_changes() {
        let bad = || CheckResult::down("Timed out after 10s");
        let (mut alone, min) = (None, 60_000);
        let mut r = bad();
        weigh(&mut r, false, "Singapore", 0, &mut alone);
        assert_eq!((r.unsure, r.message.as_str(), alone), (false, "Timed out after 10s. Singapore can't reach it either", None));
        for (at, unsure) in [(0, true), (9 * min, true), (10 * min, false), (11 * min, false)] {
            let mut r = bad();
            weigh(&mut r, true, "Singapore", at, &mut alone);
            assert_eq!(r.unsure, unsure, "after {} minutes: {}", at / min, r.message);
        }
    }

    #[tokio::test]
    async fn private_addresses_are_not_judged_elsewhere() {
        for private in ["localhost", "db", "10.0.0.5", "[::1]", "nas.local", "api.internal", "192.168.1.10"] {
            assert!(!anyone_can_reach(private).await, "{private}");
        }
        assert!(anyone_can_reach("1.1.1.1").await && anyone_can_reach("[2606:4700:4700::1111]").await);
    }
}

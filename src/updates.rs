//! Tells admins when GitHub has a newer release. Asks once a day, sends nothing about this server, and can be turned off.

use crate::app::{App, AppState};
use crate::util::{now_ms, DAY_MS};
use parking_lot::RwLock;
use serde::Serialize;
use serde_json::{json, Value};
use std::time::Duration;

pub const REPO: &str = "https://github.com/indev-id/nadi";
const LATEST: &str = "https://api.github.com/repos/indev-id/nadi/releases/latest";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Default)]
pub struct Updates {
    latest: RwLock<Option<Release>>,
    checked_at: RwLock<Option<i64>>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Release {
    pub version: String,
    pub url: String,
}

impl Release {
    fn new(version: &str) -> Self {
        Release { version: version.into(), url: format!("{REPO}/releases/tag/v{version}") }
    }

    /// Reads GitHub's answer. Only a plain version number is taken from it, so it can't put a link or markup in the dashboard.
    fn parse(v: &Value) -> Option<Self> {
        let version = v["tag_name"].as_str()?.trim_start_matches('v');
        number(version).map(|(a, b, c)| Self::new(&format!("{a}.{b}.{c}")))
    }
}

/// "1.2.3" as numbers. Anything else, such as "1.2.3-beta", is not a release to suggest.
fn number(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.split('.').map(|p| p.parse().ok());
    match (parts.next()??, parts.next()??, parts.next()??, parts.next()) {
        (a, b, c, None) => Some((a, b, c)),
        _ => None,
    }
}

fn newer(r: &Release) -> bool {
    number(&r.version) > number(CURRENT)
}

impl App {
    /// The newer release and how to install it, or null.
    pub fn update_json(&self) -> Value {
        match &*self.updates.latest.read() {
            Some(r) if self.settings.read().check_updates => json!({ "version": r.version, "url": r.url, "docker": in_container() }),
            _ => Value::Null,
        }
    }

    pub fn update_checked_at(&self) -> Option<i64> {
        *self.updates.checked_at.read()
    }
}

fn in_container() -> bool {
    ["/.dockerenv", "/run/.containerenv"].iter().any(|p| std::path::Path::new(p).exists())
}

/// Runs for as long as the server does. It wakes up often so that turning the setting on, or a network that comes back, is noticed soon.
pub async fn watch(app: AppState) {
    if crate::demo::active() {
        // The demo never goes online, so it shows a made-up release.
        *app.updates.latest.write() = number(CURRENT).map(|(a, b, _)| Release::new(&format!("{a}.{}.0", b + 1)));
        *app.updates.checked_at.write() = Some(now_ms());
        return;
    }
    let mut tick = tokio::time::interval(Duration::from_secs(600));
    loop {
        tick.tick().await;
        let due = app.update_checked_at().map_or(true, |t| t < now_ms() - DAY_MS);
        if !due || !app.settings.read().check_updates {
            continue;
        }
        match check().await {
            Ok(found) => {
                *app.updates.latest.write() = found.filter(newer);
                *app.updates.checked_at.write() = Some(now_ms());
            }
            Err(e) => tracing::debug!("could not check for a new version: {e}"),
        }
    }
}

async fn check() -> Result<Option<Release>, reqwest::Error> {
    let http = reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).user_agent(concat!("nadi/", env!("CARGO_PKG_VERSION"))).build()?;
    let res = http.get(LATEST).header("accept", "application/vnd.github+json").send().await?;
    if res.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None); // nothing released yet
    }
    Ok(Release::parse(&res.error_for_status()?.json().await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_newer_versions_are_suggested() {
        let parse = |tag: &str| Release::parse(&json!({ "tag_name": tag, "html_url": "https://evil.test" }));
        assert_eq!(parse("v1.20.3").unwrap().url, format!("{REPO}/releases/tag/v1.20.3"));
        for bad in ["v1.2", "v1.2.3-beta.1", "nightly", "", "v1.2.3.4", "v1.2.<b>"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert!(Release::parse(&json!({ "message": "rate limited" })).is_none());
        assert!(newer(&Release::new("999.0.0")));
        assert!(!newer(&Release::new(CURRENT)));
        assert!(!newer(&Release::new("0.0.1")));
        assert!(number("0.10.0") > number("0.9.9"), "compared as numbers, not text");
    }
}

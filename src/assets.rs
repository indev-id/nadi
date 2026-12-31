//! Static assets compiled into the binary (override with `--dev-assets web` while hacking on the UI).

use crate::app::AppState;
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::sync::OnceLock;

macro_rules! assets {
    ($($path:literal => $mime:literal),* $(,)?) => {
        &[$(($path, include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/web/", $path)) as &[u8], $mime)),*]
    };
}

static ASSETS: &[(&str, &[u8], &str)] = assets! {
    "index.html" => "text/html; charset=utf-8",
    "app.js" => "text/javascript; charset=utf-8",
    "lib.js" => "text/javascript; charset=utf-8",
    "ui.js" => "text/javascript; charset=utf-8",
    "ghost.js" => "text/javascript; charset=utf-8",
    "scene.js" => "text/javascript; charset=utf-8",
    "brand.js" => "text/javascript; charset=utf-8",
    "app.css" => "text/css; charset=utf-8",
    "public.css" => "text/css; charset=utf-8",
    "public.js" => "text/javascript; charset=utf-8",
    "favicon.svg" => "image/svg+xml",
    "logo.svg" => "image/svg+xml",
    "logo-animated.svg" => "image/svg+xml",
    "fonts/inter.woff2" => "font/woff2",
    "channels/discord.svg" => "image/svg+xml",
    "channels/gotify.svg" => "image/svg+xml",
    "channels/mattermost.svg" => "image/svg+xml",
    "channels/ntfy.svg" => "image/svg+xml",
    "channels/opsgenie.svg" => "image/svg+xml",
    "channels/pagerduty.svg" => "image/svg+xml",
    "channels/pushover.svg" => "image/svg+xml",
    "channels/rocketchat.svg" => "image/svg+xml",
    "channels/slack.svg" => "image/svg+xml",
    "channels/teams.svg" => "image/svg+xml",
    "channels/telegram.svg" => "image/svg+xml",
    "channels/google_chat.png" => "image/png",
};

fn etags() -> &'static HashMap<&'static str, String> {
    static E: OnceLock<HashMap<&'static str, String>> = OnceLock::new();
    E.get_or_init(|| {
        ASSETS
            .iter()
            .map(|(p, b, _)| {
                // FNV-1a: cheap, stable content hash for revalidation.
                let mut h: u64 = 0xcbf29ce484222325;
                for x in b.iter() {
                    h ^= *x as u64;
                    h = h.wrapping_mul(0x100000001b3);
                }
                (*p, format!("\"{h:016x}\""))
            })
            .collect()
    })
}

/// The address of a file with its fingerprint in it. Browsers keep it until the file changes, and don't ask again.
pub fn address(path: &str) -> String {
    format!("/assets/{path}?v={}", fingerprint(path))
}

fn fingerprint(path: &str) -> &'static str {
    etags().get(path).map(|e| e.trim_matches('"')).unwrap_or_default()
}

fn mime_for(path: &str) -> &'static str {
    ASSETS.iter().find(|a| a.0 == path).map(|a| a.2).unwrap_or(match path.rsplit('.').next() {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("html") => "text/html; charset=utf-8",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    })
}

async fn get_asset(app: &AppState, path: &str, version: Option<&str>, headers: &HeaderMap) -> Response {
    if !ASSETS.iter().any(|a| a.0 == path) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Some(dir) = &app.cfg.dev_assets {
        return match tokio::fs::read(dir.join(path)).await {
            Ok(bytes) => ([(header::CONTENT_TYPE, mime_for(path)), (header::CACHE_CONTROL, "no-store")], bytes).into_response(),
            Err(_) => StatusCode::NOT_FOUND.into_response(),
        };
    }
    let Some((_, bytes, mime)) = ASSETS.iter().find(|a| a.0 == path) else { return StatusCode::NOT_FOUND.into_response() };
    let etag = etags().get(path).cloned().unwrap_or_default();
    // Only for the version it has: while nadi is upgraded, someone may ask the old one for a file of the new one.
    let fixed = path.starts_with("fonts/") || version == Some(fingerprint(path));
    let cache = if fixed { "public, max-age=31536000, immutable" } else { "public, max-age=0, must-revalidate" };
    if headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
        return (StatusCode::NOT_MODIFIED, [(header::ETAG, etag.as_str()), (header::CACHE_CONTROL, cache)]).into_response();
    }
    ([(header::CONTENT_TYPE, *mime), (header::CACHE_CONTROL, cache), (header::ETAG, etag.as_str())], *bytes).into_response()
}

#[derive(serde::Deserialize)]
pub struct Version {
    v: Option<String>,
}

pub async fn serve(State(app): State<AppState>, Path(path): Path<String>, Query(q): Query<Version>, headers: HeaderMap) -> Response {
    get_asset(&app, &path, q.v.as_deref(), &headers).await
}

/// The dashboard is a single page: every non-API GET on the admin listener returns the shell.
/// Branding is written into it so custom colors and logos are there on the first paint.
pub async fn spa(State(app): State<AppState>) -> Response {
    let html = match &app.cfg.dev_assets {
        Some(dir) => tokio::fs::read(dir.join("index.html")).await.unwrap_or_default().into(),
        None => std::borrow::Cow::Borrowed(ASSETS.iter().find(|a| a.0 == "index.html").map(|a| a.1).unwrap_or_default()),
    };
    let brand = crate::brand::dashboard_json(&app).to_string().replace('<', "\\u003c");
    let html = String::from_utf8_lossy(&html).replace("/*BRAND*/null", &brand);
    ([(header::CONTENT_TYPE, "text/html; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], html).into_response()
}

//! Admin API (`/api/*`). Served only by the admin listener.

pub mod channels;
pub mod dashboard;
pub mod incidents;
mod invites;
pub mod maintenance;
pub mod monitors;
pub mod pages;
pub mod team;

use crate::app::{AppState, Settings};
use crate::auth::{CurrentUser, Role};
use crate::error::{ApiResult, AppError};
use crate::notify::email;
use axum::extract::{DefaultBodyLimit, State};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use futures_util::stream::Stream;
use serde::Deserialize;
use serde_json::{json, Value};
use std::convert::Infallible;
use tokio_stream::wrappers::BroadcastStream;
use tokio_stream::StreamExt;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/api/auth/state", get(team::state))
        .route("/api/auth/setup", post(team::setup))
        .route("/api/auth/login", post(team::login))
        .route("/api/auth/invite", post(invites::lookup))
        .route("/api/auth/invite/accept", post(invites::accept))
        .route("/api/setup/finish", post(team::finish_setup))
        .route("/api/invites", get(invites::list).post(invites::create))
        .route("/api/invites/{id}", axum::routing::delete(invites::delete))
        .route("/api/auth/logout", post(team::logout))
        .route("/api/me", put(team::update_me))
        .route("/api/events", get(events))
        .route("/api/dashboard", get(dashboard::get))
        .route("/api/monitors", get(monitors::list).post(monitors::create))
        .route("/api/monitors/test", post(monitors::test_check))
        .route("/api/monitors/{id}", get(monitors::get).put(monitors::update).delete(monitors::delete))
        .route("/api/counts", get(monitors::counts))
        .route("/api/monitors/{id}/heartbeats", get(monitors::heartbeats))
        .route("/api/monitors/{id}/pause", post(monitors::pause))
        .route("/api/monitors/{id}/resume", post(monitors::resume))
        .route("/api/monitors/{id}/share", post(monitors::share))
        .route("/api/incidents", get(incidents::list).post(incidents::create))
        .route("/api/incidents/{id}", get(incidents::get).put(incidents::update).delete(incidents::delete))
        .route("/api/incidents/{id}/updates", post(incidents::post_update))
        .route("/api/incidents/{id}/ack", post(incidents::ack))
        .route("/api/incidents/{id}/share", post(incidents::share))
        .route("/api/maintenance", get(maintenance::list).post(maintenance::create))
        .route("/api/maintenance/{id}", put(maintenance::update).delete(maintenance::delete))
        .route("/api/maintenance/{id}/end", post(maintenance::end_now))
        .route("/api/pages", get(pages::list).post(pages::create))
        .route("/api/pages/{id}", get(pages::get).put(pages::update).delete(pages::delete))
        .route("/api/pages/{id}/subscribers", get(pages::subscribers))
        .route("/api/subscribers/{id}", axum::routing::delete(pages::delete_subscriber))
        .route("/api/channels", get(channels::list).post(channels::create))
        .route("/api/channels/test", post(channels::test_unsaved))
        .route("/api/channels/reminders", put(channels::set_reminders))
        .route("/api/channels/{id}", put(channels::update).delete(channels::delete))
        .route("/api/channels/{id}/test", post(channels::test_saved))
        .route("/api/channels/{id}/log", get(channels::log))
        .route("/api/users", get(team::users).post(team::create_user))
        .route("/api/users/{id}", put(team::update_user).delete(team::delete_user))
        .route("/api/teams", get(team::teams).post(team::create_team))
        .route("/api/teams/{id}", put(team::update_team).delete(team::delete_team))
        .route("/api/tokens", get(team::tokens).post(team::create_token))
        .route("/api/tokens/{id}", axum::routing::delete(team::delete_token))
        .route("/api/settings", get(get_settings).put(put_settings))
        .route("/api/settings/test-email", post(test_email))
        .route("/api/brand", put(crate::brand::update))
        .route("/api/brand/upload", post(crate::brand::upload))
        .route("/api/brand/palette", get(crate::brand::palette))
        .route("/api/export", get(crate::transfer::export))
        .route("/api/import", post(crate::transfer::import).layer(DefaultBodyLimit::max(crate::transfer::MAX_FILE)))
        .route("/api/markdown", post(render_markdown))
        .route("/api/{*rest}", get(api_404).post(api_404).put(api_404).delete(api_404))
}

async fn api_404() -> AppError {
    AppError::NotFound
}

/// Server-Sent Events stream of live heartbeats and changes.
async fn events(State(app): State<AppState>, _u: CurrentUser) -> Sse<impl Stream<Item = Result<Event, Infallible>>> {
    // End with the server: an open dashboard would otherwise keep it from stopping.
    let mut stopping = app.stopping.subscribe();
    let stop = async move {
        let _ = stopping.wait_for(|s| *s).await;
    };
    let events = BroadcastStream::new(app.events.subscribe()).filter_map(|m| {
        let data = match m {
            Ok(s) => Event::default().data(&*s),
            // This browser fell behind and missed something, so tell it to load everything again.
            Err(_) => Event::default().data(r#"{"type":"resync"}"#),
        };
        Some(Ok(data))
    });
    let stream = futures_util::StreamExt::take_until(events, Box::pin(stop));
    Sse::new(stream).keep_alive(KeepAlive::default())
}

async fn get_settings(State(app): State<AppState>, u: CurrentUser) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let mut s = app.settings.read().clone();
    let has_pass = !s.smtp_pass.is_empty();
    s.smtp_pass = String::new();
    Ok(Json(json!({
        "settings": s,
        "smtp_pass_set": has_pass,
        "effective_base_url": app.base_url(),
        "effective_public_url": app.public_url(),
        "data_dir": app.cfg.data_dir,
        "admin_listen": app.cfg.admin_listen,
        "public_listen": app.cfg.public_listen,
        "version": env!("CARGO_PKG_VERSION"),
        "update": app.update_json(),
        "update_checked_at": app.update_checked_at(),
        "uptime_s": (crate::util::now_ms() - app.started_at) / 1000,
        "monitors_running": app.tasks.lock().len(),
    })))
}

/// Changes the settings that are in the request and leaves the others alone.
async fn put_settings(State(app): State<AppState>, u: CurrentUser, Json(patch): Json<serde_json::Map<String, Value>>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    app.update_settings(|s| {
        *s = merge_settings(s, patch)?;
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "ok": true })))
}

fn merge_settings(now: &Settings, patch: serde_json::Map<String, Value>) -> ApiResult<Settings> {
    let mut all = serde_json::to_value(now)?;
    for (k, v) in patch {
        // Branding and the setup steps have their own endpoints.
        if k != "brand" && k != "setup_pending" {
            all[k] = v;
        }
    }
    let mut s: Settings = serde_json::from_value(all)?;
    // The password is never shown, so an empty one means "keep it", unless there is no user to go with it.
    if s.smtp_user.trim().is_empty() {
        s.smtp_pass = String::new();
    } else if s.smtp_pass.is_empty() {
        s.smtp_pass.clone_from(&now.smtp_pass);
    }
    s.retention_days = s.retention_days.clamp(1, 3650);
    s.remind_every_min = s.remind_every_min.clamp(0, 1440);
    s.escalate_after_min = s.escalate_after_min.clamp(0, 1440);
    for u in [&s.base_url, &s.public_url] {
        if !u.is_empty() && !(u.starts_with("http://") || u.starts_with("https://")) {
            return Err(AppError::bad("URLs must start with http:// or https://"));
        }
    }
    if s.site_name.trim().is_empty() {
        s.site_name = "nadi".into();
    }
    Ok(s)
}

#[derive(Deserialize)]
struct TestEmail {
    to: String,
}

async fn test_email(State(app): State<AppState>, u: CurrentUser, Json(i): Json<TestEmail>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let s = app.settings.read().clone();
    let alert = crate::notify::Alert::new("test", "Test email from nadi", "Your SMTP settings work.", "success").url(app.base_url());
    let html = email::render(&alert, &s.site_name, &s.brand, &app.public_url(), None);
    let mail = email::Mail { subject: "Test email from nadi", text: "Your SMTP settings work.", html: &html, unsubscribe: None };
    let res = email::send(&s, &[i.to], &mail).await;
    Ok(Json(json!({ "ok": res.is_ok(), "error": res.err().map(|f| f.message) })))
}

#[derive(Deserialize)]
struct MdInput {
    text: String,
}

async fn render_markdown(_u: CurrentUser, Json(i): Json<MdInput>) -> Json<Value> {
    Json(json!({ "html": crate::markdown::render(&i.text) }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_one_setting_keeps_the_rest() {
        let now = Settings { retention_days: 365, smtp_host: "mail".into(), smtp_user: "u".into(), smtp_pass: "secret".into(), ..Default::default() };
        let patch = |v: Value| merge_settings(&now, v.as_object().unwrap().clone());
        let s = patch(json!({ "site_name": "Acme", "smtp_pass": "", "setup_pending": true })).unwrap();
        assert_eq!((s.site_name.as_str(), s.retention_days, s.smtp_host.as_str(), s.smtp_pass.as_str()), ("Acme", 365, "mail", "secret"));
        assert!(!s.setup_pending);
        assert_eq!(patch(json!({ "smtp_user": "" })).unwrap().smtp_pass, "");
        assert!(patch(json!({ "base_url": "javascript:1" })).is_err());
    }
}

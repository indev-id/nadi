//! Auth endpoints, the current user, users & teams (admin) and personal API tokens.

use crate::app::AppState;
use crate::auth::*;
use crate::error::{ApiResult, AppError};
use crate::util::{now_ms, random_token, sha256_hex, valid_email};
use crate::limits::{client_ip, Limiter};
use axum::extract::{ConnectInfo, Path, State};
use axum::http::{header, HeaderMap};
use axum::response::IntoResponse;
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};
use std::net::SocketAddr;
use std::sync::LazyLock;
use std::time::Duration;

pub async fn state(State(app): State<AppState>, MaybeUser(user): MaybeUser, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    let count: i64 = app.db.call(|c| Ok(c.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?)).await?;
    let admin = user.as_ref().is_some_and(|u| u.require(Role::Admin).is_ok());
    let mut out = HeaderMap::new();
    if let (Some(_), Some(token)) = (&user, session_token(&headers)) {
        if extend_session(&app, &token).await? {
            if let Ok(v) = session_cookie(&app, &token, SESSION_TTL_MS / 1000).parse() {
                out.insert(header::SET_COOKIE, v);
            }
        }
    }
    Ok((out, Json(json!({
        "setup_needed": count == 0,
        "setup_pending": app.settings.read().setup_pending && admin,
        // Only admins can act on it, and nobody else needs to know that this server is behind.
        "update": if admin { app.update_json() } else { Value::Null },
        "user": user,
        "site_name": app.site_name(),
        "version": env!("CARGO_PKG_VERSION"),
        "public_url": app.public_url(),
        "base_url": app.base_url(),
        "public_named": app.public_name().is_some(),
        "email_ready": user.is_some() && crate::notify::email::configured(&app.settings.read()),
        "split_listeners": app.cfg.public_listen.is_some(),
        "brand": crate::brand::dashboard_json(&app),
    }))))
}

#[derive(Deserialize)]
pub struct SetupInput {
    pub name: String,
    pub email: String,
    pub password: String,
    #[serde(default)]
    pub site_name: String,
    /// The address the browser used, so alert and invite links work without configuring anything.
    #[serde(default)]
    pub origin: String,
}

pub async fn setup(State(app): State<AppState>, Json(i): Json<SetupInput>) -> ApiResult<impl IntoResponse> {
    if !valid_email(&i.email) {
        return Err(AppError::bad("Enter a valid email"));
    }
    if i.name.trim().is_empty() {
        return Err(AppError::bad("Name is required"));
    }
    validate_password(&i.password)?;
    // Before the slow part: once nadi is set up, this must stay cheap to ask.
    let done = || AppError::Conflict("Setup has already been completed".into());
    if app.db.call(|c| Ok(c.query_row("SELECT EXISTS(SELECT 1 FROM users)", [], |r| r.get::<_, bool>(0))?)).await? {
        return Err(done());
    }
    let hash = hash(&i.password).await?;
    let (name, email, now) = (i.name.trim().to_string(), i.email.trim().to_lowercase(), now_ms());
    let id = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            let count: i64 = tx.query_row("SELECT COUNT(*) FROM users", [], |r| r.get(0))?;
            if count > 0 {
                return Err(done());
            }
            tx.execute("INSERT INTO users(email,name,password_hash,role,created_at) VALUES(?,?,?,'admin',?)", (&email, &name, &hash, now))?;
            let id = tx.last_insert_rowid();
            tx.commit()?;
            Ok(id)
        })
        .await?;
    let origin = i.origin.trim().trim_end_matches('/');
    let valid = reqwest::Url::parse(origin).is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.path() == "/" && u.query().is_none());
    let use_origin = app.cfg.base_url.is_none() && valid && origin != app.base_url();
    app.update_settings(|s| {
        s.setup_pending = true;
        if !i.site_name.trim().is_empty() {
            s.site_name = i.site_name.trim().to_string();
        }
        if s.base_url.is_empty() && use_origin {
            s.base_url = origin.to_string();
        }
        Ok(())
    })
    .await?;
    let token = create_session(&app, id).await?;
    Ok(([(header::SET_COOKIE, session_cookie(&app, &token, SESSION_TTL_MS / 1000))], Json(json!({ "ok": true }))))
}

/// The setup steps after the first account were finished or skipped.
pub async fn finish_setup(State(app): State<AppState>, u: CurrentUser) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    app.update_settings(|s| {
        s.setup_pending = false;
        Ok(())
    })
    .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct LoginInput {
    pub email: String,
    pub password: String,
}

pub async fn login(
    State(app): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    Json(i): Json<LoginInput>,
) -> ApiResult<impl IntoResponse> {
    // Ten tries per person and place. The second limit catches guessing from many places at once.
    static FROM_HERE: LazyLock<Limiter> = LazyLock::new(|| Limiter::new(10, Duration::from_secs(900)));
    static ANYWHERE: LazyLock<Limiter> = LazyLock::new(|| Limiter::new(100, Duration::from_secs(900)));
    let email = i.email.trim().to_lowercase();
    let (who, place) = (email.clone(), format!("{} {email}", client_ip(peer, &headers)));
    if FROM_HERE.blocked(&place) || ANYWHERE.blocked(&who) {
        return Err(AppError::TooMany("Too many tries. Wait 15 minutes, then try again.".into()));
    }
    let row: Option<(i64, String)> = app
        .db
        .call(move |c| Ok(c.query_row("SELECT id, password_hash FROM users WHERE email=?", [&email], |r| Ok((r.get(0)?, r.get(1)?))).ok()))
        .await?;
    let (id, stored) = row.unzip();
    let correct = verify(&i.password, stored).await?;
    let Some(id) = id.filter(|_| correct) else {
        FROM_HERE.hit(&place);
        ANYWHERE.hit(&who);
        return Err(AppError::bad("Email or password is incorrect"));
    };
    FROM_HERE.clear(&place);
    let token = create_session(&app, id).await?;
    Ok(([(header::SET_COOKIE, session_cookie(&app, &token, SESSION_TTL_MS / 1000))], Json(json!({ "ok": true }))))
}

pub async fn logout(State(app): State<AppState>, headers: HeaderMap) -> ApiResult<impl IntoResponse> {
    if let Some(t) = session_token(&headers) {
        let h = sha256_hex(&t);
        app.db.call(move |c| Ok(c.execute("DELETE FROM sessions WHERE token_hash=?", [h])?)).await?;
    }
    Ok(([(header::SET_COOKIE, session_cookie(&app, "", 0))], Json(json!({ "ok": true }))))
}

#[derive(Deserialize)]
pub struct MeInput {
    pub name: Option<String>,
    pub email: Option<String>,
    pub current_password: Option<String>,
    pub new_password: Option<String>,
}

pub async fn update_me(State(app): State<AppState>, u: CurrentUser, headers: HeaderMap, Json(i): Json<MeInput>) -> ApiResult<Json<Value>> {
    let uid = u.id;
    let new_hash = match &i.new_password {
        Some(pw) if !pw.is_empty() => {
            validate_password(pw)?;
            let current: String = app.db.call(move |c| Ok(c.query_row("SELECT password_hash FROM users WHERE id=?", [uid], |r| r.get(0))?)).await?;
            if !verify(i.current_password.as_deref().unwrap_or_default(), Some(current)).await? {
                return Err(AppError::bad("Current password is incorrect"));
            }
            Some(hash(pw).await?)
        }
        _ => None,
    };
    if i.email.as_ref().is_some_and(|e| !valid_email(e)) {
        return Err(AppError::bad("Enter a valid email"));
    }
    let this_session = session_token(&headers).map(|t| sha256_hex(&t)).unwrap_or_default();
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            if let Some(n) = i.name.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty()) {
                tx.execute("UPDATE users SET name=? WHERE id=?", (n, uid))?;
            }
            if let Some(e) = i.email {
                tx.execute("UPDATE users SET email=? WHERE id=?", (e.trim().to_lowercase(), uid)).map_err(email_taken)?;
            }
            if let Some(h) = new_hash {
                tx.execute("UPDATE users SET password_hash=? WHERE id=?", (h, uid))?;
                // Someone who had the old password must not stay signed in elsewhere.
                tx.execute("DELETE FROM sessions WHERE user_id=? AND token_hash!=?", (uid, this_session))?;
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({ "ok": true })))
}

fn email_taken(e: rusqlite::Error) -> AppError {
    match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("A user with that email already exists".into()),
        o => o,
    }
}

// ---------- users ----------

pub async fn users(State(app): State<AppState>, _u: CurrentUser) -> ApiResult<Json<Value>> {
    let v = app
        .db
        .call(|c| {
            let mut st = c.prepare(
                "SELECT u.id, u.email, u.name, u.role, u.created_at, u.last_login_at,
                   (SELECT GROUP_CONCAT(t.name, '||') FROM teams t JOIN team_members tm ON tm.team_id=t.id WHERE tm.user_id=u.id)
                 FROM users u ORDER BY u.name COLLATE NOCASE",
            )?;
            let v: Vec<Value> = st
                .query_map([], |r| {
                    let teams: Option<String> = r.get(6)?;
                    Ok(json!({
                        "id": r.get::<_, i64>(0)?, "email": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)?,
                        "role": r.get::<_, String>(3)?, "created_at": r.get::<_, i64>(4)?, "last_login_at": r.get::<_, Option<i64>>(5)?,
                        "teams": teams.map(|t| t.split("||").map(String::from).collect::<Vec<_>>()).unwrap_or_default(),
                    }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(json!({ "users": v })))
}

#[derive(Deserialize)]
pub struct UserInput {
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub password: String,
    pub role: String,
}

impl UserInput {
    fn check(&self) -> ApiResult<Role> {
        if self.name.trim().is_empty() {
            return Err(AppError::bad("Name is required"));
        }
        if !valid_email(&self.email) {
            return Err(AppError::bad("Enter a valid email"));
        }
        Role::parse(&self.role).ok_or_else(|| AppError::bad("Role must be admin, editor or viewer"))
    }
}

pub async fn create_user(State(app): State<AppState>, u: CurrentUser, Json(i): Json<UserInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let role = i.check()?;
    validate_password(&i.password)?;
    let hash = hash(&i.password).await?;
    let now = now_ms();
    let id = app
        .db
        .call(move |c| {
            c.execute(
                "INSERT INTO users(email,name,password_hash,role,created_at) VALUES(?,?,?,?,?)",
                (i.email.trim().to_lowercase(), i.name.trim(), hash, role.as_str(), now),
            )
            .map_err(email_taken)?;
            Ok(c.last_insert_rowid())
        })
        .await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update_user(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(i): Json<UserInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let role = i.check()?;
    let hash = if i.password.is_empty() {
        None
    } else {
        validate_password(&i.password)?;
        Some(hash(&i.password).await?)
    };
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            let n = tx
                .execute("UPDATE users SET name=?, email=?, role=? WHERE id=?", (i.name.trim(), i.email.trim().to_lowercase(), role.as_str(), id))
                .map_err(email_taken)?;
            if n == 0 {
                return Err(AppError::NotFound);
            }
            if let Some(h) = hash {
                tx.execute("UPDATE users SET password_hash=? WHERE id=?", (h, id))?;
                tx.execute("DELETE FROM sessions WHERE user_id=?", [id])?;
            }
            let admins: i64 = tx.query_row("SELECT COUNT(*) FROM users WHERE role='admin'", [], |r| r.get(0))?;
            if admins == 0 {
                return Err(AppError::bad("nadi needs at least one admin"));
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_user(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    if id == u.id {
        return Err(AppError::bad("You can't remove yourself"));
    }
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM users WHERE id=?", [id])?;
            let admins: i64 = tx.query_row("SELECT COUNT(*) FROM users WHERE role='admin'", [], |r| r.get(0))?;
            if admins == 0 {
                return Err(AppError::bad("nadi needs at least one admin"));
            }
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- teams ----------

pub async fn teams(State(app): State<AppState>, _u: CurrentUser) -> ApiResult<Json<Value>> {
    let v = app
        .db
        .call(|c| {
            let mut st = c.prepare(
                "SELECT t.id, t.name, t.description, t.role, t.created_at,
                   (SELECT GROUP_CONCAT(user_id) FROM team_members WHERE team_id=t.id) FROM teams t ORDER BY t.name COLLATE NOCASE",
            )?;
            let v: Vec<Value> = st
                .query_map([], |r| {
                    let members: Option<String> = r.get(5)?;
                    Ok(json!({
                        "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "description": r.get::<_, String>(2)?,
                        "role": r.get::<_, String>(3)?, "created_at": r.get::<_, i64>(4)?,
                        "member_ids": members.map(|m| m.split(',').filter_map(|x| x.parse::<i64>().ok()).collect::<Vec<_>>()).unwrap_or_default(),
                    }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(json!({ "teams": v })))
}

#[derive(Deserialize)]
pub struct TeamInput {
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub role: String,
    #[serde(default)]
    pub member_ids: Vec<i64>,
}

impl TeamInput {
    fn check(&self) -> ApiResult<Role> {
        if self.name.trim().is_empty() {
            return Err(AppError::bad("Team name is required"));
        }
        Role::parse(&self.role).ok_or_else(|| AppError::bad("Role must be admin, editor or viewer"))
    }
}

fn name_taken(e: rusqlite::Error) -> AppError {
    match AppError::from(e) {
        AppError::Conflict(_) => AppError::Conflict("A team with that name already exists".into()),
        o => o,
    }
}

fn save_members(c: &rusqlite::Connection, id: i64, members: &[i64]) -> Result<(), AppError> {
    c.execute("DELETE FROM team_members WHERE team_id=?", [id])?;
    for m in members {
        c.execute("INSERT OR IGNORE INTO team_members(team_id,user_id) SELECT ?,id FROM users WHERE id=?", (id, m))?;
    }
    Ok(())
}

pub async fn create_team(State(app): State<AppState>, u: CurrentUser, Json(i): Json<TeamInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let role = i.check()?;
    let now = now_ms();
    let id = app
        .db
        .call(move |c| {
            let tx = c.transaction()?;
            tx.execute("INSERT INTO teams(name,description,role,created_at) VALUES(?,?,?,?)", (i.name.trim(), &i.description, role.as_str(), now)).map_err(name_taken)?;
            let id = tx.last_insert_rowid();
            save_members(&tx, id, &i.member_ids)?;
            tx.commit()?;
            Ok(id)
        })
        .await?;
    Ok(Json(json!({ "id": id })))
}

pub async fn update_team(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(i): Json<TeamInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let role = i.check()?;
    app.db
        .call(move |c| {
            let tx = c.transaction()?;
            let n = tx.execute("UPDATE teams SET name=?, description=?, role=? WHERE id=?", (i.name.trim(), &i.description, role.as_str(), id)).map_err(name_taken)?;
            if n == 0 {
                return Err(AppError::NotFound);
            }
            save_members(&tx, id, &i.member_ids)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete_team(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    app.db.call(move |c| Ok(c.execute("DELETE FROM teams WHERE id=?", [id])?)).await?;
    Ok(Json(json!({ "ok": true })))
}

// ---------- API tokens ----------

pub async fn tokens(State(app): State<AppState>, u: CurrentUser) -> ApiResult<Json<Value>> {
    let uid = u.id;
    let v = app
        .db
        .call(move |c| {
            let mut st = c.prepare("SELECT id, name, prefix, created_at, last_used_at FROM api_tokens WHERE user_id=? ORDER BY created_at DESC")?;
            let v: Vec<Value> = st
                .query_map([uid], |r| {
                    Ok(json!({ "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?, "prefix": r.get::<_, String>(2)?, "created_at": r.get::<_, i64>(3)?, "last_used_at": r.get::<_, Option<i64>>(4)? }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(json!({ "tokens": v })))
}

#[derive(Deserialize)]
pub struct TokenInput {
    pub name: String,
}

pub async fn create_token(State(app): State<AppState>, u: CurrentUser, Json(i): Json<TokenInput>) -> ApiResult<Json<Value>> {
    if u.via_token {
        return Err(AppError::bad("Create tokens from the dashboard"));
    }
    let token = format!("nadi_{}", random_token(20));
    let (hash, prefix, uid, now) = (sha256_hex(&token), token[..10].to_string(), u.id, now_ms());
    let name = if i.name.trim().is_empty() { "API token".to_string() } else { i.name.trim().to_string() };
    app.db
        .call(move |c| Ok(c.execute("INSERT INTO api_tokens(user_id,name,token_hash,prefix,created_at) VALUES(?,?,?,?,?)", (uid, name, hash, prefix, now))?))
        .await?;
    Ok(Json(json!({ "token": token })))
}

pub async fn delete_token(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let uid = u.id;
    app.db.call(move |c| Ok(c.execute("DELETE FROM api_tokens WHERE id=? AND user_id=?", (id, uid))?)).await?;
    Ok(Json(json!({ "ok": true })))
}

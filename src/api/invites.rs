//! Invite links: an admin picks an email and a role, the invited person picks their own name and password.

use crate::app::AppState;
use crate::auth::*;
use crate::error::{ApiResult, AppError};
use crate::notify::{email, Alert};
use crate::util::{now_ms, random_token, sha256_hex, valid_email, DAY_MS};
use axum::extract::{Path, State};
use axum::http::header;
use axum::response::IntoResponse;
use axum::Json;
use rusqlite::{Connection, OptionalExtension};
use serde::Deserialize;
use serde_json::{json, Value};

const TTL_DAYS: i64 = 7;

#[derive(Deserialize)]
pub struct InviteInput {
    pub email: String,
    pub role: String,
}

/// Creates a link, replacing any earlier one for the same email. Returns the token once: only its hash is stored.
fn insert(c: &mut Connection, email: &str, role: Role, now: i64) -> Result<String, AppError> {
    let token = random_token(24);
    let tx = c.transaction()?;
    let exists: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM users WHERE email=?)", [email], |r| r.get(0))?;
    if exists {
        return Err(AppError::Conflict(format!("{email} is already a member")));
    }
    tx.execute("DELETE FROM invites WHERE email=? OR expires_at<=?", (email, now))?;
    tx.execute(
        "INSERT INTO invites(token_hash,email,role,created_at,expires_at) VALUES(?,?,?,?,?)",
        (sha256_hex(&token), email, role.as_str(), now, now + TTL_DAYS * DAY_MS),
    )?;
    tx.commit()?;
    Ok(token)
}

fn find(c: &Connection, token: &str, now: i64) -> Result<(i64, String, String), AppError> {
    c.query_row("SELECT id,email,role FROM invites WHERE token_hash=? AND expires_at>?", (sha256_hex(token), now), |r| {
        Ok((r.get(0)?, r.get(1)?, r.get(2)?))
    })
    .optional()?
    .ok_or_else(|| AppError::bad("This invite link has expired or was already used. Ask for a new one."))
}

/// Uses the link up and creates the member, in one transaction so a link can't be used twice.
fn redeem(c: &mut Connection, token: &str, name: &str, hash: &str, now: i64) -> Result<i64, AppError> {
    let tx = c.transaction()?;
    let (id, email, role) = find(&tx, token, now)?;
    tx.execute("DELETE FROM invites WHERE id=?", [id])?;
    tx.execute("INSERT INTO users(email,name,password_hash,role,created_at) VALUES(?,?,?,?,?)", (email, name, hash, role, now)).map_err(
        |e| match AppError::from(e) {
            AppError::Conflict(_) => AppError::Conflict("You already have an account. Sign in instead.".into()),
            o => o,
        },
    )?;
    let user = tx.last_insert_rowid();
    tx.commit()?;
    Ok(user)
}

pub async fn list(State(app): State<AppState>, u: CurrentUser) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let rows: Vec<Value> = app
        .db
        .call(|c| {
            let mut st = c.prepare("SELECT id,email,role,created_at,expires_at FROM invites WHERE expires_at>? ORDER BY id")?;
            let rows = st
                .query_map([now_ms()], |r| {
                    Ok(json!({ "id": r.get::<_, i64>(0)?, "email": r.get::<_, String>(1)?, "role": r.get::<_, String>(2)?,
                        "created_at": r.get::<_, i64>(3)?, "expires_at": r.get::<_, i64>(4)? }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(rows)
        })
        .await?;
    Ok(Json(json!({ "invites": rows })))
}

pub async fn create(State(app): State<AppState>, u: CurrentUser, Json(i): Json<InviteInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    if !valid_email(&i.email) {
        return Err(AppError::bad("Enter a valid email"));
    }
    let role = Role::parse(&i.role).ok_or_else(|| AppError::bad("Role must be admin, editor or viewer"))?;
    let to = i.email.trim().to_lowercase();
    let addr = to.clone();
    let token = app.db.call(move |c| insert(c, &addr, role, now_ms())).await?;
    // The token sits after the #, so it never reaches proxy or server logs.
    let path = format!("/invite#{token}");
    let s = app.settings.read().clone();
    let (mut emailed, mut error) = (false, None);
    if email::configured(&s) {
        let title = format!("Join {} on nadi", s.site_name);
        let text = format!("{} invited you. Open the link to choose your password. It works for {TTL_DAYS} days.", u.name);
        let url = format!("{}{path}", app.base_url());
        let alert = Alert::new("invite", &title, &text, "info").url(url.clone());
        let html = email::render(&alert, &s.site_name, &s.brand, &app.public_url(), None, crate::lang::Lang::En);
        let text = format!("{text}\n\n{url}");
        match email::send(&s, &[to], &email::Mail { subject: &title, text: &text, html: &html, unsubscribe: None }).await {
            Ok(()) => emailed = true,
            Err(e) => error = Some(e.message),
        }
    }
    Ok(Json(json!({ "path": path, "days": TTL_DAYS, "emailed": emailed, "email_error": error })))
}

pub async fn delete(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    app.db.call(move |c| Ok(c.execute("DELETE FROM invites WHERE id=?", [id])?)).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct TokenInput {
    pub token: String,
}

pub async fn lookup(State(app): State<AppState>, Json(i): Json<TokenInput>) -> ApiResult<Json<Value>> {
    let (_, email, role) = app.db.call(move |c| find(c, &i.token, now_ms())).await?;
    Ok(Json(json!({ "email": email, "role": role })))
}

#[derive(Deserialize)]
pub struct AcceptInput {
    pub token: String,
    pub name: String,
    pub password: String,
}

pub async fn accept(State(app): State<AppState>, Json(i): Json<AcceptInput>) -> ApiResult<impl IntoResponse> {
    let name = i.name.trim().to_string();
    if name.is_empty() {
        return Err(AppError::bad("Name is required"));
    }
    validate_password(&i.password)?;
    // Check the link before the deliberately slow hash, so bad tokens stay cheap.
    let t = i.token.clone();
    app.db.call(move |c| find(c, &t, now_ms())).await?;
    let hash = hash(&i.password).await?;
    let id = app.db.call(move |c| redeem(c, &i.token, &name, &hash, now_ms())).await?;
    let token = create_session(&app, id).await?;
    Ok(([(header::SET_COOKIE, session_cookie(&app, &token, SESSION_TTL_MS / 1000))], Json(json!({ "ok": true }))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invite_links_work_once_and_expire() {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::migrate(&mut c).unwrap();
        let old = insert(&mut c, "a@b.co", Role::Editor, 0).unwrap();
        let token = insert(&mut c, "a@b.co", Role::Viewer, 0).unwrap();
        assert!(find(&c, &old, 1).is_err(), "a new link replaces the old one");
        assert_eq!(find(&c, &token, 1).unwrap().2, "viewer");
        assert!(find(&c, &token, TTL_DAYS * DAY_MS).is_err(), "links expire");
        let id = redeem(&mut c, &token, "Ana", "hash", 1).unwrap();
        let role: String = c.query_row("SELECT role FROM users WHERE id=?", [id], |r| r.get(0)).unwrap();
        assert_eq!(role, "viewer");
        assert!(redeem(&mut c, &token, "Eve", "hash", 1).is_err(), "links work once");
        assert!(insert(&mut c, "A@B.co", Role::Admin, 1).is_err(), "members can't be invited again");
    }
}

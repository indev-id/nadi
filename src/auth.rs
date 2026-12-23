//! Users, sessions, API tokens and role-based access.

use crate::app::AppState;
use crate::error::AppError;
use crate::util::{now_ms, random_token, sha256_hex};
use argon2::password_hash::{phc::PasswordHash, PasswordHasher, PasswordVerifier};
use argon2::Argon2;
use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::http::{header, HeaderMap};
use rusqlite::OptionalExtension;
use serde::{Deserialize, Serialize};

pub const SESSION_COOKIE: &str = "nadi_sid";
pub const SESSION_TTL_MS: i64 = 30 * 86_400_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    Viewer = 0,
    Editor = 1,
    Admin = 2,
}

impl Role {
    pub fn parse(s: &str) -> Option<Role> {
        match s {
            "viewer" => Some(Role::Viewer),
            "editor" => Some(Role::Editor),
            "admin" => Some(Role::Admin),
            _ => None,
        }
    }
    pub fn as_str(&self) -> &'static str {
        match self {
            Role::Viewer => "viewer",
            Role::Editor => "editor",
            Role::Admin => "admin",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct CurrentUser {
    pub id: i64,
    pub email: String,
    pub name: String,
    /// Role assigned directly to the user.
    pub own_role: Role,
    /// Effective role: highest of the user's own role and their teams' roles.
    pub role: Role,
    #[serde(skip)]
    pub via_token: bool,
}

impl CurrentUser {
    pub fn require(&self, role: Role) -> Result<(), AppError> {
        if self.role >= role {
            Ok(())
        } else {
            Err(AppError::Forbidden)
        }
    }
}

pub fn hash_password(pw: &str) -> Result<String, AppError> {
    // With a random salt of its own.
    Argon2::default()
        .hash_password(pw.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| AppError::Internal(e.to_string()))
}

fn verify_password(pw: &str, hash: &str) -> bool {
    PasswordHash::new(hash)
        .map(|h| Argon2::default().verify_password(pw.as_bytes(), &h).is_ok())
        .unwrap_or(false)
}

/// Hashing takes 19 MB and a full core on purpose. Only a few run at once, away from the threads that serve
/// requests and run checks, so a flood of sign-ins can't use up the memory or delay monitoring.
async fn slowly<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, AppError> {
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(3);
    let _slot = SLOTS.acquire().await.map_err(|e| AppError::Internal(e.to_string()))?;
    tokio::task::spawn_blocking(f).await.map_err(|e| AppError::Internal(e.to_string()))
}

pub async fn hash(pw: &str) -> Result<String, AppError> {
    let pw = pw.to_string();
    slowly(move || hash_password(&pw)).await?
}

/// Takes the same time when there is no hash, so the answer doesn't reveal which accounts exist.
pub async fn verify(pw: &str, hash: Option<String>) -> Result<bool, AppError> {
    static DUMMY: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| hash_password("nadi-timing-equalizer").unwrap_or_default());
    let pw = pw.to_string();
    slowly(move || match hash {
        Some(h) => verify_password(&pw, &h),
        None => {
            let _ = verify_password(&pw, &DUMMY);
            false
        }
    })
    .await
}

pub fn validate_password(pw: &str) -> Result<(), AppError> {
    if pw.chars().count() < 8 {
        return Err(AppError::bad("Password must be at least 8 characters"));
    }
    Ok(())
}

fn cookie_value(headers: &HeaderMap, name: &str) -> Option<String> {
    headers.get_all(header::COOKIE).iter().find_map(|v| {
        v.to_str().ok()?.split(';').find_map(|kv| {
            let (k, v) = kv.trim().split_once('=')?;
            (k == name).then(|| v.to_string())
        })
    })
}

fn bearer(headers: &HeaderMap) -> Option<String> {
    let v = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")).map(|s| s.trim().to_string())
}

const USER_SELECT: &str = "u.id, u.email, u.name, u.role, \
  (SELECT GROUP_CONCAT(t.role) FROM teams t JOIN team_members tm ON tm.team_id=t.id WHERE tm.user_id=u.id)";

fn row_to_user(r: &rusqlite::Row, via_token: bool) -> rusqlite::Result<CurrentUser> {
    let own = Role::parse(&r.get::<_, String>(3)?).unwrap_or(Role::Viewer);
    let teams: Option<String> = r.get(4)?;
    let role = teams
        .unwrap_or_default()
        .split(',')
        .filter_map(Role::parse)
        .fold(own, |a, b| a.max(b));
    Ok(CurrentUser { id: r.get(0)?, email: r.get(1)?, name: r.get(2)?, own_role: own, role, via_token })
}

pub async fn user_from_headers(app: &AppState, headers: &HeaderMap) -> Result<Option<CurrentUser>, AppError> {
    let now = now_ms();
    if let Some(tok) = bearer(headers) {
        let hash = sha256_hex(&tok);
        return app
            .db
            .call(move |c| {
                let sql = format!("SELECT {USER_SELECT}, a.id, a.last_used_at FROM api_tokens a JOIN users u ON u.id=a.user_id WHERE a.token_hash=?");
                let found = c.query_row(&sql, [&hash], |r| Ok((row_to_user(r, true)?, r.get::<_, i64>(5)?, r.get::<_, Option<i64>>(6)?)));
                match found {
                    Ok((u, tid, used)) => {
                        // To the minute is enough, and spares a write on every request.
                        if used.is_none_or(|t| t < now - 60_000) {
                            c.execute("UPDATE api_tokens SET last_used_at=? WHERE id=?", (now, tid))?;
                        }
                        Ok(Some(u))
                    }
                    Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                    Err(e) => Err(e.into()),
                }
            })
            .await;
    }
    let Some(sid) = cookie_value(headers, SESSION_COOKIE) else { return Ok(None) };
    let hash = sha256_hex(&sid);
    app.db
        .call(move |c| {
            let sql = format!("SELECT {USER_SELECT} FROM sessions s JOIN users u ON u.id=s.user_id WHERE s.token_hash=? AND s.expires_at>?");
            match c.query_row(&sql, (&hash, now), |r| row_to_user(r, false)) {
                Ok(u) => Ok(Some(u)),
                Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
                Err(e) => Err(e.into()),
            }
        })
        .await
}

impl FromRequestParts<AppState> for CurrentUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        user_from_headers(state, &parts.headers).await?.ok_or(AppError::Unauthorized)
    }
}

/// Optional variant, for pages that render differently when signed in.
pub struct MaybeUser(pub Option<CurrentUser>);

impl FromRequestParts<AppState> for MaybeUser {
    type Rejection = AppError;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self, Self::Rejection> {
        Ok(MaybeUser(user_from_headers(state, &parts.headers).await?))
    }
}

pub async fn create_session(app: &AppState, user_id: i64) -> Result<String, AppError> {
    let token = random_token(32);
    let hash = sha256_hex(&token);
    let now = now_ms();
    app.db
        .call(move |c| {
            c.execute(
                "INSERT INTO sessions(token_hash,user_id,created_at,expires_at) VALUES(?,?,?,?)",
                (&hash, user_id, now, now + SESSION_TTL_MS),
            )?;
            c.execute("UPDATE users SET last_login_at=? WHERE id=?", (now, user_id))?;
            Ok(())
        })
        .await?;
    Ok(token)
}

/// People who keep using nadi stay signed in: moves the end of the session once a day.
pub async fn extend_session(app: &AppState, token: &str) -> Result<bool, AppError> {
    let hash = sha256_hex(token);
    let until = now_ms() + SESSION_TTL_MS;
    app.db
        .call(move |c| {
            let end: Option<i64> = c.query_row("SELECT expires_at FROM sessions WHERE token_hash=?", [&hash], |r| r.get(0)).optional()?;
            let due = end.is_some_and(|e| e < until - 86_400_000);
            if due {
                c.execute("UPDATE sessions SET expires_at=? WHERE token_hash=?", (until, &hash))?;
            }
            Ok(due)
        })
        .await
}

pub fn session_cookie(app: &AppState, token: &str, max_age_s: i64) -> String {
    let secure = if app.base_url().starts_with("https://") { "; Secure" } else { "" };
    format!("{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={max_age_s}{secure}")
}

pub fn session_token(headers: &HeaderMap) -> Option<String> {
    cookie_value(headers, SESSION_COOKIE)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_from_older_versions_still_work() {
        let old = "$argon2id$v=19$m=19456,t=2,p=1$xFA2ZPYLdsizS8MfweHYGQ$rDfFwYozQGP5n3BoPFgzzQNiPB7XfrRwKXGM1prsmO8";
        assert!(verify_password("made with argon2 0.5", old) && !verify_password("another one", old));
        let new = hash_password("pässword").unwrap();
        assert!(new.starts_with("$argon2id$v=19$m=19456,t=2,p=1$") && verify_password("pässword", &new) && !verify_password("password", &new));
        assert_ne!(new, hash_password("pässword").unwrap());
    }
}

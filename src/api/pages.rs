use crate::app::AppState;
use crate::auth::{CurrentUser, Role};
use crate::error::{ApiResult, AppError};
use crate::models::*;
use crate::util::{now_ms, slugify};
use axum::extract::{Path, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

pub async fn list(State(app): State<AppState>, _u: CurrentUser) -> ApiResult<Json<Value>> {
    let public = app.public_url();
    let pages = app
        .db
        .call(move |c| {
            let mut st = c.prepare(&format!(
                "SELECT {PAGE_COLS}, (SELECT COUNT(*) FROM status_page_monitors WHERE page_id=status_pages.id),
                   (SELECT COUNT(*) FROM subscribers WHERE page_id=status_pages.id AND confirmed=1) FROM status_pages ORDER BY id"
            ))?;
            let v: Vec<Value> = st
                .query_map([], |r| {
                    let p = StatusPage::from_row(r)?;
                    let url = format!("{public}/status/{}", p.slug);
                    Ok(json!({ "page": p, "monitor_count": r.get::<_, i64>(13)?, "subscriber_count": r.get::<_, i64>(14)?, "url": url }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(json!({ "pages": pages })))
}

#[derive(Deserialize)]
pub struct PageInput {
    #[serde(default)]
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default = "d_true")]
    pub is_public: bool,
    #[serde(default = "d_true")]
    pub show_incidents: bool,
    #[serde(default = "d_true")]
    pub allow_subscribe: bool,
    #[serde(default)]
    pub footer: String,
    /// Left out = keep what the page already has.
    #[serde(default)]
    pub brand: Option<crate::brand::Brand>,
    /// "en", "id" or empty for the language of the site. Left out = keep it.
    #[serde(default)]
    pub language: Option<String>,
    /// An extra button. Left out = keep it, empty = no button.
    #[serde(default)]
    pub button_text: Option<String>,
    #[serde(default)]
    pub button_url: Option<String>,
    #[serde(default)]
    pub monitors: Vec<PageMonitor>,
}

fn brand_json(c: &rusqlite::Connection, b: &mut Option<crate::brand::Brand>) -> Result<Option<String>, AppError> {
    let Some(b) = b else { return Ok(None) };
    b.clean(c)?;
    Ok(Some(serde_json::to_string(b)?))
}
fn d_true() -> bool {
    true
}

/// The text and link of a page's own button, or a reason that makes sense to the person who typed them.
pub fn button(text: &str, url: &str) -> Result<(String, String), AppError> {
    let (text, mut url) = (text.trim().to_string(), url.trim().to_string());
    if text.is_empty() && url.is_empty() {
        return Ok((text, url));
    }
    if text.is_empty() || url.is_empty() {
        return Err(AppError::bad("The button needs both a text and a link"));
    }
    if text.chars().count() > 40 {
        return Err(AppError::bad("Keep the text of the button under 40 characters"));
    }
    let known = |u: &str| ["https://", "http://", "mailto:", "tel:"].iter().any(|p| u.to_ascii_lowercase().starts_with(p));
    if !known(&url) && !url.contains("://") {
        url = format!("{}{url}", if url.contains('@') && !url.contains('/') { "mailto:" } else { "https://" });
    }
    if !known(&url) || url.chars().any(|c| c.is_whitespace() || c.is_control()) || reqwest::Url::parse(&url).is_err() {
        return Err(AppError::bad("The button's link must be a web address, an email address or tel: with a phone number"));
    }
    Ok((text, url))
}

impl PageInput {
    fn normalize(&mut self) -> ApiResult<()> {
        self.title = self.title.trim().to_string();
        if self.title.is_empty() {
            return Err(AppError::bad("Title is required"));
        }
        let base = if self.slug.trim().is_empty() { &self.title } else { &self.slug };
        self.slug = slugify(base);
        if self.slug.is_empty() {
            return Err(AppError::bad("Slug can only contain letters, numbers and dashes"));
        }
        if self.language.as_deref().is_some_and(|l| !l.is_empty() && crate::lang::Lang::parse(l).is_none()) {
            return Err(AppError::bad("Status pages speak English (en) or Indonesian (id)"));
        }
        if self.button_text.is_some() || self.button_url.is_some() {
            let (text, url) = button(self.button_text.as_deref().unwrap_or_default(), self.button_url.as_deref().unwrap_or_default())?;
            (self.button_text, self.button_url) = (Some(text), Some(url));
        }
        Ok(())
    }
}

pub fn save_monitors(c: &rusqlite::Connection, id: i64, monitors: &[PageMonitor]) -> Result<(), AppError> {
    c.execute("DELETE FROM status_page_monitors WHERE page_id=?", [id])?;
    for (pos, m) in monitors.iter().enumerate() {
        c.execute(
            "INSERT OR IGNORE INTO status_page_monitors(page_id,monitor_id,section,position) SELECT ?,id,?,? FROM monitors WHERE id=?",
            rusqlite::params![id, m.section.trim(), pos as i64, m.monitor_id],
        )?;
    }
    Ok(())
}

pub async fn create(State(app): State<AppState>, u: CurrentUser, Json(mut i): Json<PageInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    i.normalize()?;
    let now = now_ms();
    let id = app
        .db
        .call(move |c| {
            let brand = brand_json(c, &mut i.brand)?.unwrap_or_else(|| "{}".into());
            let tx = c.transaction()?;
            tx.execute(
                "INSERT INTO status_pages(slug,title,description,is_public,show_incidents,allow_subscribe,footer,brand,language,button_text,button_url,created_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",
                rusqlite::params![i.slug, i.title, i.description, i.is_public, i.show_incidents, i.allow_subscribe, i.footer, brand, i.language.unwrap_or_default(), i.button_text.unwrap_or_default(), i.button_url.unwrap_or_default(), now],
            )
            .map_err(|e| match AppError::from(e) {
                AppError::Conflict(_) => AppError::Conflict("That slug is already used by another page".into()),
                other => other,
            })?;
            let id = tx.last_insert_rowid();
            save_monitors(&tx, id, &i.monitors)?;
            tx.commit()?;
            Ok(id)
        })
        .await?;
    app.pages.clear();
    Ok(Json(json!({ "id": id })))
}

pub async fn get(State(app): State<AppState>, _u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    let p = app
        .db
        .call(move |c| c.query_row(&format!("SELECT {PAGE_COLS} FROM status_pages WHERE id=?"), [id], StatusPage::from_row)?.with_monitors(c))
        .await?;
    let url = format!("{}/status/{}", app.public_url(), p.slug);
    Ok(Json(json!({ "page": p, "url": url })))
}

pub async fn update(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>, Json(mut i): Json<PageInput>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    i.normalize()?;
    app.db
        .call(move |c| {
            let brand = brand_json(c, &mut i.brand)?;
            let tx = c.transaction()?;
            let n = tx
                .execute(
                    "UPDATE status_pages SET slug=?,title=?,description=?,is_public=?,show_incidents=?,allow_subscribe=?,footer=?,brand=COALESCE(?,brand),language=COALESCE(?,language),button_text=COALESCE(?,button_text),button_url=COALESCE(?,button_url) WHERE id=?",
                    rusqlite::params![i.slug, i.title, i.description, i.is_public, i.show_incidents, i.allow_subscribe, i.footer, brand, i.language, i.button_text, i.button_url, id],
                )
                .map_err(|e| match AppError::from(e) {
                    AppError::Conflict(_) => AppError::Conflict("That slug is already used by another page".into()),
                    other => other,
                })?;
            if n == 0 {
                return Err(AppError::NotFound);
            }
            save_monitors(&tx, id, &i.monitors)?;
            tx.commit()?;
            Ok(())
        })
        .await?;
    app.pages.clear();
    Ok(Json(json!({ "ok": true })))
}

pub async fn delete(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    app.db.call(move |c| Ok(c.execute("DELETE FROM status_pages WHERE id=?", [id])?)).await?;
    app.pages.clear();
    Ok(Json(json!({ "ok": true })))
}

pub async fn subscribers(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    let v = app
        .db
        .call(move |c| {
            let mut st = c.prepare("SELECT id, kind, target, confirmed, created_at FROM subscribers WHERE page_id=? ORDER BY created_at DESC")?;
            let v: Vec<Value> = st
                .query_map([id], |r| {
                    Ok(json!({ "id": r.get::<_, i64>(0)?, "kind": r.get::<_, String>(1)?, "target": r.get::<_, String>(2)?, "confirmed": r.get::<_, bool>(3)?, "created_at": r.get::<_, i64>(4)? }))
                })?
                .collect::<Result<_, _>>()?;
            Ok(v)
        })
        .await?;
    Ok(Json(json!({ "subscribers": v })))
}

pub async fn delete_subscriber(State(app): State<AppState>, u: CurrentUser, Path(id): Path<i64>) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    app.db.call(move |c| Ok(c.execute("DELETE FROM subscribers WHERE id=?", [id])?)).await?;
    Ok(Json(json!({ "ok": true })))
}

#[cfg(test)]
mod tests {
    use super::button;

    #[test]
    fn buttons_lead_somewhere_sensible() {
        let url = |u: &str| button("Contact us", u).map(|b| b.1).ok();
        assert_eq!(url("acme.com/help").as_deref(), Some("https://acme.com/help"));
        assert_eq!(url("help@acme.com").as_deref(), Some("mailto:help@acme.com"));
        assert_eq!(url("tel:+62215550100").as_deref(), Some("tel:+62215550100"));
        assert_eq!(url("https://acme.com").as_deref(), Some("https://acme.com"));
        for bad in ["javascript:alert(1)", "data:text/html,x", "ftp://acme.com", "https://acme.com/a b", ""] {
            assert!(url(bad).is_none(), "{bad}");
        }
        assert_eq!(button("", " ").unwrap(), (String::new(), String::new()));
        assert!(button("", "https://acme.com").is_err());
    }
}

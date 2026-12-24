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
                    Ok(json!({ "page": p, "monitor_count": r.get::<_, i64>(11)?, "subscriber_count": r.get::<_, i64>(12)?, "url": url }))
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
                "INSERT INTO status_pages(slug,title,description,is_public,show_incidents,allow_subscribe,footer,brand,language,created_at) VALUES(?,?,?,?,?,?,?,?,?,?)",
                rusqlite::params![i.slug, i.title, i.description, i.is_public, i.show_incidents, i.allow_subscribe, i.footer, brand, i.language.unwrap_or_default(), now],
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
                    "UPDATE status_pages SET slug=?,title=?,description=?,is_public=?,show_incidents=?,allow_subscribe=?,footer=?,brand=COALESCE(?,brand),language=COALESCE(?,language) WHERE id=?",
                    rusqlite::params![i.slug, i.title, i.description, i.is_public, i.show_incidents, i.allow_subscribe, i.footer, brand, i.language, id],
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

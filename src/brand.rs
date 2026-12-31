//! Custom branding: logo, browser icon and main color.
//!
//! There is one site-wide [`Brand`] (Settings) and each status page may override any part of it.
//! Colors are adjusted per theme so text and buttons stay readable whatever color is picked.

use crate::app::AppState;
use crate::auth::{CurrentUser, Role};
use crate::error::{ApiResult, AppError};
use crate::util::now_ms;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

pub const MAX_UPLOAD: usize = 512 * 1024;

/// Empty strings mean "not set": the site falls back to nadi's look, a page falls back to the site.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Brand {
    /// `#rrggbb`
    pub accent: String,
    /// Uploaded asset ids, e.g. `1f0c….svg`.
    pub logo: String,
    pub logo_dark: String,
    pub icon: String,
    /// Shown when someone shares a link to a status page. A photo format, because chat apps and social networks don't show SVG.
    pub share: String,
    /// The logo already contains the name, so don't print the title next to it.
    pub logo_only: bool,
}

impl Brand {
    pub fn parse(json: &str) -> Brand {
        serde_json::from_str(json).unwrap_or_default()
    }

    /// Fill whatever this brand leaves unset from `site`.
    pub fn or(mut self, site: &Brand) -> Brand {
        if self.accent.is_empty() {
            self.accent = site.accent.clone();
        }
        // Logo files travel together: a page logo must not be paired with the site's dark variant.
        if self.logo.is_empty() && self.logo_dark.is_empty() {
            self.logo = site.logo.clone();
            self.logo_dark = site.logo_dark.clone();
            self.logo_only = site.logo_only;
            if self.icon.is_empty() {
                self.icon = site.icon.clone();
            }
            if self.share.is_empty() {
                self.share = site.share.clone();
            }
        }
        self
    }

    /// Normalize the color and make sure every referenced file exists.
    pub fn clean(&mut self, c: &Connection) -> Result<(), AppError> {
        self.accent = if self.accent.trim().is_empty() {
            String::new()
        } else {
            let rgb = parse_hex(&self.accent).ok_or_else(|| AppError::bad("Colors must look like #1A73E8"))?;
            to_hex(rgb)
        };
        if self.share.ends_with(".svg") {
            return Err(AppError::bad("Use a PNG or JPG for the link preview. Other apps don't show SVG there"));
        }
        for id in [&self.logo, &self.logo_dark, &self.icon, &self.share] {
            if !id.is_empty() && c.query_row("SELECT 1 FROM brand_assets WHERE id=?", [id], |_| Ok(())).is_err() {
                return Err(AppError::bad("That image is no longer available, please upload it again"));
            }
        }
        Ok(())
    }

    pub fn has_logo(&self) -> bool {
        !self.logo.is_empty() || !self.logo_dark.is_empty()
    }

    /// Logo for light and dark backgrounds; one file serves both when only one was uploaded.
    pub fn logos(&self) -> Option<(&str, &str)> {
        match (self.logo.as_str(), self.logo_dark.as_str()) {
            ("", "") => None,
            (l, "") => Some((l, l)),
            ("", d) => Some((d, d)),
            (l, d) => Some((l, d)),
        }
    }

    pub fn icon_url(&self) -> String {
        let id = if !self.icon.is_empty() { &self.icon } else { self.logos().map(|l| l.0).unwrap_or("") };
        if id.is_empty() {
            crate::assets::address("favicon.svg")
        } else {
            format!("/brand/{id}")
        }
    }

    /// The picture for link previews, and whether it was made for that (and is wide) or is just the logo.
    pub fn share_image(&self) -> Option<(String, bool)> {
        if !self.share.is_empty() {
            return Some((format!("/brand/{}", self.share), true));
        }
        [&self.icon, &self.logo, &self.logo_dark].into_iter().find(|id| !id.is_empty() && !id.ends_with(".svg")).map(|id| (format!("/brand/{id}"), false))
    }

    /// CSS custom properties for one theme, or nothing when the default black/white look applies.
    fn vars(&self, dark: bool) -> String {
        match Palette::new(&self.accent, dark) {
            Some(p) => format!("--accent:{0};--accent-fg:{1};--cta:{0};--cta-fg:{1};--accent-text:{2};--chart:{2};--nav:{2};--ring:{2}44;", p.fill, p.fg, p.text),
            None => String::new(),
        }
    }

    /// `<style>` for server-rendered pages, which follow the visitor's system theme until they pick one.
    pub fn public_style(&self) -> String {
        if self.vars(false).is_empty() {
            return String::new();
        }
        let (light, dark) = (self.vars(false), self.vars(true));
        format!("<style>:root{{{light}}}@media(prefers-color-scheme:dark){{:root:not([data-theme=light]){{{dark}}}}}:root[data-theme=dark]{{{dark}}}</style>")
    }

    /// CSS for the dashboard, which has its own theme switch.
    pub fn dashboard_css(&self) -> String {
        if self.vars(false).is_empty() {
            return String::new();
        }
        format!(":root[data-theme='light']{{{}}}:root[data-theme='dark']{{{}}}", self.vars(false), self.vars(true))
    }
}

pub fn site(app: &AppState) -> Brand {
    app.settings.read().brand.clone()
}

// ---------------------------------------------------------------- colors

type Rgb = [f64; 3];

const INK: &str = "#0a0a0b";
const WHITE: &str = "#ffffff";

#[derive(Debug, PartialEq, Serialize)]
pub struct Palette {
    /// Button and switch background.
    pub fill: String,
    /// Text on top of `fill`.
    pub fg: String,
    /// The same hue, readable as text or a thin line on the page background.
    pub text: String,
}

impl Palette {
    /// `None` for no color, pure black or pure white: those mean the default monochrome look.
    pub fn new(accent: &str, dark: bool) -> Option<Palette> {
        let rgb = parse_hex(accent)?;
        if rgb.iter().all(|c| *c <= 16.0) || rgb.iter().all(|c| *c >= 245.0) {
            return None;
        }
        let bg = if dark { [25.0; 3] } else { [255.0; 3] };
        let fill = readable(rgb, bg, 1.5, dark);
        let white = contrast(fill, [255.0; 3]);
        let fg = if white >= 4.5 || white >= contrast(fill, [0.0; 3]) { WHITE } else { "#000000" };
        Some(Palette { fill: to_hex(fill), fg: fg.into(), text: to_hex(readable(rgb, bg, 4.5, dark)) })
    }
}

/// Nudge a color toward white (dark theme) or black (light theme) until it reaches `min` contrast.
fn readable(rgb: Rgb, bg: Rgb, min: f64, dark: bool) -> Rgb {
    let toward = if dark { 255.0 } else { 0.0 };
    (0..=20).map(|i| rgb.map(|c| (c + (toward - c) * i as f64 / 20.0).round())).find(|c| contrast(*c, bg) >= min).unwrap_or([toward; 3])
}

fn luminance(rgb: Rgb) -> f64 {
    let [r, g, b] = rgb.map(|c| {
        let c = c / 255.0;
        if c <= 0.03928 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// WCAG contrast ratio, 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f64 {
    let (a, b) = (luminance(a), luminance(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn parse_hex(s: &str) -> Option<Rgb> {
    let h = s.trim().trim_start_matches('#');
    if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let full = match h.len() {
        3 => h.chars().flat_map(|c| [c, c]).collect::<String>(),
        6 => h.to_string(),
        _ => return None,
    };
    let n = u32::from_str_radix(&full, 16).ok()?;
    Some([(n >> 16 & 255) as f64, (n >> 8 & 255) as f64, (n & 255) as f64])
}

fn to_hex(rgb: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", rgb[0] as u8, rgb[1] as u8, rgb[2] as u8)
}

// ---------------------------------------------------------------- files

/// Decide the type from the bytes, never from what the client claims.
fn sniff(b: &[u8]) -> Option<(&'static str, &'static str)> {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some(("png", "image/png"));
    }
    if b.starts_with(b"\xff\xd8\xff") {
        return Some(("jpg", "image/jpeg"));
    }
    if b.starts_with(b"GIF8") {
        return Some(("gif", "image/gif"));
    }
    if b.len() > 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" {
        return Some(("webp", "image/webp"));
    }
    let head = std::str::from_utf8(b).ok()?.trim_start_matches('\u{feff}').trim_start();
    if head.starts_with("<svg") || ((head.starts_with("<?xml") || head.starts_with("<!--") || head.starts_with("<!DOCTYPE svg")) && head.contains("<svg")) {
        return Some(("svg", "image/svg+xml"));
    }
    None
}

/// Store an image and return its content-addressed id.
pub fn store(c: &Connection, bytes: &[u8]) -> Result<String, AppError> {
    if bytes.len() > MAX_UPLOAD {
        return Err(AppError::bad("Images can be up to 512 KB"));
    }
    let (ext, mime) = sniff(bytes).ok_or_else(|| AppError::bad("Use an SVG, PNG, JPG, WebP or GIF image"))?;
    let id = format!("{}.{ext}", &hex::encode(Sha256::digest(bytes))[..20]);
    c.execute(
        "INSERT INTO brand_assets(id,mime,bytes,created_at) VALUES(?,?,?,?) ON CONFLICT(id) DO UPDATE SET created_at=excluded.created_at",
        rusqlite::params![id, mime, bytes, now_ms()],
    )?;
    Ok(id)
}

/// Drop uploads nothing points at any more (kept for a day so an open form can still be saved).
pub fn prune(c: &Connection) -> rusqlite::Result<usize> {
    c.execute(
        "DELETE FROM brand_assets WHERE created_at < ?
           AND NOT EXISTS (SELECT 1 FROM settings WHERE instr(value, brand_assets.id))
           AND NOT EXISTS (SELECT 1 FROM status_pages WHERE instr(brand, brand_assets.id))",
        [now_ms() - crate::util::DAY_MS],
    )
}

/// `GET /brand/{id}` on both listeners.
pub async fn serve(State(app): State<AppState>, Path(id): Path<String>) -> Response {
    let row: Option<(String, Vec<u8>)> = app
        .db
        .call(move |c| Ok(c.query_row("SELECT mime, bytes FROM brand_assets WHERE id=?", [id], |r| Ok((r.get(0)?, r.get(1)?))).ok()))
        .await
        .ok()
        .flatten();
    let Some((mime, bytes)) = row else { return StatusCode::NOT_FOUND.into_response() };
    (
        [
            (header::CONTENT_TYPE, mime.as_str()),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            // An uploaded SVG opened directly must not be able to run scripts on this origin.
            (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; img-src data:; sandbox"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response()
}

// ---------------------------------------------------------------- admin API

/// Everything the dashboard needs to paint itself.
pub fn dashboard_json(app: &AppState) -> Value {
    let b = site(app);
    json!({ "accent": b.accent, "logo": b.logo, "logo_dark": b.logo_dark, "icon": b.icon, "share": b.share, "logo_only": b.logo_only, "css": b.dashboard_css(), "icon_url": b.icon_url() })
}

pub async fn upload(State(app): State<AppState>, u: CurrentUser, body: Bytes) -> ApiResult<Json<Value>> {
    u.require(Role::Editor)?;
    let id = app.db.call(move |c| store(c, &body)).await?;
    Ok(Json(json!({ "url": format!("/brand/{id}"), "id": id })))
}

pub async fn update(State(app): State<AppState>, u: CurrentUser, Json(mut b): Json<Brand>) -> ApiResult<Json<Value>> {
    u.require(Role::Admin)?;
    let b = app
        .db
        .call(move |c| {
            b.clean(c)?;
            Ok(b)
        })
        .await?;
    app.update_settings(|s| {
        s.brand = b;
        Ok(())
    })
    .await?;
    Ok(Json(dashboard_json(&app)))
}

#[derive(Deserialize)]
pub struct PaletteQuery {
    #[serde(default)]
    accent: String,
}

/// Preview of the adjusted colors while someone is picking one.
pub async fn palette(_u: CurrentUser, Query(q): Query<PaletteQuery>) -> ApiResult<Json<Value>> {
    if !q.accent.is_empty() && parse_hex(&q.accent).is_none() {
        return Err(AppError::bad("Colors must look like #1A73E8"));
    }
    let default = |dark: bool| {
        let (a, b) = if dark { (WHITE, INK) } else { (INK, WHITE) };
        Palette { fill: a.into(), fg: b.into(), text: a.into() }
    };
    let get = |dark| Palette::new(&q.accent, dark).unwrap_or_else(|| default(dark));
    Ok(Json(json!({ "light": get(false), "dark": get(true) })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_color_stays_readable() {
        for accent in ["#ffd60a", "#0b1f4b", "#6d4aff", "#f97316", "#fafafa", "#1a1a2e", "#00ff00", "#e5484d", "#777"] {
            for (dark, bg) in [(false, [255.0; 3]), (true, [25.0; 3])] {
                let Some(p) = Palette::new(accent, dark) else { continue };
                let on = contrast(parse_hex(&p.fill).unwrap(), parse_hex(&p.fg).unwrap());
                assert!(on >= 4.5, "{accent} dark={dark}: button text {on:.2}");
                assert!(contrast(parse_hex(&p.text).unwrap(), bg) >= 4.5, "{accent} dark={dark}: text");
            }
        }
        assert!(Palette::new("#000", true).is_none() && Palette::new("", false).is_none());
    }

    #[test]
    fn uploads_are_sniffed_not_trusted() {
        assert_eq!(sniff(b"\x89PNG\r\n\x1a\n....").unwrap().0, "png");
        assert_eq!(sniff(b"<?xml version=\"1.0\"?>\n<svg/>").unwrap().0, "svg");
        assert!(sniff(b"<html><svg/></html>").is_none());
        assert!(sniff(b"#!/bin/sh").is_none());
    }

    #[test]
    fn pages_inherit_what_they_do_not_set() {
        let site = Brand { accent: "#111111".into(), logo: "a.svg".into(), logo_dark: "b.svg".into(), logo_only: true, ..Default::default() };
        let page = Brand { logo: "c.svg".into(), ..Default::default() }.or(&site);
        assert_eq!((page.accent.as_str(), page.logos(), page.logo_only), ("#111111", Some(("c.svg", "c.svg")), false));
        assert_eq!(Brand::default().or(&site), site);
    }

    #[test]
    fn rejects_css_injection_in_colors() {
        assert!(parse_hex("red;}body{display:none").is_none());
        assert!(parse_hex("#12345").is_none());
        assert_eq!(to_hex(parse_hex("#ABC").unwrap()), "#aabbcc");
    }
}

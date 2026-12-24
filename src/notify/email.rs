//! SMTP delivery (rustls, no OpenSSL) and the branded HTML email template.

use super::{Alert, Fail};
use crate::brand::{Brand, Palette};
use crate::app::Settings;
use crate::lang::Lang;
use crate::util::esc;
use lettre::message::header::{HeaderName, HeaderValue};
use lettre::message::{Mailbox, MultiPart};
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::PoolConfig;
use lettre::{AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor};
use parking_lot::Mutex;
use std::time::Duration;

pub fn configured(s: &Settings) -> bool {
    !s.smtp_host.trim().is_empty() && !s.smtp_from.trim().is_empty()
}

pub struct Mail<'a> {
    pub subject: &'a str,
    pub text: &'a str,
    pub html: &'a str,
    /// Mail programs show their own unsubscribe button for this address.
    pub unsubscribe: Option<&'a str>,
}

type Transport = AsyncSmtpTransport<Tokio1Executor>;

/// The connection to the mail server, kept while the settings stay the same. Providers limit how many
/// connections they accept, so all mail shares a few.
fn transport(s: &Settings) -> Result<Transport, Fail> {
    static KEPT: Mutex<Option<(String, Transport)>> = Mutex::new(None);
    let key = [&s.smtp_host, &s.smtp_port.to_string(), &s.smtp_security, &s.smtp_user, &s.smtp_pass].map(String::as_str).join("\0");
    let mut kept = KEPT.lock();
    if let Some((_, t)) = kept.as_ref().filter(|(k, _)| *k == key) {
        return Ok(t.clone());
    }
    let host = s.smtp_host.trim();
    let builder = match s.smtp_security.as_str() {
        "tls" => Transport::relay(host).map_err(|e| Fail::permanent(e.to_string()))?,
        "none" => Transport::builder_dangerous(host),
        _ => Transport::starttls_relay(host).map_err(|e| Fail::permanent(e.to_string()))?,
    };
    let mut builder = builder.port(s.smtp_port).timeout(Some(Duration::from_secs(20))).pool_config(PoolConfig::new().max_size(5));
    if !s.smtp_user.is_empty() {
        builder = builder.credentials(Credentials::new(s.smtp_user.clone(), s.smtp_pass.clone()));
    }
    let t = builder.build();
    *kept = Some((key, t.clone()));
    Ok(t)
}

/// One message per recipient. One bad address doesn't keep the others from getting theirs.
pub async fn send(s: &Settings, to: &[String], mail: &Mail<'_>) -> Result<(), Fail> {
    if !configured(s) {
        return Err(Fail::permanent("SMTP is not configured (Settings → Email)"));
    }
    if to.is_empty() {
        return Err(Fail::permanent("no recipients"));
    }
    if crate::demo::active() {
        return Ok(());
    }
    let transport = transport(s)?;
    let from: Mailbox = s.smtp_from.trim().parse().map_err(|e| Fail::permanent(format!("invalid From address: {e}")))?;
    let (mut errors, mut again) = (vec![], vec![]);
    for rcpt in to {
        if let Err(f) = send_one(&transport, &from, rcpt, mail).await {
            errors.push(if to.len() > 1 { format!("{rcpt}: {}", f.message) } else { f.message });
            if !f.permanent {
                again.push(rcpt.clone());
            }
        }
    }
    if errors.is_empty() {
        return Ok(());
    }
    Err(Fail { permanent: again.is_empty(), only: again, ..Fail::new(errors.join("; ")) })
}

async fn send_one(transport: &Transport, from: &Mailbox, rcpt: &str, mail: &Mail<'_>) -> Result<(), Fail> {
    let to: Mailbox = rcpt.parse().map_err(|e| Fail::permanent(format!("invalid recipient: {e}")))?;
    let mut msg = Message::builder()
        .from(from.clone())
        .to(to)
        .subject(mail.subject)
        .multipart(MultiPart::alternative_plain_html(mail.text.to_string(), mail.html.to_string()))
        .map_err(|e| Fail::permanent(e.to_string()))?;
    if let Some(u) = mail.unsubscribe {
        let h = msg.headers_mut();
        h.insert_raw(HeaderValue::new(HeaderName::new_from_ascii_str("List-Unsubscribe"), format!("<{u}>")));
        h.insert_raw(HeaderValue::new(HeaderName::new_from_ascii_str("List-Unsubscribe-Post"), "List-Unsubscribe=One-Click".into()));
    }
    transport.send(msg).await.map(|_| ()).map_err(|e| Fail { permanent: e.is_permanent(), ..Fail::new(e.to_string()) })
}

pub fn render(a: &Alert, name: &str, brand: &Brand, public_url: &str, unsubscribe: Option<&str>, lang: Lang) -> String {
    let (fill, fg) = Palette::new(&brand.accent, false).map(|p| (p.fill, p.fg)).unwrap_or(("#0A0A0B".into(), "#ffffff".into()));
    // Mail clients don't render SVG or WebP, so those brands fall back to the name.
    let logo = brand
        .logos()
        .filter(|(l, _)| l.ends_with(".png") || l.ends_with(".jpg") || l.ends_with(".gif"))
        .map(|(l, _)| format!(r#"<img src="{}/brand/{l}" alt="{}" height="28" style="height:28px;vertical-align:middle;border:0">"#, esc(public_url), esc(name)));
    let header = match logo {
        Some(img) if brand.logo_only => img,
        Some(img) => format!(r#"{img}<span style="vertical-align:middle;margin-left:10px">{}</span>"#, esc(name)),
        None => esc(name),
    };
    let button = a
        .url
        .as_ref()
        .map(|u| format!(r#"<a href="{}" style="display:inline-block;background:{fill};color:{fg};text-decoration:none;padding:10px 18px;border-radius:10px;font-weight:600;font-size:14px">{}</a>"#, esc(u), lang.t("View details")))
        .unwrap_or_default();
    let unsub = unsubscribe
        .map(|u| format!(r#"<p style="margin:16px 0 0;font-size:12px;color:#8A8A8F">{} <a href="{}" style="color:#8A8A8F">{}</a></p>"#, lang.t("You're receiving this because you subscribed to updates."), esc(u), lang.t("Unsubscribe")))
        .unwrap_or_default();
    format!(
        r#"<!doctype html><html><body style="margin:0;background:#F4F4F5;font-family:-apple-system,'Segoe UI',Roboto,Helvetica,Arial,sans-serif;color:#0A0A0B">
<div style="max-width:560px;margin:0 auto;padding:32px 16px">
  <div style="font-weight:800;font-size:18px;letter-spacing:-0.02em;margin-bottom:16px">{header}</div>
  <div style="background:#fff;border:1px solid #E7E7EA;border-radius:14px;overflow:hidden">
    <div style="height:4px;background:{color}"></div>
    <div style="padding:24px">
      <h1 style="margin:0 0 8px;font-size:20px;line-height:1.3">{title}</h1>
      <p style="margin:0 0 20px;font-size:15px;line-height:1.55;color:#3F3F46">{message}</p>
      {button}
      <p style="margin:20px 0 0;font-size:12px;color:#8A8A8F">{time}</p>
    </div>
  </div>
  {unsub}
  <p style="margin:16px 0 0;font-size:12px;color:#8A8A8F">{sent}</p>
</div></body></html>"#,
        color = a.color(),
        title = esc(&a.title),
        message = esc(&a.message).replace('\n', "<br>"),
        time = lang.time(a.timestamp),
        sent = lang.t("Sent by nadi, open-source uptime monitoring"),
    )
}

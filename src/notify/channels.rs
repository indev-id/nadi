//! Notification providers. Each one maps an [`Alert`] to the provider's native format.

use super::{email, template, Alert, Fail};
use crate::app::AppState;
use crate::engine::checks::{read_up_to, root_cause, truncate};
use crate::models::Channel;
use crate::util::esc;
use hmac::{Hmac, KeyInit, Mac};
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE};
use serde_json::{json, Value};
use sha2::Sha256;

pub const KINDS: &[&str] = &[
    "slack", "discord", "telegram", "teams", "google_chat", "mattermost", "rocketchat", "ntfy", "gotify", "pushover", "pagerduty",
    "opsgenie", "webhook", "email",
];

fn s<'a>(cfg: &'a Value, k: &str) -> &'a str {
    cfg.get(k).and_then(|v| v.as_str()).map(str::trim).unwrap_or("")
}

fn require<'a>(cfg: &'a Value, k: &str) -> Result<&'a str, String> {
    let v = s(cfg, k);
    if v.is_empty() {
        Err(format!("missing '{k}'"))
    } else {
        Ok(v)
    }
}

/// Validate config at save time so typos surface immediately.
pub fn validate(kind: &str, cfg: &Value) -> Result<(), String> {
    let need: &[&str] = match kind {
        "slack" | "discord" | "teams" | "google_chat" | "mattermost" | "rocketchat" => &["webhook_url"],
        "telegram" => &["bot_token", "chat_id"],
        "ntfy" => &["topic"],
        "gotify" => &["server", "token"],
        "pushover" => &["user_key", "app_token"],
        "pagerduty" => &["routing_key"],
        "opsgenie" => &["api_key"],
        "webhook" => &["url"],
        "email" => &["to"],
        _ => return Err(format!("unknown channel type '{kind}'")),
    };
    for k in need {
        require(cfg, k)?;
    }
    for k in ["webhook_url", "url", "server"] {
        let v = s(cfg, k);
        if !v.is_empty() && !(v.starts_with("https://") || v.starts_with("http://")) {
            return Err(format!("'{k}' must be an http(s) URL"));
        }
    }
    mention(kind, s(cfg, "mention"))?;
    if kind == "webhook" {
        template::validate(s(cfg, "url"), &s(cfg, "method").to_uppercase(), s(cfg, "format"), s(cfg, "body"))?;
    }
    Ok(())
}

/// Whom to mention, as the service wants it written. People type "@here" and IDs separated by commas or spaces.
fn mention(kind: &str, list: &str) -> Result<String, String> {
    let words = list.split([',', ' ', '\n']).map(str::trim).filter(|w| !w.is_empty());
    let id = |w: &str, first: &[char]| w.len() >= 7 && w.starts_with(first) && w.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    let digits = |w: &str| w.len() >= 5 && w.bytes().all(|b| b.is_ascii_digit());
    let out: Vec<String> = words
        .map(|w| {
            // Already in the form of the service.
            let done = w.starts_with('<') && w.ends_with('>');
            Ok(match (kind, w.trim_start_matches('@')) {
                ("slack" | "discord" | "google_chat", _) if done => w.to_string(),
                ("slack", n @ ("channel" | "here" | "everyone")) => format!("<!{n}>"),
                ("slack", n) if id(n, &['U', 'W']) => format!("<@{n}>"),
                ("slack", n) if id(n, &['S']) => format!("<!subteam^{n}>"),
                ("slack", _) => return Err(format!("Slack can't mention {w}. Use @channel, @here, or a member ID such as U012AB3CD")),
                ("discord", n @ ("everyone" | "here")) => format!("@{n}"),
                ("discord", n) if digits(n) => format!("<@{n}>"),
                ("discord", n) if n.strip_prefix('&').is_some_and(digits) => format!("<@{n}>"),
                ("discord", _) => return Err(format!("Discord can't mention {w}. Use @everyone, @here, a user ID, or & and a role ID")),
                ("google_chat", "all") => "<users/all>".into(),
                ("google_chat", n) if digits(n) => format!("<users/{n}>"),
                ("google_chat", _) => return Err(format!("Google Chat can't mention {w}. Use @all or a user ID")),
                ("telegram" | "mattermost" | "rocketchat", n) if !n.is_empty() && n.chars().all(|c| c.is_alphanumeric() || "_-.".contains(c)) => format!("@{n}"),
                ("telegram" | "mattermost" | "rocketchat", _) => return Err(format!("{w} is not a username")),
                _ => return Ok(String::new()),
            })
        })
        .collect::<Result<_, String>>()?;
    Ok(out.join(" ").trim().to_string())
}

/// Services refuse a whole message when one part is too long, so long texts are cut to what each of them takes.
fn fit(kind: &str, a: &Alert) -> Alert {
    let (title, message) = match kind {
        "opsgenie" => (125, 10_000),
        "pushover" => (240, 1_000),
        "discord" => (240, 4_000),
        "ntfy" => (200, 900),
        "slack" | "mattermost" | "rocketchat" => (300, 3_000),
        "webhook" | "email" => return a.clone(),
        _ => (300, 3_000),
    };
    let mut a = Alert { title: truncate(&a.title, title), message: truncate(&a.message, message), ..a.clone() };
    if let Some(m) = &mut a.monitor {
        for k in ["name", "target"] {
            m[k] = truncate(m[k].as_str().unwrap_or(""), 300).into();
        }
    }
    match kind {
        // Slack reads <!channel> in any text as "notify everyone".
        "slack" => map_text(a, |s| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")),
        // Google Chat does the same with <users/all>, and has no way to escape it.
        "google_chat" => map_text(a, |s| s.replace('<', "‹").replace('>', "›")),
        _ => a,
    }
}

fn map_text(mut a: Alert, f: impl Fn(&str) -> String) -> Alert {
    a.title = f(&a.title);
    a.message = f(&a.message);
    if let Some(m) = &mut a.monitor {
        for k in ["name", "target"] {
            m[k] = f(m[k].as_str().unwrap_or("")).into();
        }
    }
    a
}

/// `only` limits an email channel to the recipients that a previous try didn't reach.
pub async fn deliver(app: &AppState, ch: &Channel, a: &Alert, only: &[String]) -> Result<(), Fail> {
    if crate::demo::active() {
        return crate::demo::deliver(ch).await.map_err(Fail::permanent);
    }
    let a = &fit(&ch.kind, a);
    match ch.kind.as_str() {
        "email" => deliver_email(app, ch, a, only).await,
        "webhook" => deliver_webhook(app, ch, a).await,
        _ => {
            let Some(req) = request(app, ch, a).map_err(Fail::permanent)? else { return Ok(()) };
            check(req.send().await).await
        }
    }
}

/// The request for a service, or nothing when it has no use for this kind of alert.
fn request(app: &AppState, ch: &Channel, a: &Alert) -> Result<Option<reqwest::RequestBuilder>, String> {
    let cfg = &ch.config;
    let link = a.url.clone().unwrap_or_else(|| app.base_url());
    // Only for outages and critical incidents. Something odd that was stored long ago is sent as it is.
    let mention = match a.severity.as_str() {
        "critical" => mention(&ch.kind, s(cfg, "mention")).unwrap_or_else(|_| s(cfg, "mention").to_string()),
        _ => String::new(),
    };
    let after = |text: String| if mention.is_empty() { text } else { format!("{mention} {text}") };
    Ok(Some(match ch.kind.as_str() {
        "slack" | "mattermost" | "rocketchat" => {
            let mut fields = vec![];
            if let Some(m) = &a.monitor {
                fields.push(json!({ "title": "Monitor", "value": m["name"], "short": true }));
                fields.push(json!({ "title": "Target", "value": m["target"], "short": true }));
            }
            let body = json!({
                "username": "nadi",
                "text": format!("{} {}", a.emoji(), after(a.title.clone())),
                "attachments": [{
                    "color": a.color(),
                    "fallback": a.title,
                    "title": a.title,
                    "title_link": link,
                    "text": a.message,
                    "fields": fields,
                    "footer": format!("nadi · {}", a.event),
                    "ts": a.timestamp / 1000,
                }]
            });
            post_json(app, require(cfg, "webhook_url")?, &body, &[])
        }
        "discord" => {
            let color = i64::from_str_radix(a.color().trim_start_matches('#'), 16).unwrap_or(0);
            let mut fields = vec![];
            if let Some(m) = &a.monitor {
                fields.push(json!({ "name": "Monitor", "value": m["name"], "inline": true }));
                fields.push(json!({ "name": "Target", "value": m["target"], "inline": true }));
            }
            let mut body = json!({
                "username": "nadi",
                "embeds": [{
                    "title": format!("{} {}", a.emoji(), a.title),
                    "description": a.message,
                    "url": link,
                    "color": color,
                    "fields": fields,
                    "timestamp": chrono::DateTime::from_timestamp_millis(a.timestamp).map(|d| d.to_rfc3339()),
                    "footer": { "text": format!("nadi · {}", a.event) }
                }]
            });
            // Discord only notifies people who are mentioned outside of the embed.
            if !mention.is_empty() {
                body["content"] = mention.into();
            }
            post_json(app, require(cfg, "webhook_url")?, &body, &[])
        }
        "telegram" => {
            let token = require(cfg, "bot_token")?;
            let mut text = format!("{} <b>{}</b>\n{}\n\n<a href=\"{}\">Open in nadi</a>", a.emoji(), esc(&a.title), esc(&a.message), esc(&link));
            if !mention.is_empty() {
                text.push_str(&format!("\n{}", esc(&mention)));
            }
            let body = json!({ "chat_id": require(cfg, "chat_id")?, "text": text, "parse_mode": "HTML", "disable_web_page_preview": true });
            post_json(app, &format!("https://api.telegram.org/bot{token}/sendMessage"), &body, &[])
        }
        "teams" => {
            let color = match a.severity.as_str() {
                "critical" => "Attention",
                "warning" => "Warning",
                "success" => "Good",
                _ => "Accent",
            };
            let mut facts = vec![json!({ "title": "Event", "value": a.event })];
            if let Some(m) = &a.monitor {
                facts.push(json!({ "title": "Monitor", "value": m["name"] }));
                facts.push(json!({ "title": "Target", "value": m["target"] }));
            }
            let body = json!({
                "type": "message",
                "attachments": [{
                    "contentType": "application/vnd.microsoft.card.adaptive",
                    "content": {
                        "$schema": "http://adaptivecards.io/schemas/adaptive-card.json",
                        "type": "AdaptiveCard",
                        "version": "1.4",
                        "body": [
                            { "type": "TextBlock", "text": format!("{} {}", a.emoji(), a.title), "weight": "Bolder", "size": "Medium", "wrap": true, "color": color },
                            { "type": "TextBlock", "text": a.message, "wrap": true },
                            { "type": "FactSet", "facts": facts }
                        ],
                        "actions": [{ "type": "Action.OpenUrl", "title": "Open in nadi", "url": link }]
                    }
                }]
            });
            post_json(app, require(cfg, "webhook_url")?, &body, &[])
        }
        "google_chat" => {
            let body = json!({ "text": after(format!("{} *{}*\n{}\n<{}|Open in nadi>", a.emoji(), a.title, a.message, link)) });
            post_json(app, require(cfg, "webhook_url")?, &body, &[])
        }
        "ntfy" => {
            let server = match s(cfg, "server") {
                "" => "https://ntfy.sh",
                v => v,
            };
            let (priority, tags) = match a.severity.as_str() {
                "critical" => (5, vec!["rotating_light"]),
                "warning" => (4, vec!["warning"]),
                "success" => (3, vec!["white_check_mark"]),
                _ => (3, vec!["wrench"]),
            };
            let body = json!({ "topic": require(cfg, "topic")?, "title": a.title, "message": a.message, "priority": priority, "tags": tags, "click": link });
            let auth = match s(cfg, "token") {
                "" => vec![],
                t => vec![("Authorization".to_string(), format!("Bearer {t}"))],
            };
            post_json(app, server.trim_end_matches('/'), &body, &auth)
        }
        "gotify" => {
            let url = format!("{}/message", require(cfg, "server")?.trim_end_matches('/'));
            let priority = if a.severity == "critical" { 8 } else { 5 };
            let body = json!({ "title": a.title, "message": a.message, "priority": priority,
                "extras": { "client::notification": { "click": { "url": link } } } });
            post_json(app, &url, &body, &[("X-Gotify-Key".into(), require(cfg, "token")?.into())])
        }
        "pushover" => {
            let priority = if a.severity == "critical" { 1 } else { 0 };
            let body = json!({ "token": require(cfg, "app_token")?, "user": require(cfg, "user_key")?, "title": a.title,
                "message": a.message, "url": link, "url_title": "Open in nadi", "priority": priority });
            post_json(app, "https://api.pushover.net/1/messages.json", &body, &[])
        }
        "pagerduty" => {
            let dedup = a.dedup_key.clone().unwrap_or_else(|| format!("nadi-{}", a.event));
            let action = match a.severity.as_str() {
                "success" => "resolve",
                "critical" | "warning" => "trigger",
                _ if a.event == "test" => "trigger",
                _ => return Ok(None), // don't page anyone for informational events
            };
            let body = json!({
                "routing_key": require(cfg, "routing_key")?,
                "event_action": action,
                "dedup_key": dedup,
                "payload": {
                    "summary": a.title,
                    "source": a.monitor.as_ref().map(|m| m["target"].clone()).unwrap_or(json!("nadi")),
                    "severity": if a.severity == "critical" { "critical" } else if a.severity == "warning" { "warning" } else { "info" },
                    "custom_details": { "message": a.message, "event": a.event }
                },
                "links": [{ "href": link, "text": "Open in nadi" }]
            });
            post_json(app, "https://events.pagerduty.com/v2/enqueue", &body, &[])
        }
        "opsgenie" => {
            let host = if s(cfg, "region") == "eu" { "https://api.eu.opsgenie.com" } else { "https://api.opsgenie.com" };
            let auth = vec![("Authorization".to_string(), format!("GenieKey {}", require(cfg, "api_key")?))];
            let alias = a.dedup_key.clone().unwrap_or_else(|| format!("nadi-{}", a.event));
            match a.severity.as_str() {
                "success" => {
                    let url = format!("{host}/v2/alerts/{alias}/close?identifierType=alias");
                    post_json(app, &url, &json!({ "source": "nadi", "note": a.message }), &auth)
                }
                "critical" | "warning" => {
                    let body = json!({ "message": a.title, "alias": alias, "description": format!("{}\n\n{}", a.message, link),
                        "priority": if a.severity == "critical" { "P1" } else { "P3" }, "source": "nadi", "tags": ["nadi", a.event] });
                    post_json(app, &format!("{host}/v2/alerts"), &body, &auth)
                }
                _ if a.event == "test" => {
                    let body = json!({ "message": a.title, "alias": "nadi-test", "description": a.message, "priority": "P5", "source": "nadi" });
                    post_json(app, &format!("{host}/v2/alerts"), &body, &auth)
                }
                _ => return Ok(None),
            }
        }
        other => return Err(format!("unknown channel type '{other}'")),
    }))
}

async fn deliver_webhook(app: &AppState, ch: &Channel, a: &Alert) -> Result<(), Fail> {
    let cfg = &ch.config;
    let link = a.url.clone().unwrap_or_else(|| app.base_url());
    let values = template::Values::new(a, &link, &app.site_name());
    let method = match s(cfg, "method").to_uppercase().as_str() {
        "PUT" => reqwest::Method::PUT,
        "GET" => reqwest::Method::GET,
        _ => reqwest::Method::POST,
    };
    let own = template::body(s(cfg, "format"), s(cfg, "body"), &values).map_err(Fail::permanent)?;
    let nadi = || serde_json::to_vec(&json!({
        "event": a.event, "title": a.title, "message": a.message, "severity": a.severity, "url": link,
        "monitor": a.monitor, "incident": a.incident, "maintenance": a.maintenance, "dedup_key": a.dedup_key,
        "timestamp": a.timestamp, "source": { "name": app.site_name(), "app": "nadi", "version": env!("CARGO_PKG_VERSION") }
    }));
    let (mime, body) = match own {
        _ if method == reqwest::Method::GET => ("", vec![]),
        Some((mime, body)) => (mime, body.into_bytes()),
        None => ("application/json", nadi().map_err(|e| Fail::permanent(e.to_string()))?),
    };
    let mut headers = HeaderMap::new();
    if !mime.is_empty() {
        headers.insert(CONTENT_TYPE, HeaderValue::from_static(mime));
    }
    let mut set = |k: &str, v: &str| {
        // Replaces, so a Content-Type of your own is not sent next to the default one.
        if let (Ok(k), Ok(v)) = (HeaderName::from_bytes(k.trim().as_bytes()), HeaderValue::from_str(v.trim())) {
            headers.insert(k, v);
        }
    };
    for (k, v) in s(cfg, "headers").lines().filter_map(|l| l.split_once(':')) {
        set(k, v);
    }
    set("X-Nadi-Event", &a.event);
    let secret = s(cfg, "secret");
    if !secret.is_empty() {
        // The time it is sent, not when the alert was raised: a retry can be minutes later.
        let ts = (crate::util::now_ms() / 1000).to_string();
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).map_err(|e| Fail::permanent(e.to_string()))?;
        mac.update(ts.as_bytes());
        mac.update(b".");
        mac.update(&body);
        set("X-Nadi-Timestamp", &ts);
        set("X-Nadi-Signature", &format!("sha256={}", hex::encode(mac.finalize().into_bytes())));
    }
    let url = require(cfg, "url").and_then(|u| template::url(u, &values)).map_err(Fail::permanent)?;
    let mut answer = accept(app.http.request(method, url).headers(headers).body(body).send().await).await?;
    // Some services say "200 OK" and write in the text that it failed.
    let expect = s(cfg, "expect");
    if expect.is_empty() {
        return Ok(());
    }
    let text = read_up_to(&mut answer, 65_536).await.unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    if squeeze(&text).contains(&squeeze(expect)) {
        return Ok(());
    }
    Err(Fail::new(format!("The answer doesn't contain {expect}: {}", truncate(text.trim(), 200))))
}

/// For comparing answers: `"status": true` and `"status":true` are the same.
fn squeeze(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_lowercase()
}

async fn deliver_email(app: &AppState, ch: &Channel, a: &Alert, only: &[String]) -> Result<(), Fail> {
    let link = a.url.clone().unwrap_or_else(|| app.base_url());
    let to: Vec<String> = if only.is_empty() {
        s(&ch.config, "to").split([',', ';', ' ', '\n']).map(str::trim).filter(|x| !x.is_empty()).map(String::from).collect()
    } else {
        only.to_vec()
    };
    let settings = app.settings.read().clone();
    let html = email::render(a, &app.site_name(), &settings.brand, &app.public_url(), None, crate::lang::Lang::En);
    let text = format!("{}\n\n{}\n\n{}", a.title, a.message, link);
    email::send(&settings, &to, &email::Mail { subject: &format!("{} {}", a.emoji(), a.title), text: &text, html: &html, unsubscribe: None }).await
}

fn post_json(app: &AppState, url: &str, body: &Value, headers: &[(String, String)]) -> reqwest::RequestBuilder {
    headers.iter().fold(app.http.post(url).json(body), |req, (k, v)| req.header(k.as_str(), v.as_str()))
}

/// Error texts are stored and shown in the dashboard, so they never include the address: it often is the secret.
pub async fn check(res: Result<reqwest::Response, reqwest::Error>) -> Result<(), Fail> {
    accept(res).await.map(|_| ())
}

async fn accept(res: Result<reqwest::Response, reqwest::Error>) -> Result<reqwest::Response, Fail> {
    let mut r = match res {
        Ok(r) => r,
        Err(e) if e.is_timeout() => return Err(Fail::new("No answer in time")),
        Err(e) if e.is_builder() => return Err(Fail::permanent("The address or a header is not valid")),
        Err(e) => return Err(Fail::new(format!("Could not connect: {}", root_cause(&e.without_url())))),
    };
    let code = r.status();
    if code.is_success() {
        return Ok(r);
    }
    if code.is_redirection() {
        return Err(Fail::permanent(format!("HTTP {code}: the address has moved. Use the final address, for example https instead of http")));
    }
    let wait = r.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse().ok()).map(std::time::Duration::from_secs);
    let text = read_up_to(&mut r, 4096).await.unwrap_or_default();
    let text = String::from_utf8_lossy(&text);
    Err(Fail {
        permanent: code.is_client_error() && !matches!(code.as_u16(), 408 | 425 | 429),
        wait,
        ..Fail::new(format!("HTTP {code}: {}", truncate(text.trim(), 200)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_are_written_for_each_service() {
        let m = |kind: &str, list: &str| mention(kind, list).unwrap();
        assert_eq!(m("slack", "@here, U012AB3CD S0614TZR7"), "<!here> <@U012AB3CD> <!subteam^S0614TZR7>");
        assert_eq!(m("slack", "<!channel>"), "<!channel>", "how it was stored before");
        assert_eq!(m("discord", "@everyone, 80351110224678912, &165511591545143296"), "@everyone <@80351110224678912> <@&165511591545143296>");
        assert_eq!(m("google_chat", "@all"), "<users/all>");
        assert_eq!(m("telegram", "budi_ops, @ann"), "@budi_ops @ann");
        assert_eq!(m("mattermost", "@channel"), "@channel");
        assert_eq!((m("slack", ""), m("email", "@here")), (String::new(), String::new()));
        assert!(mention("slack", "@budi").is_err() && mention("discord", "budi").is_err());
    }

    #[test]
    fn long_and_tricky_texts_are_made_to_fit() {
        let a = Alert::new("incident.updated", "<!channel> ".repeat(50), "é".repeat(9000), "warning");
        let s = fit("slack", &a);
        assert!(!s.title.contains('<') && s.title.starts_with("&lt;!channel&gt;"));
        assert!(fit("opsgenie", &a).title.chars().count() <= 130);
        assert!(fit("pushover", &a).message.chars().count() <= 1024);
        assert_eq!(fit("webhook", &a).message, a.message);
    }
}

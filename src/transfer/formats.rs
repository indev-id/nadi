//! Reads the files of other tools, and nadi's own, into one shape.
//!
//! What a tool can do and nadi can't is never dropped silently: it becomes a `problem` (the monitor would check
//! something else, so it isn't imported) or a note next to the item.

use crate::error::AppError;
use crate::models::MonitorInput;
use serde_json::{json, Map, Value};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct File {
    pub source: &'static str,
    pub channels: Vec<InChannel>,
    pub monitors: Vec<InMonitor>,
    pub pages: Vec<InPage>,
    pub notes: Vec<String>,
}

pub struct InChannel {
    /// Its id in the file, which monitors refer to.
    pub key: String,
    pub name: String,
    pub kind: String,
    pub config: Value,
    pub is_default: bool,
    pub enabled: bool,
    pub problem: Option<String>,
    pub notes: Vec<String>,
}

pub struct InMonitor {
    pub key: String,
    pub input: MonitorInput,
    pub push_token: Option<String>,
    /// `None` = the file doesn't say, so the monitor gets the default channels.
    pub channels: Option<Vec<String>>,
    pub problem: Option<String>,
    pub notes: Vec<String>,
}

pub struct InPage {
    pub slug: String,
    pub title: String,
    pub description: String,
    pub is_public: bool,
    pub show_incidents: bool,
    pub allow_subscribe: bool,
    pub footer: String,
    pub accent: String,
    pub language: String,
    pub button_text: String,
    pub button_url: String,
    /// (monitor in the file, section)
    pub monitors: Vec<(String, String)>,
}

pub fn read(v: &Value) -> Result<File, AppError> {
    let first = |k: &str| list(&v[k]).next().cloned().unwrap_or(Value::Null);
    let mut f = if v["format"] == "nadi" {
        if v["version"].as_i64().unwrap_or(1) > super::FORMAT_VERSION {
            return Err(AppError::bad("This file was made by a newer nadi. Update this one first, then import the file again."));
        }
        nadi(v)
    } else if v.get("monitorList").is_some() {
        kuma(v)
    } else if v["monitors"].is_array() && first("monitors").get("friendly_name").is_some() {
        uptimerobot(&v["monitors"])
    } else if v["data"].is_array() && first("data").get("friendlyName").is_some() {
        uptimerobot(&v["data"])
    } else if v["data"].is_array() && first("data")["attributes"].get("monitor_type").is_some() {
        betterstack(&v["data"])
    } else if v["monitors"].is_array() || v.is_array() {
        File { source: "JSON list", ..nadi(&if v.is_array() { json!({ "monitors": v }) } else { v.clone() }) }
    } else {
        return Err(AppError::bad("nadi doesn't recognize this file. It reads exports of nadi, Uptime Kuma, UptimeRobot and Better Stack, and a plain list of monitors."));
    };
    if f.monitors.is_empty() && f.channels.is_empty() && f.pages.is_empty() {
        return Err(AppError::bad("There is nothing to import in this file."));
    }
    let more = !v["nextLink"].is_null()
        || !v["pagination"]["next"].is_null()
        || v["pagination"]["total"].as_u64().is_some_and(|t| t as usize > f.monitors.len());
    if more && matches!(f.source, "UptimeRobot" | "Better Stack") {
        f.notes.push(format!("{} gives out long lists in parts, and this file is one part. Import the other parts too.", f.source));
    }
    Ok(f)
}

// ---- reading loosely typed JSON

/// The items of a list, or the values of an object that is used as a list.
fn list(v: &Value) -> Box<dyn Iterator<Item = &Value> + '_> {
    match v {
        Value::Array(a) => Box::new(a.iter()),
        Value::Object(o) => Box::new(o.values()),
        _ => Box::new(std::iter::empty()),
    }
}

/// The first of these fields that has a value: the same field has another name in another version.
fn get<'a>(v: &'a Value, keys: &[&str]) -> &'a Value {
    keys.iter().map(|k| &v[*k]).find(|x| !x.is_null()).unwrap_or(&Value::Null)
}

fn text(v: &Value, keys: &[&str]) -> String {
    match get(v, keys) {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

/// `7` and `"7"` are the same id.
fn id_text(v: &Value) -> String {
    v.as_str().map(String::from).unwrap_or_else(|| v.to_string())
}

fn num(v: &Value, keys: &[&str]) -> Option<i64> {
    match get(v, keys) {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f.round() as i64)),
        Value::String(s) => s.trim().parse::<f64>().ok().map(|f| f.round() as i64),
        _ => None,
    }
}

fn flag(v: &Value, keys: &[&str], default: bool) -> bool {
    match get(v, keys) {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64() != Some(0),
        Value::String(s) => !matches!(s.as_str(), "" | "0" | "false"),
        _ => default,
    }
}

/// JSON that is stored as text inside the JSON.
fn inner(v: &Value) -> Value {
    match v {
        Value::String(s) => serde_json::from_str(s).unwrap_or(Value::Null),
        other => other.clone(),
    }
}

/// `{"X-Key": "1"}` or `[{"name": "X-Key", "value": "1"}]` as the lines nadi's editor shows.
fn header_lines(v: &Value) -> String {
    match inner(v) {
        Value::Object(o) => o.iter().map(|(k, v)| format!("{k}: {}", id_text(v))).collect::<Vec<_>>().join("\n"),
        Value::Array(a) => a.iter().map(|h| format!("{}: {}", id_text(&h["name"]), id_text(&h["value"]))).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    }
}

fn add_header(cfg: &mut Map<String, Value>, line: &str) {
    let now = cfg.get("headers").and_then(|h| h.as_str()).unwrap_or("");
    let name = line.split(':').next().unwrap_or("").to_lowercase();
    if !now.lines().any(|l| l.split(':').next().is_some_and(|k| k.trim().to_lowercase() == name)) {
        let all = if now.is_empty() { line.to_string() } else { format!("{now}\n{line}") };
        cfg.insert("headers".into(), all.into());
    }
}

/// Keeps what is set, so an imported monitor looks like one made by hand.
fn put(cfg: &mut Map<String, Value>, key: &str, v: impl Into<Value>) {
    let v = v.into();
    if !v.is_null() && v != "" {
        cfg.insert(key.into(), v);
    }
}

fn host_port(host: &str, port: Option<i64>) -> String {
    let host = bare_host(host);
    match port {
        Some(p) if host.contains(':') => format!("[{host}]:{p}"),
        Some(p) => format!("{host}:{p}"),
        None => host,
    }
}

/// Some tools allow a protocol or a path where only a host counts.
fn bare_host(s: &str) -> String {
    let s = s.split_once("://").map_or(s, |x| x.1);
    s.split('/').next().unwrap_or("").trim_matches(['[', ']']).to_string()
}

fn join(v: &Value) -> String {
    list(&inner(v)).map(id_text).collect::<Vec<_>>().join(",")
}

fn monitor(key: String, name: String, kind: &str) -> InMonitor {
    let input = MonitorInput {
        name,
        kind: kind.into(),
        target: String::new(),
        interval_s: 60,
        timeout_s: 10,
        retries: 1,
        config: json!({}),
        group_name: String::new(),
        channel_ids: None,
        paused: Some(false),
    };
    InMonitor { key, input, push_token: None, channels: None, problem: None, notes: vec![] }
}

// ---- nadi, and lists written by hand

fn nadi(v: &Value) -> File {
    let channels = list(&v["channels"])
        .map(|c| InChannel {
            key: text(c, &["id"]),
            name: text(c, &["name"]),
            kind: text(c, &["kind"]),
            config: c["config"].clone(),
            is_default: flag(c, &["is_default"], false),
            enabled: flag(c, &["enabled"], true),
            problem: None,
            notes: vec![],
        })
        .collect();
    let monitors = list(&v["monitors"])
        .map(|m| {
            let mut target = text(m, &["target", "url", "host", "hostname"]);
            let kind = match text(m, &["kind", "type"]).to_lowercase().as_str() {
                "" | "https" | "website" | "api" => "http".to_string(),
                "port" => "tcp".into(),
                "ssl" | "certificate" => "tls".into(),
                "heartbeat" | "cron" => "push".into(),
                "whois" | "domain name" => "domain".into(),
                other => other.to_string(),
            };
            if matches!(kind.as_str(), "http" | "keyword" | "json") && !target.is_empty() && !target.contains("://") {
                target = format!("https://{target}");
            }
            if let (true, Some(p)) = (matches!(kind.as_str(), "tcp" | "tls") && !target.contains(':'), num(m, &["port"])) {
                target = host_port(&target, Some(p));
            }
            let name = match text(m, &["name", "title"]) {
                n if n.is_empty() => bare_host(&target),
                n => n,
            };
            let mut out = monitor(text(m, &["id"]), name, &kind);
            out.input.target = target;
            out.input.interval_s = num(m, &["interval_s", "interval"]).unwrap_or(60);
            out.input.timeout_s = num(m, &["timeout_s", "timeout"]).unwrap_or(10);
            out.input.retries = num(m, &["retries"]).unwrap_or(1);
            out.input.group_name = text(m, &["group_name", "group"]);
            out.input.paused = Some(flag(m, &["paused"], false));
            out.input.config = if m["config"].is_object() { m["config"].clone() } else { json!({}) };
            if out.input.config["keyword"].is_null() && !m["keyword"].is_null() {
                out.input.config["keyword"] = m["keyword"].clone();
            }
            out.push_token = Some(text(m, &["push_token"])).filter(|t| !t.is_empty());
            out.channels = m["channel_ids"].is_array().then(|| list(&m["channel_ids"]).map(id_text).collect());
            out
        })
        .collect();
    let pages = list(&v["pages"])
        .map(|p| InPage {
            slug: text(p, &["slug"]),
            title: text(p, &["title"]),
            description: text(p, &["description"]),
            is_public: flag(p, &["is_public"], true),
            show_incidents: flag(p, &["show_incidents"], true),
            allow_subscribe: flag(p, &["allow_subscribe"], true),
            footer: text(p, &["footer"]),
            accent: text(p, &["accent"]),
            language: Some(text(p, &["language"])).filter(|l| crate::lang::Lang::parse(l).is_some()).unwrap_or_default(),
            button_text: text(p, &["button_text"]),
            button_url: text(p, &["button_url"]),
            monitors: list(&p["monitors"]).map(|m| (text(m, &["monitor_id"]), text(m, &["section"]))).collect(),
        })
        .collect();
    File { source: "nadi", channels, monitors, pages, notes: vec![] }
}

// ---- Uptime Kuma

/// Its backup (version 1), or rows of its database (version 2 has no backup). The database uses other names.
fn kuma(v: &Value) -> File {
    let rows: Vec<&Value> = list(&v["monitorList"]).collect();
    let by_id: HashMap<String, &Value> = rows.iter().map(|m| (text(m, &["id"]), *m)).collect();
    let mut links: HashMap<String, Vec<String>> = HashMap::new();
    for l in list(&v["monitorNotification"]) {
        links.entry(text(l, &["monitor_id"])).or_default().push(text(l, &["notification_id"]));
    }
    // The groups a monitor is in, outermost first, and whether one of them is paused.
    let above = |m: &Value| {
        let (mut names, mut paused, mut seen) = (vec![], false, HashSet::new());
        let mut at = text(m, &["parent"]);
        while let Some(g) = by_id.get(&at) {
            if !seen.insert(at.clone()) {
                break;
            }
            names.insert(0, text(g, &["name"]));
            paused |= !flag(g, &["active"], true);
            at = text(g, &["parent"]);
        }
        (names.join(" / "), paused)
    };
    let monitors = rows
        .iter()
        .filter(|m| m["type"] != "group")
        .map(|m| {
            let mut out = kuma_monitor(m);
            let (group, group_paused) = above(m);
            out.input.group_name = group;
            out.input.paused = Some(group_paused || !flag(m, &["active"], true));
            out.channels = Some(match &m["notificationIDList"] {
                Value::Object(o) => o.iter().filter(|(_, on)| **on != false).map(|(id, _)| id.clone()).collect(),
                Value::Array(a) => a.iter().map(id_text).collect(),
                _ => links.remove(&out.key).unwrap_or_default(),
            });
            out
        })
        .collect();
    File { source: "Uptime Kuma", channels: list(&v["notificationList"]).map(kuma_channel).collect(), monitors, ..File::default() }
}

fn kuma_monitor(m: &Value) -> InMonitor {
    let kind = text(m, &["type"]);
    let mut out = monitor(text(m, &["id"]), text(m, &["name"]), &kind);
    let mut cfg = Map::new();
    let host = text(m, &["hostname"]);
    let interval = num(m, &["interval"]).unwrap_or(60);
    out.input.interval_s = interval;
    out.input.timeout_s = num(m, &["timeout"]).filter(|t| *t > 0).unwrap_or(interval * 4 / 5);
    out.input.retries = num(m, &["maxretries"]).unwrap_or(0);
    match kind.as_str() {
        "http" | "keyword" | "json-query" | "real-browser" => {
            out.input.kind = if kind == "keyword" { "keyword" } else { "http" }.into();
            out.input.target = text(m, &["url"]);
            if kind == "json-query" {
                kuma_json(m, &mut out, &mut cfg);
            }
            if kind == "real-browser" {
                out.notes.push("Checked with a plain request instead of a browser.".into());
            }
            kuma_http(m, &mut out, &mut cfg);
        }
        "port" => {
            out.input.kind = "tcp".into();
            out.input.target = host_port(&host, num(m, &["port"]));
        }
        "ping" => out.input.target = bare_host(&host),
        "dns" => {
            out.input.target = host;
            let record = text(m, &["dns_resolve_type"]).to_uppercase();
            if matches!(record.as_str(), "PTR" | "SRV") {
                out.problem = Some(format!("nadi has no {record} lookups."));
            }
            put(&mut cfg, "record_type", record);
            // Newer versions take several servers and names. nadi asks one, by address.
            let servers = text(m, &["dns_resolve_server"]);
            match servers.split(',').map(str::trim).find(|s| s.parse::<std::net::IpAddr>().is_ok()) {
                Some(ip) => put(&mut cfg, "resolver", ip),
                None if !servers.is_empty() => out.notes.push(format!("Asks 1.1.1.1 instead of {servers}.")),
                None => {}
            }
            if num(m, &["port"]).is_some_and(|p| p != 53) {
                out.notes.push("The DNS server is asked on port 53.".into());
            }
        }
        "push" => {
            out.push_token = Some(text(m, &["pushToken", "push_token"])).filter(|t| !t.is_empty());
        }
        other => {
            let name = match other {
                "docker" => "Docker container",
                "grpc-keyword" => "gRPC",
                "sqlserver" => "SQL Server",
                "postgres" => "PostgreSQL",
                "mysql" => "MySQL",
                "mongodb" => "MongoDB",
                "redis" => "Redis",
                "mqtt" => "MQTT",
                "kafka-producer" => "Kafka",
                "steam" | "gamedig" => "game server",
                "tailscale-ping" => "Tailscale",
                "radius" => "RADIUS",
                "snmp" => "SNMP",
                "smtp" => "SMTP",
                "" => "unknown",
                x => x,
            };
            out.input.target = [host_port(&host, num(m, &["port"])), text(m, &["url"])].into_iter().find(|t| !t.is_empty()).unwrap_or_default();
            out.problem = Some(format!("nadi has no {name} monitors."));
        }
    }
    if flag(m, &["upsideDown", "upside_down"], false) {
        out.problem = Some("It is upside down: up when the check fails. nadi can't do that.".into());
    }
    if list(&inner(&m["conditions"])).next().is_some() && out.problem.is_none() {
        out.notes.push("Its conditions on the answer are left out.".into());
    }
    if get(m, &["proxyId", "proxy_id"]).as_i64().is_some() {
        out.notes.push("Connects directly, without the proxy.".into());
    }
    out.input.config = Value::Object(cfg);
    out
}

/// Uptime Kuma looks for the value with JSONata, a language of its own. A plain path to a value is the same in both.
fn kuma_json(m: &Value, out: &mut InMonitor, cfg: &mut Map<String, Value>) {
    let (path, want) = (text(m, &["jsonPath", "json_path"]), text(m, &["expectedValue", "expected_value"]));
    if crate::engine::json_value::steps(&path).is_none() || want.is_empty() {
        return out.notes.push("Only the status code is checked, not the value in the JSON.".into());
    }
    let rule = match text(m, &["jsonPathOperator", "json_path_operator"]).as_str() {
        ">" => "greater",
        ">=" => "at_least",
        "<" => "less",
        "<=" => "at_most",
        "!=" => "not_equals",
        "contains" => "contains",
        _ => "equals",
    };
    out.input.kind = "json".into();
    put(cfg, "json_path", path);
    put(cfg, "json_rule", rule);
    put(cfg, "json_value", want);
}

fn kuma_http(m: &Value, out: &mut InMonitor, cfg: &mut Map<String, Value>) {
    put(cfg, "method", text(m, &["method"]).to_uppercase());
    put(cfg, "expected_status", join(get(m, &["accepted_statuscodes", "accepted_statuscodes_json"])));
    put(cfg, "headers", header_lines(&m["headers"]));
    let body = text(m, &["body"]);
    if !body.is_empty() {
        match text(m, &["httpBodyEncoding", "http_body_encoding"]).as_str() {
            "xml" => add_header(cfg, "Content-Type: text/xml; charset=utf-8"),
            "form" => add_header(cfg, "Content-Type: application/x-www-form-urlencoded"),
            _ => {}
        }
        put(cfg, "body", body);
    }
    if num(m, &["maxredirects"]) == Some(0) {
        cfg.insert("follow_redirects".into(), false.into());
    }
    if flag(m, &["ignoreTls", "ignore_tls"], false) {
        cfg.insert("ignore_tls".into(), true.into());
    }
    if out.input.kind == "keyword" {
        put(cfg, "keyword", text(m, &["keyword"]));
        if flag(m, &["invertKeyword", "invert_keyword"], false) {
            cfg.insert("keyword_invert".into(), true.into());
        }
    }
    match text(m, &["authMethod", "auth_method"]).as_str() {
        "basic" => {
            put(cfg, "auth_user", text(m, &["basic_auth_user"]));
            put(cfg, "auth_pass", text(m, &["basic_auth_pass"]));
        }
        "bearer" => match text(m, &["bearer_token", "bearerToken"]) {
            t if t.is_empty() => out.notes.push("The file has no bearer token. Add it under Headers, or the check will fail.".into()),
            t => add_header(cfg, &format!("Authorization: Bearer {t}")),
        },
        "oauth2-cc" => out.problem = Some("It signs in with OAuth, which nadi can't do.".into()),
        "ntlm" => out.problem = Some("It signs in with NTLM, which nadi can't do.".into()),
        "mtls" => out.problem = Some("It signs in with a certificate, which nadi can't do.".into()),
        _ => {}
    }
}

fn kuma_channel(n: &Value) -> InChannel {
    let c = inner(&n["config"]);
    let mut cfg = Map::new();
    let (mut problem, mut notes) = (None, vec![]);
    let from = text(&c, &["type"]);
    let kind = match from.as_str() {
        "slack" => {
            put(&mut cfg, "webhook_url", text(&c, &["slackwebhookURL"]));
            if flag(&c, &["slackchannelnotify"], false) {
                put(&mut cfg, "mention", "<!channel>");
            }
            "slack"
        }
        "discord" => {
            put(&mut cfg, "webhook_url", text(&c, &["discordWebhookUrl"]));
            "discord"
        }
        "teams" => {
            put(&mut cfg, "webhook_url", text(&c, &["webhookUrl"]));
            "teams"
        }
        "GoogleChat" => {
            put(&mut cfg, "webhook_url", text(&c, &["googleChatWebhookURL"]));
            "google_chat"
        }
        "mattermost" => {
            put(&mut cfg, "webhook_url", text(&c, &["mattermostWebhookUrl"]));
            "mattermost"
        }
        "rocket.chat" => {
            put(&mut cfg, "webhook_url", text(&c, &["rocketwebhookURL"]));
            "rocketchat"
        }
        "telegram" => {
            put(&mut cfg, "bot_token", text(&c, &["telegramBotToken"]));
            put(&mut cfg, "chat_id", text(&c, &["telegramChatID"]));
            if !text(&c, &["telegramMessageThreadID"]).is_empty() {
                notes.push("Posts in the chat itself, not in the topic.".into());
            }
            "telegram"
        }
        "PagerDuty" => {
            put(&mut cfg, "routing_key", text(&c, &["pagerdutyIntegrationKey"]));
            if text(&c, &["pagerdutyIntegrationUrl"]).contains(".eu.") {
                problem = Some("nadi only reaches PagerDuty in the US region.".into());
            }
            "pagerduty"
        }
        "Opsgenie" => {
            put(&mut cfg, "api_key", text(&c, &["opsgenieApiKey"]));
            put(&mut cfg, "region", if text(&c, &["opsgenieRegion"]) == "eu" { "eu" } else { "us" });
            "opsgenie"
        }
        "ntfy" => {
            put(&mut cfg, "server", text(&c, &["ntfyserverurl"]));
            put(&mut cfg, "topic", text(&c, &["ntfytopic"]));
            put(&mut cfg, "token", text(&c, &["ntfyaccesstoken"]));
            if !text(&c, &["ntfyusername"]).is_empty() && !cfg.contains_key("token") {
                problem = Some("It signs in with a password. Make an access token in ntfy and add the channel by hand.".into());
            }
            "ntfy"
        }
        "gotify" => {
            put(&mut cfg, "server", text(&c, &["gotifyserverurl"]));
            put(&mut cfg, "token", text(&c, &["gotifyapplicationToken"]));
            "gotify"
        }
        "pushover" => {
            put(&mut cfg, "user_key", text(&c, &["pushoveruserkey"]));
            put(&mut cfg, "app_token", text(&c, &["pushoverapptoken"]));
            "pushover"
        }
        "webhook" => {
            put(&mut cfg, "url", text(&c, &["webhookURL"]));
            put(&mut cfg, "headers", header_lines(&c["webhookAdditionalHeaders"]));
            notes.push("nadi sends its own JSON, so whatever receives it needs a change.".into());
            "webhook"
        }
        "smtp" => {
            let to: Vec<String> = ["smtpTo", "smtpCC", "smtpBCC"].iter().map(|k| text(&c, &[k])).filter(|s| !s.is_empty()).collect();
            put(&mut cfg, "to", to.join(", "));
            notes.push("Sent through nadi's own mail server. Set it up in Settings, Email.".into());
            "email"
        }
        other => {
            problem = Some(format!("nadi can't send to {}.", if other.is_empty() { "this service" } else { other }));
            other
        }
    };
    InChannel {
        key: text(n, &["id"]),
        name: Some(text(n, &["name"])).filter(|s| !s.is_empty()).unwrap_or_else(|| text(&c, &["name"])),
        kind: kind.to_string(),
        config: Value::Object(cfg),
        is_default: flag(n, &["isDefault", "is_default"], false),
        enabled: flag(n, &["active"], true),
        problem,
        notes,
    }
}

// ---- UptimeRobot

/// The answer of its API: version 2 uses numbers and `friendly_name`, version 3 words and `friendlyName`.
fn uptimerobot(rows: &Value) -> File {
    let monitors = list(rows)
        .map(|m| {
            let kind = text(m, &["type"]);
            let url = text(m, &["url"]);
            let mut out = monitor(text(m, &["id"]), text(m, &["friendly_name", "friendlyName"]), "http");
            let mut cfg = Map::new();
            out.input.interval_s = num(m, &["interval"]).unwrap_or(300);
            out.input.timeout_s = num(m, &["timeout"]).filter(|t| *t > 0).unwrap_or(30);
            let status = text(m, &["status"]);
            out.input.paused = Some(status == "0" || status.eq_ignore_ascii_case("paused"));
            match kind.to_uppercase().as_str() {
                "1" | "HTTP" | "2" | "KEYWORD" => {
                    out.input.target = url;
                    if matches!(kind.to_uppercase().as_str(), "2" | "KEYWORD") {
                        out.input.kind = "keyword".into();
                        put(&mut cfg, "keyword", text(m, &["keyword_value", "keywordValue"]));
                        // It names when to alert, nadi names what should be there.
                        if matches!(text(m, &["keyword_type", "keywordType"]).as_str(), "1" | "ALERT_EXISTS") {
                            cfg.insert("keyword_invert".into(), true.into());
                        }
                        if matches!(text(m, &["keyword_case_type", "keywordCaseType"]).as_str(), "1" | "CaseInsensitive") {
                            cfg.insert("keyword_case_insensitive".into(), true.into());
                        }
                    }
                    let method = match text(m, &["http_method", "httpMethodType"]).as_str() {
                        "1" => "HEAD".to_string(),
                        "2" => "GET".into(),
                        "3" => "POST".into(),
                        "4" => "PUT".into(),
                        "5" => "PATCH".into(),
                        "6" => "DELETE".into(),
                        "7" => "OPTIONS".into(),
                        other => other.to_uppercase(),
                    };
                    // A page without its text can't be searched for a keyword.
                    put(&mut cfg, "method", if out.input.kind == "keyword" && method == "HEAD" { "GET".into() } else { method });
                    let codes = join(get(m, &["successHttpResponseCodes"]));
                    put(&mut cfg, "expected_status", if codes.is_empty() { "200-399".into() } else { codes });
                    put(&mut cfg, "headers", header_lines(get(m, &["custom_http_headers", "customHttpHeaders"])));
                    match get(m, &["post_value", "postValueData"]) {
                        Value::Null => {}
                        Value::String(s) => put(&mut cfg, "body", s.clone()),
                        other => put(&mut cfg, "body", other.to_string()),
                    }
                    if !flag(m, &["followRedirections"], true) {
                        cfg.insert("follow_redirects".into(), false.into());
                    }
                    match text(m, &["http_auth_type", "authType"]).to_uppercase().as_str() {
                        "2" | "DIGEST" => out.problem = Some("It signs in with Digest, which nadi can't do.".into()),
                        "BEARER" if !cfg.get("headers").and_then(|h| h.as_str()).unwrap_or("").to_lowercase().contains("authorization:") => {
                            match text(m, &["httpPassword"]) {
                                t if t.is_empty() => out.notes.push("The file has no bearer token. Add it under Headers, or the check will fail.".into()),
                                t => add_header(&mut cfg, &format!("Authorization: Bearer {t}")),
                            }
                        }
                        "BEARER" => {}
                        _ => {
                            put(&mut cfg, "auth_user", text(m, &["http_username", "httpUsername"]));
                            put(&mut cfg, "auth_pass", text(m, &["http_password", "httpPassword"]));
                        }
                    }
                }
                "3" | "PING" => {
                    out.input.kind = "ping".into();
                    out.input.target = bare_host(&url);
                }
                "4" | "PORT" => {
                    out.input.kind = "tcp".into();
                    let port = num(m, &["port"]).or(match num(m, &["sub_type"]) {
                        Some(1) => Some(80),
                        Some(2) => Some(443),
                        Some(3) => Some(21),
                        Some(4) => Some(25),
                        Some(5) => Some(110),
                        Some(6) => Some(143),
                        _ => None,
                    });
                    out.input.target = host_port(&url, port);
                }
                "5" | "HEARTBEAT" => {
                    out.input.kind = "push".into();
                    out.notes.push("Gets a new address. Change it in the job that calls it.".into());
                }
                other => {
                    out.input.kind = other.to_lowercase();
                    out.input.target = url;
                    out.problem = Some(format!("nadi can't read {other} monitors of UptimeRobot. Add it by hand."));
                }
            }
            out.input.config = Value::Object(cfg);
            out
        })
        .collect();
    File { source: "UptimeRobot", monitors, ..File::default() }
}

// ---- Better Stack

fn betterstack(rows: &Value) -> File {
    let monitors = list(rows)
        .map(|r| {
            let a = &r["attributes"];
            let kind = text(a, &["monitor_type"]);
            let url = text(a, &["url"]);
            let mut out = monitor(text(r, &["id"]), text(a, &["pronounceable_name"]), "http");
            let mut cfg = Map::new();
            out.input.interval_s = num(a, &["check_frequency"]).unwrap_or(180);
            out.input.paused = Some(flag(a, &["paused"], false));
            let timeout = num(a, &["request_timeout"]).unwrap_or(30);
            out.input.timeout_s = timeout;
            match kind.as_str() {
                "status" | "expected_status_code" | "keyword" | "keyword_absence" => {
                    out.input.target = url;
                    if kind == "expected_status_code" {
                        put(&mut cfg, "expected_status", join(&a["expected_status_codes"]));
                    }
                    if kind.starts_with("keyword") {
                        out.input.kind = "keyword".into();
                        put(&mut cfg, "keyword", text(a, &["required_keyword"]));
                        // It looks for the text on the page whatever the status code is.
                        put(&mut cfg, "expected_status", "100-599");
                        if kind == "keyword_absence" {
                            cfg.insert("keyword_invert".into(), true.into());
                        }
                    }
                    put(&mut cfg, "method", text(a, &["http_method"]).to_uppercase());
                    put(&mut cfg, "headers", header_lines(&a["request_headers"]));
                    put(&mut cfg, "body", text(a, &["request_body"]));
                    if !flag(a, &["follow_redirects"], true) {
                        cfg.insert("follow_redirects".into(), false.into());
                    }
                    if !flag(a, &["verify_ssl"], true) {
                        cfg.insert("ignore_tls".into(), true.into());
                    }
                    let user = text(a, &["auth_username"]);
                    if !user.is_empty() {
                        put(&mut cfg, "auth_user", user);
                        match text(a, &["auth_password"]) {
                            p if p.is_empty() => out.notes.push("Better Stack leaves out the password. Add it, or the check will fail.".into()),
                            p => put(&mut cfg, "auth_pass", p),
                        }
                    }
                }
                "ping" | "tcp" | "smtp" | "pop" | "imap" => {
                    // Milliseconds for these, seconds for the others.
                    out.input.timeout_s = (timeout as f64 / 1000.0).ceil() as i64;
                    let ports = text(a, &["port"]);
                    if kind == "ping" {
                        out.input.kind = "ping".into();
                        out.input.target = bare_host(&url);
                    } else {
                        out.input.kind = "tcp".into();
                        let mut all = ports.split(',').map(str::trim);
                        out.input.target = host_port(&url, all.next().and_then(|p| p.parse().ok()));
                        if kind != "tcp" {
                            out.notes.push("Only checks that the port is open.".into());
                        }
                        if all.next().is_some() {
                            out.notes.push(format!("Checks the first of the ports {ports}."));
                        }
                    }
                }
                other => {
                    out.input.kind = other.to_string();
                    out.input.target = url;
                    out.problem = Some(format!("nadi has no {} monitors like this.", if other == "dns" { "DNS server" } else { other }));
                }
            }
            out.input.config = Value::Object(cfg);
            out
        })
        .collect();
    File { source: "Better Stack", monitors, ..File::default() }
}

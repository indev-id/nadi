//! Messages the team writes itself, for services that nadi doesn't know: text with `{{placeholders}}`.

use super::Alert;
use serde_json::{json, Value};

pub const NAMES: &[&str] = &[
    "title", "message", "emoji", "severity", "event", "url", "time", "timestamp", "dedup_key", "site", "monitor.name", "monitor.target",
    "monitor.group", "monitor.kind", "monitor.id", "incident.title", "incident.status", "incident.severity", "incident.id", "maintenance.title",
];

#[derive(Clone, Copy, PartialEq)]
enum Escape {
    Json,
    Url,
    None,
}

/// What the placeholders are filled with.
pub struct Values(Value);

impl Values {
    pub fn new(a: &Alert, link: &str, site: &str) -> Self {
        Values(json!({
            "title": a.title, "message": a.message, "emoji": a.emoji(), "severity": a.severity, "event": a.event, "url": link,
            "time": crate::util::fmt_time(a.timestamp), "timestamp": a.timestamp, "dedup_key": a.dedup_key, "site": site,
            "monitor": a.monitor, "incident": a.incident, "maintenance": a.maintenance,
        }))
    }

    /// Empty when this kind of alert doesn't have it, such as the monitor of an incident.
    fn get(&self, name: &str) -> Option<String> {
        NAMES.contains(&name).then(|| match name.split('.').fold(&self.0, |v, k| &v[k]) {
            Value::Null => String::new(),
            Value::String(s) => s.clone(),
            v => v.to_string(),
        })
    }
}

fn encode(s: &str) -> String {
    let mut u = reqwest::Url::parse("http://x/").expect("a valid address");
    u.query_pairs_mut().append_pair("", s);
    // A plus is only a space in a query, %20 is one everywhere.
    u.query().unwrap_or_default().trim_start_matches('=').replace('+', "%20")
}

fn fill(text: &str, values: &Values, escape: Escape) -> Result<String, String> {
    let (mut out, mut rest) = (String::with_capacity(text.len() + 200), text);
    while let Some(i) = rest.find("{{") {
        out.push_str(&rest[..i]);
        let after = &rest[i + 2..];
        let end = after.find("}}").ok_or("A placeholder is not closed: write it like {{title}}")?;
        let name = after[..end].trim();
        let v = values.get(name).ok_or_else(|| format!("There is no placeholder {{{{{name}}}}}. You can use {}", NAMES.join(", ")))?;
        match escape {
            Escape::Json => {
                let quoted = Value::String(v).to_string();
                out.push_str(&quoted[1..quoted.len() - 1]);
            }
            Escape::Url => out.push_str(&encode(&v)),
            Escape::None => out.push_str(&v),
        }
        rest = &after[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

pub fn url(text: &str, values: &Values) -> Result<String, String> {
    fill(text, values, Escape::Url)
}

/// The body and its content type. None when the webhook gets nadi's own JSON.
pub fn body(format: &str, text: &str, values: &Values) -> Result<Option<(&'static str, String)>, String> {
    Ok(Some(match format {
        "json" => ("application/json", fill(text, values, Escape::Json)?),
        "text" => ("text/plain; charset=utf-8", fill(text, values, Escape::None)?),
        "form" => {
            let mut parts = vec![];
            for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let (k, v) = line.split_once('=').ok_or_else(|| format!("Write each line like name=value: {line}"))?;
                parts.push(format!("{}={}", encode(k.trim()), encode(&fill(&v.trim().replace("\\n", "\n"), values, Escape::None)?)));
            }
            ("application/x-www-form-urlencoded", parts.join("&"))
        }
        _ => return Ok(None),
    }))
}

/// Tries the template on every kind of alert, so it can't turn out to be broken during an outage.
pub fn validate(address: &str, method: &str, format: &str, text: &str) -> Result<(), String> {
    if !matches!(method, "" | "POST" | "PUT" | "GET") {
        return Err("The method must be POST, PUT or GET".into());
    }
    if !matches!(format, "" | "nadi" | "json" | "form" | "text") {
        return Err("The format must be nadi, json, form or text".into());
    }
    let custom = method != "GET" && !matches!(format, "" | "nadi");
    if custom && text.trim().is_empty() {
        return Err("Write the message to send".into());
    }
    let tricky = "\"Quotes\" \\ & <tags>\nand a second line";
    let new = |event: &str| Alert::new(event, tricky, tricky, "critical");
    let part = json!({ "id": 1, "name": tricky, "title": tricky, "target": tricky, "group": "", "kind": "http", "status": "resolved", "severity": "major" });
    for a in [new("monitor.down").monitor(part.clone()), new("incident.created").incident(part.clone()), new("maintenance.started").maintenance(part)] {
        let values = Values::new(&a, "https://nadi.example.com/incidents/1", "nadi");
        let u = url(address, &values)?;
        reqwest::Url::parse(&u).map_err(|_| "The address is not valid")?;
        if !custom {
            continue;
        }
        if let Some(("application/json", b)) = body(format, text, &values)? {
            serde_json::from_str::<Value>(&b).map_err(|e| format!("The message is not valid JSON ({e}). Put quotes around placeholders, like \"{{{{title}}}}\""))?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values() -> Values {
        let a = Alert::new("monitor.down", "API \"v2\" is down", "HTTP 503\nBad & slow", "critical").monitor(json!({ "id": 7, "name": "API", "target": "https://x.test/?a=1&b=2" }));
        Values::new(&a, "https://nadi.test/incidents/4", "Acme")
    }

    #[test]
    fn values_never_break_the_format() {
        let (mime, b) = body("json", r#"{"to":"1","text":"{{ emoji }} {{title}}\n{{message}}","id":{{monitor.id}},"i":"{{incident.title}}"}"#, &values()).unwrap().unwrap();
        assert_eq!(mime, "application/json");
        assert_eq!(serde_json::from_str::<Value>(&b).unwrap(), json!({ "to": "1", "text": "🔴 API \"v2\" is down\nHTTP 503\nBad & slow", "id": 7, "i": "" }));

        let (_, b) = body("form", "target = 0812\n\nmessage={{title}}\\n{{message}}", &values()).unwrap().unwrap();
        assert_eq!(b, "target=0812&message=API%20%22v2%22%20is%20down%0AHTTP%20503%0ABad%20%26%20slow");

        assert_eq!(url("https://x.test/{{monitor.name}}?t={{monitor.target}}", &values()).unwrap(), "https://x.test/API?t=https%3A%2F%2Fx.test%2F%3Fa%3D1%26b%3D2");
        assert_eq!(body("text", "{{title}}", &values()).unwrap().unwrap().1, "API \"v2\" is down");
        assert!(body("nadi", "", &values()).unwrap().is_none());
    }

    #[test]
    fn a_placeholder_is_not_filled_twice() {
        let a = Alert::new("test", "{{message}}", "SECRET", "info");
        assert_eq!(body("text", "{{title}}", &Values::new(&a, "", "")).unwrap().unwrap().1, "{{message}}");
    }

    #[test]
    fn mistakes_show_when_saving() {
        let v = |f, t| validate("https://x.test/", "POST", f, t);
        assert!(v("json", r#"{"text":"{{title}}: {{message}}","at":{{timestamp}}}"#).is_ok());
        assert!(v("json", r#"{"text":{{title}}}"#).unwrap_err().contains("quotes"));
        // An incident has no monitor, so this would only break later.
        assert!(v("json", r#"{"id":{{monitor.id}}}"#).is_err());
        assert!(v("text", "{{titel}}").unwrap_err().contains("titel"));
        assert!(v("text", "{{title").is_err() && v("text", " ").is_err() && v("form", "no value").is_err() && v("xml", "x").is_err());
        assert!(validate("https://x.test/?t={{title}}", "GET", "", "").is_ok() && validate("https://x.test/{{nope}}", "GET", "", "").is_err());
        assert!(v("", "").is_ok() && v("nadi", "").is_ok());
    }
}

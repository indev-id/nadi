//! When the registration of a domain name ends. Asks the registry over RDAP, and over WHOIS where a registry has no RDAP.

use super::checks::{read_up_to, root_cause};
use crate::util::DAY_MS;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::Mutex;

#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Registration {
    pub expires_at: i64,
    pub registrar: String,
}

#[derive(Debug, PartialEq)]
pub enum Problem {
    /// The registry knows no such name.
    Free,
    /// The registry answered, but it keeps the date to itself.
    NoDate,
    /// Nothing is known about the name, because the registry could not be asked.
    Unreachable(String),
}

/// The name as registries know it: "https://www.Example.com/x" is example.com. None when it can't be a domain name.
pub fn clean(name: &str) -> Option<String> {
    let name = name.trim();
    let url = if name.contains("://") { name.to_string() } else { format!("https://{name}") };
    let url = reqwest::Url::parse(&url).ok()?;
    let host = url.domain()?.trim_end_matches('.');
    let host = host.strip_prefix("www.").filter(|rest| rest.contains('.')).unwrap_or(host);
    let fits = host.contains('.') && host.split('.').all(|l| !l.is_empty() && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'));
    fits.then(|| host.to_string())
}

pub fn ending(name: &str) -> &str {
    name.rsplit('.').next().unwrap_or(name)
}

pub async fn look_up(name: &str, timeout: Duration) -> Result<Registration, Problem> {
    let ask = async {
        match rdap_server(ending(name)).await? {
            Some(server) => rdap(&server, name).await,
            None => whois(name).await,
        }
    };
    tokio::time::timeout(timeout, ask).await.unwrap_or_else(|_| Err(Problem::Unreachable(format!("it did not answer within {}s", timeout.as_secs()))))
}

// ---------------------------------------------------------------- RDAP

/// IANA's list of which registry answers for which ending.
const LIST: &str = "https://data.iana.org/rdap/dns.json";

static HTTP: LazyLock<Option<reqwest::Client>> =
    LazyLock::new(|| reqwest::Client::builder().user_agent(concat!("nadi/", env!("CARGO_PKG_VERSION"))).pool_max_idle_per_host(0).build().ok());

async fn get(url: &str) -> Result<(u16, Vec<u8>), Problem> {
    let failed = |e: reqwest::Error| Problem::Unreachable(root_cause(&e));
    let http = HTTP.as_ref().ok_or_else(|| Problem::Unreachable("HTTP client unavailable".into()))?;
    let mut r = http.get(url).header("accept", "application/rdap+json, application/json").send().await.map_err(failed)?;
    let code = r.status().as_u16();
    // Only a good answer is read. Some registries hang up in the middle of a "not found".
    let body = if code == 200 { read_up_to(&mut r, 4 << 20).await.map_err(failed)? } else { vec![] };
    Ok((code, body))
}

type Servers = Arc<HashMap<String, String>>;

async fn rdap_server(ending: &str) -> Result<Option<String>, Problem> {
    static KEPT: Mutex<Option<(Instant, Servers)>> = Mutex::const_new(None);
    let mut kept = KEPT.lock().await;
    if kept.as_ref().is_none_or(|(at, _)| at.elapsed() > Duration::from_secs(7 * 86_400)) {
        // Another list is only for tests.
        let list = std::env::var("NADI_RDAP_LIST").unwrap_or_else(|_| LIST.into());
        let fresh = match get(&list).await {
            Ok((200, body)) => serde_json::from_slice(&body).ok().map(|v| servers(&v)).filter(|s| !s.is_empty()),
            _ => None,
        };
        match (fresh, kept.is_some()) {
            (Some(s), _) => *kept = Some((Instant::now(), Arc::new(s))),
            // An old list is better than none.
            (None, true) => {}
            (None, false) => return Err(Problem::Unreachable("the list of registries could not be loaded".into())),
        }
    }
    Ok(kept.as_ref().and_then(|(_, s)| s.get(ending).cloned()))
}

fn servers(list: &Value) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for service in list["services"].as_array().into_iter().flatten() {
        let urls = || service[1].as_array().into_iter().flatten().filter_map(Value::as_str);
        let Some(url) = urls().find(|u| u.starts_with("https://")).or_else(|| urls().next()) else { continue };
        for ending in service[0].as_array().into_iter().flatten().filter_map(Value::as_str) {
            out.insert(ending.to_lowercase(), url.trim_end_matches('/').to_string());
        }
    }
    out
}

async fn rdap(server: &str, name: &str) -> Result<Registration, Problem> {
    let (code, body) = get(&format!("{server}/domain/{name}")).await?;
    match code {
        200 => serde_json::from_slice(&body).map_err(|_| Problem::Unreachable("its answer could not be read".into())).and_then(|v| read_rdap(&v)),
        404 => Err(Problem::Free),
        code => Err(Problem::Unreachable(format!("it answered HTTP {code}"))),
    }
}

fn read_rdap(v: &Value) -> Result<Registration, Problem> {
    let events = v["events"].as_array().map(Vec::as_slice).unwrap_or_default();
    let expires_at = events.iter().find(|e| e["eventAction"] == "expiration").and_then(|e| date(e["eventDate"].as_str()?)).ok_or(Problem::NoDate)?;
    let registrar = v["entities"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|e| e["roles"].as_array().is_some_and(|r| r.iter().any(|r| r == "registrar")))
        .and_then(|e| e["vcardArray"][1].as_array()?.iter().find(|f| f[0] == "fn")?[3].as_str())
        .unwrap_or_default();
    Ok(Registration { expires_at, registrar: registrar.trim().to_string() })
}

// ---------------------------------------------------------------- WHOIS

async fn ask_whois(server: &str, question: &str) -> Result<String, Problem> {
    let failed = |e: std::io::Error| Problem::Unreachable(e.to_string());
    let mut s = tokio::net::TcpStream::connect((server, 43)).await.map_err(failed)?;
    s.write_all(format!("{question}\r\n").as_bytes()).await.map_err(failed)?;
    let mut out = vec![];
    s.take(256 << 10).read_to_end(&mut out).await.map_err(failed)?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

async fn whois(name: &str) -> Result<Registration, Problem> {
    let ending = ending(name);
    let about = ask_whois("whois.iana.org", ending).await?;
    // Some registries have a server that IANA doesn't list. By custom it has this name.
    let server = field(&about, |k| k == "whois").map(str::to_string).unwrap_or_else(|| format!("whois.nic.{ending}"));
    read_whois(&ask_whois(&server, name).await?)
}

/// The value of the first "Name: value" line whose name fits.
fn field(text: &str, fits: impl Fn(&str) -> bool) -> Option<&str> {
    text.lines().filter_map(|l| l.split_once(':')).find(|(k, v)| !v.trim().is_empty() && fits(&k.trim().to_lowercase())).map(|(_, v)| v.trim())
}

fn read_whois(text: &str) -> Result<Registration, Problem> {
    let expiry = |k: &str| k.contains("expir") || k == "paid-till" || k == "renewal date";
    if let Some(expires_at) = field(text, expiry).and_then(date) {
        return Ok(Registration { expires_at, registrar: field(text, |k| k == "registrar" || k == "registrar name").unwrap_or_default().to_string() });
    }
    let said = text.to_lowercase();
    if ["no match", "not found", "no data found", "no entries found", "no object found", "status: free", "status: available", "is available for"].iter().any(|s| said.contains(s)) {
        return Err(Problem::Free);
    }
    if said.trim().is_empty() || said.contains("limit") && said.lines().count() < 8 {
        return Err(Problem::Unreachable("it gave no answer".into()));
    }
    Err(Problem::NoDate)
}

/// Registries write dates in several ways. Without a time, the name is taken to last that whole day.
fn date(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Ok(d) = chrono::DateTime::parse_from_rfc3339(s) {
        return Some(d.timestamp_millis());
    }
    let day = s.split([' ', 'T']).next()?;
    let day = ["%Y-%m-%d", "%Y/%m/%d", "%Y.%m.%d", "%d-%b-%Y", "%d.%m.%Y"].iter().find_map(|f| chrono::NaiveDate::parse_from_str(day, f).ok())?;
    Some(day.and_hms_opt(0, 0, 0)?.and_utc().timestamp_millis() + DAY_MS - 1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_are_cleaned() {
        for (given, want) in [("Example.com", "example.com"), ("https://www.example.co.id/x?y", "example.co.id"), ("www.com", "www.com"), ("bücher.example", "xn--bcher-kva.example"), ("shop.example.com.", "shop.example.com")] {
            assert_eq!(clean(given).as_deref(), Some(want), "{given}");
        }
        for bad in ["", "localhost", "10.0.0.1", "a b.com", "exa_mple.com", "http://"] {
            assert_eq!(clean(bad), None, "{bad}");
        }
    }

    #[test]
    fn answers_of_registries() {
        let v = json!({ "events": [{ "eventAction": "registration", "eventDate": "2017-07-31T07:48:10Z" }, { "eventAction": "expiration", "eventDate": "2031-07-31T23:59:59Z" }],
            "entities": [{ "roles": ["registrar"], "vcardArray": ["vcard", [["version", {}, "text", "4.0"], ["fn", {}, "text", "Example Registrar"]]] }] });
        let want = |at: &str| Registration { expires_at: date(at).unwrap(), registrar: "Example Registrar".into() };
        assert_eq!(read_rdap(&v), Ok(want("2031-07-31T23:59:59Z")));
        assert_eq!(read_rdap(&json!({ "events": [] })), Err(Problem::NoDate));
        let text = "Domain Name: T.CO\r\nRegistrar WHOIS Server: whois.example\r\nCreation Date: 2010-04-26T07:50:40.0Z\r\nRegistry Expiry Date: 2027-04-25T23:59:59.0Z\r\nRegistrar: Example Registrar\r\n";
        assert_eq!(read_whois(text), Ok(want("2027-04-25T23:59:59Z")));
        assert_eq!(read_whois("Domain: example.de\nStatus: connect\n"), Err(Problem::NoDate));
        assert_eq!(read_whois("Domain not found.\n"), Err(Problem::Free));
        assert!(matches!(read_whois(""), Err(Problem::Unreachable(_))));
    }

    #[test]
    fn dates_and_the_list() {
        assert_eq!(date("2031-07-31"), date("2031-07-31T23:59:59Z"));
        assert_eq!(date("31-Jul-2031"), date("2031.07.31"));
        assert_eq!(date("soon"), None);
        let s = servers(&json!({ "services": [[["com", "NET"], ["http://a.example/", "https://b.example/v1/"]], [["id"], []]] }));
        assert_eq!((s.get("net").map(String::as_str), s.len()), (Some("https://b.example/v1"), 2));
    }
}

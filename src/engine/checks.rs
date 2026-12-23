//! Probe implementations: HTTP(S) + keyword, SSL certificates, TCP, ICMP ping, DNS.

use super::tls::{self, Cert, Watcher};
use crate::models::Monitor;
use crate::util::fmt_date;
use hickory_resolver::config::{NameServerConfig, ResolverConfig, CLOUDFLARE};
use hickory_resolver::net::runtime::TokioRuntimeProvider;
use hickory_resolver::proto::rr::RecordType;
use hickory_resolver::TokioResolver;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue, CONTENT_TYPE};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio_rustls::rustls::ClientConfig;

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub ok: bool,
    pub latency_ms: Option<i64>,
    pub message: String,
    /// Every certificate on the way, so also those of redirects.
    pub certs: Vec<Cert>,
}

impl CheckResult {
    pub fn up(latency: Duration, message: impl Into<String>) -> Self {
        CheckResult { ok: true, latency_ms: Some(latency.as_millis() as i64), message: message.into(), certs: vec![] }
    }
    pub fn down(message: impl Into<String>) -> Self {
        CheckResult { ok: false, latency_ms: None, message: message.into(), certs: vec![] }
    }
    fn with_latency(mut self, latency: Duration) -> Self {
        self.latency_ms = Some(latency.as_millis() as i64);
        self
    }
}

pub struct Checker {
    http: Option<reqwest::Client>,
    tls: Option<(Arc<ClientConfig>, Arc<Watcher>)>,
    resolver: Option<TokioResolver>,
}

impl Checker {
    pub fn new(m: &Monitor) -> Self {
        let timeout = Duration::from_secs(m.timeout_s.max(1) as u64);
        let tls = matches!(m.kind.as_str(), "http" | "keyword" | "tls").then(|| tls::config(m.cfg_bool("ignore_tls", false))).flatten();
        let http = tls.as_ref().filter(|_| m.kind != "tls").and_then(|(config, _)| {
            let mut config = config.clone();
            config.alpn_protocols = vec!["h2".into(), "http/1.1".into()];
            let follow = m.cfg_bool("follow_redirects", true);
            reqwest::Client::builder()
                .timeout(timeout)
                .connect_timeout(timeout)
                .user_agent(concat!("nadi/", env!("CARGO_PKG_VERSION"), " (+uptime monitor)"))
                .redirect(if follow { reqwest::redirect::Policy::limited(10) } else { reqwest::redirect::Policy::none() })
                .use_preconfigured_tls(config)
                .pool_max_idle_per_host(0)
                .build()
                .ok()
        });
        let resolver = (m.kind == "dns").then(|| {
            let config = match m.cfg_str("resolver").and_then(|s| s.trim().parse::<IpAddr>().ok()) {
                Some(ip) => ResolverConfig::from_parts(None, vec![], vec![NameServerConfig::udp_and_tcp(ip)]),
                None => ResolverConfig::udp_and_tcp(&CLOUDFLARE),
            };
            let mut builder = TokioResolver::builder_with_config(config, TokioRuntimeProvider::default());
            let opts = builder.options_mut();
            opts.timeout = timeout;
            opts.attempts = 1;
            opts.cache_size = 0;
            builder.build().ok()
        });
        Checker { http, tls: tls.map(|(c, w)| (Arc::new(c), w)), resolver: resolver.flatten() }
    }

    pub async fn check(&self, m: &Monitor) -> CheckResult {
        if crate::demo::active() {
            return crate::demo::check(m);
        }
        let timeout = Duration::from_secs(m.timeout_s.max(1) as u64);
        let mut res = match m.kind.as_str() {
            "http" | "keyword" => self.check_http(m).await,
            "tls" => self.check_tls(m, timeout).await,
            "tcp" => check_tcp(&m.target, timeout).await,
            "ping" => check_ping(&m.target, timeout).await,
            "dns" => self.check_dns(m).await,
            other => CheckResult::down(format!("unsupported monitor type {other}")),
        };
        if let Some((_, watcher)) = &self.tls {
            let seen = watcher.take();
            if let (false, Some(problem)) = (res.ok, seen.problem) {
                res.message = problem;
            }
            res.certs = seen.certs;
        }
        res
    }

    async fn check_tls(&self, m: &Monitor, timeout: Duration) -> CheckResult {
        let Some((config, watcher)) = &self.tls else { return CheckResult::down("SSL is unavailable") };
        let took = match tls::connect(config, &m.target, m.cfg_str("starttls"), timeout).await {
            Ok(took) => took,
            Err(e) => return CheckResult::down(e),
        };
        match watcher.expiry() {
            // Also for a certificate that isn't trusted, because its end is what this monitor is for.
            Some(at) if at <= crate::util::now_ms() => CheckResult::down(format!("The SSL certificate expired on {}", fmt_date(at))).with_latency(took),
            Some(at) => CheckResult::up(took, format!("Valid until {}", fmt_date(at))),
            None => CheckResult::down("The SSL certificate can't be read").with_latency(took),
        }
    }

    async fn check_http(&self, m: &Monitor) -> CheckResult {
        let Some(client) = &self.http else { return CheckResult::down("HTTP client unavailable") };
        let method = reqwest::Method::from_bytes(m.cfg_str("method").unwrap_or("GET").to_uppercase().as_bytes())
            .unwrap_or(reqwest::Method::GET);
        let mut headers = parse_headers(m.config.get("headers"));
        let body = m.cfg_str("body");
        if body.is_some_and(|b| b.trim_start().starts_with(['{', '['])) && !headers.contains_key(CONTENT_TYPE) {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        }
        let mut req = client.request(method, &m.target).headers(headers);
        if let Some(body) = body {
            req = req.body(body.to_string());
        }
        if let Some(user) = m.cfg_str("auth_user") {
            req = req.basic_auth(user, m.cfg_str("auth_pass"));
        }
        let started = Instant::now();
        let mut resp = match req.send().await {
            Ok(r) => r,
            Err(e) => return CheckResult::down(describe_reqwest(&e, m.timeout_s)),
        };
        let mut latency = started.elapsed();
        let code = resp.status().as_u16();

        // The API also takes a plain number.
        let expected = match m.config.get("expected_status") {
            Some(serde_json::Value::Number(n)) => n.to_string(),
            _ => m.cfg_str("expected_status").unwrap_or("200-299").to_string(),
        };
        if !status_matches(&expected, code) {
            CheckResult::down(format!("HTTP {code} (expected {expected})")).with_latency(latency)
        } else if m.kind == "keyword" {
            let keyword = m.cfg_str("keyword").unwrap_or("");
            let invert = m.cfg_bool("keyword_invert", false);
            let ci = m.cfg_bool("keyword_case_insensitive", false);
            match read_up_to(&mut resp, KEYWORD_BYTES).await {
                Ok(body) => {
                    let body = String::from_utf8_lossy(&body);
                    latency = started.elapsed();
                    let found = if ci { body.to_lowercase().contains(&keyword.to_lowercase()) } else { body.contains(keyword) };
                    match (found, invert) {
                        (true, false) => CheckResult::up(latency, format!("HTTP {code} · keyword found")),
                        (false, true) => CheckResult::up(latency, format!("HTTP {code} · keyword absent")),
                        (false, false) => CheckResult::down(format!("Keyword \"{keyword}\" not found")).with_latency(latency),
                        (true, true) => CheckResult::down(format!("Keyword \"{keyword}\" present")).with_latency(latency),
                    }
                }
                Err(e) => CheckResult::down(format!("Failed reading body: {}", root_cause(&e))),
            }
        } else {
            CheckResult::up(latency, format!("HTTP {code}"))
        }
    }

    async fn check_dns(&self, m: &Monitor) -> CheckResult {
        let Some(resolver) = &self.resolver else { return CheckResult::down("resolver unavailable") };
        let rtype = match m.cfg_str("record_type").unwrap_or("A").to_uppercase().as_str() {
            "AAAA" => RecordType::AAAA,
            "CNAME" => RecordType::CNAME,
            "MX" => RecordType::MX,
            "TXT" => RecordType::TXT,
            "NS" => RecordType::NS,
            "SOA" => RecordType::SOA,
            "CAA" => RecordType::CAA,
            _ => RecordType::A,
        };
        let started = Instant::now();
        match resolver.lookup(m.target.as_str(), rtype).await {
            Ok(lookup) => {
                let latency = started.elapsed();
                let answers: Vec<String> = lookup.answers().iter().map(|r| r.data.to_string()).collect();
                if answers.is_empty() {
                    return CheckResult::down(format!("No {rtype} records")).with_latency(latency);
                }
                let joined = answers.join(", ");
                if let Some(expected) = m.cfg_str("expected") {
                    if !answers_match(&answers, expected) {
                        return CheckResult::down(format!("Expected \"{expected}\", got {joined}")).with_latency(latency);
                    }
                }
                CheckResult::up(latency, truncate(&joined, 200))
            }
            Err(e) if e.is_no_records_found() => CheckResult::down(format!("No {rtype} records")),
            Err(e) => CheckResult::down(format!("DNS lookup failed: {e}")),
        }
    }
}

/// How much of a page is searched for the keyword.
const KEYWORD_BYTES: usize = 4 << 20;

/// Reads at most `max` bytes, so an endless answer can't use up the memory.
pub async fn read_up_to(r: &mut reqwest::Response, max: usize) -> Result<Vec<u8>, reqwest::Error> {
    let mut out = Vec::new();
    while let Some(chunk) = r.chunk().await? {
        out.extend_from_slice(&chunk[..chunk.len().min(max - out.len())]);
        if out.len() >= max {
            break;
        }
    }
    Ok(out)
}

/// Whether one of the answers is the expected one. Part of an answer is enough for text ("v=spf1", a mail server
/// without its priority), but 10.0.0.1 must not match 10.0.0.10.
fn answers_match(answers: &[String], expected: &str) -> bool {
    let clean = |s: &str| s.trim().trim_matches('"').trim_end_matches('.').to_lowercase();
    let want = clean(expected);
    let part = want.parse::<IpAddr>().is_err();
    answers.iter().map(|a| clean(a)).any(|a| a == want || (part && a.contains(&want)))
}

async fn check_tcp(target: &str, timeout: Duration) -> CheckResult {
    let started = Instant::now();
    match tokio::time::timeout(timeout, tokio::net::TcpStream::connect(target)).await {
        Ok(Ok(_)) => CheckResult::up(started.elapsed(), "Port open"),
        Ok(Err(e)) => CheckResult::down(format!("Connection failed: {e}")),
        Err(_) => CheckResult::down(format!("Timed out after {}s", timeout.as_secs())),
    }
}

async fn check_ping(host: &str, timeout: Duration) -> CheckResult {
    let ip = match host.parse::<IpAddr>() {
        Ok(ip) => ip,
        Err(_) => match tokio::time::timeout(timeout, tokio::net::lookup_host((host, 0))).await {
            Err(_) => return CheckResult::down(format!("Could not resolve host within {}s", timeout.as_secs())),
            Ok(Ok(mut addrs)) => match addrs.next() {
                Some(a) => a.ip(),
                None => return CheckResult::down("Host did not resolve"),
            },
            Ok(Err(e)) => return CheckResult::down(format!("Could not resolve host: {e}")),
        },
    };
    let config = match ip {
        IpAddr::V4(_) => surge_ping::Config::default(),
        IpAddr::V6(_) => surge_ping::Config::builder().kind(surge_ping::ICMP::V6).build(),
    };
    let client = match surge_ping::Client::new(&config) {
        Ok(c) => c,
        Err(e) => return CheckResult::down(format!("ICMP not permitted ({e}). Grant CAP_NET_RAW or allow unprivileged ping.")),
    };
    let mut pinger = client.pinger(ip, surge_ping::PingIdentifier(rand::random())).await;
    pinger.timeout(timeout);
    match pinger.ping(surge_ping::PingSequence(0), &[0u8; 32]).await {
        Ok((_, rtt)) => CheckResult::up(rtt, format!("Reply from {ip}")),
        Err(surge_ping::SurgeError::Timeout { .. }) => CheckResult::down(format!("No reply from {ip} within {}s", timeout.as_secs())),
        Err(e) => CheckResult::down(format!("Ping failed: {e}")),
    }
}

/// Parse "200-299,301,404" style expectations.
pub fn status_matches(spec: &str, code: u16) -> bool {
    spec.split(',').map(str::trim).filter(|s| !s.is_empty()).any(|part| match part.split_once('-') {
        Some((a, b)) => match (a.trim().parse::<u16>(), b.trim().parse::<u16>()) {
            (Ok(a), Ok(b)) => (a..=b).contains(&code),
            _ => false,
        },
        None => {
            if let Some(prefix) = part.strip_suffix("xx").or_else(|| part.strip_suffix("XX")) {
                prefix.parse::<u16>().map(|p| code / 100 == p).unwrap_or(false)
            } else {
                part.parse::<u16>().map(|c| c == code).unwrap_or(false)
            }
        }
    })
}

fn parse_headers(v: Option<&serde_json::Value>) -> HeaderMap {
    let mut map = HeaderMap::new();
    let mut add = |k: &str, v: &str| {
        if let (Ok(k), Ok(v)) = (HeaderName::from_bytes(k.trim().as_bytes()), HeaderValue::from_str(v.trim())) {
            map.append(k, v);
        }
    };
    match v {
        Some(serde_json::Value::Object(o)) => {
            for (k, v) in o {
                if let Some(s) = v.as_str() {
                    add(k, s);
                }
            }
        }
        Some(serde_json::Value::String(s)) => {
            for line in s.lines() {
                if let Some((k, v)) = line.split_once(':') {
                    add(k, v);
                }
            }
        }
        _ => {}
    }
    map
}

pub fn root_cause(e: &(dyn std::error::Error + 'static)) -> String {
    let mut cur: &(dyn std::error::Error + 'static) = e;
    while let Some(next) = cur.source() {
        cur = next;
    }
    cur.to_string()
}

fn describe_reqwest(e: &reqwest::Error, timeout_s: i64) -> String {
    if e.is_timeout() {
        format!("Timed out after {timeout_s}s")
    } else if let Some(problem) = tls::describe(e) {
        problem
    } else if e.is_connect() {
        format!("Connection failed: {}", root_cause(e))
    } else if e.is_redirect() {
        "Too many redirects".into()
    } else {
        root_cause(e)
    }
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(n).collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dns_answers() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(answers_match(&a(&["10.0.0.2", "10.0.0.1"]), "10.0.0.1"));
        assert!(!answers_match(&a(&["10.0.0.10"]), "10.0.0.1"));
        assert!(answers_match(&a(&["10 mail.example.com."]), "mail.example.com"));
        assert!(answers_match(&a(&["\"v=spf1 -all\""]), "V=SPF1"));
    }

    #[test]
    fn status_specs() {
        assert!(status_matches("200-299", 204));
        assert!(!status_matches("200-299", 301));
        assert!(status_matches("200-299, 301", 301));
        assert!(status_matches("2xx,404", 404));
        assert!(status_matches("3xx", 302));
        assert!(!status_matches("", 200));
    }
}

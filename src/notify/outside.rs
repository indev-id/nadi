//! Requests to addresses that strangers chose. They must never reach this machine or its private network.

use super::{channels, Fail};
use crate::app::AppState;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use serde_json::Value;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

/// Only answers with public addresses, whatever the DNS says. This is checked for every connection,
/// so a name that starts pointing somewhere private later doesn't get through either.
struct PublicOnly;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        Box::pin(async move {
            let found: Vec<SocketAddr> = tokio::net::lookup_host((name.as_str(), 0)).await?.filter(|a| is_public(a.ip())).collect();
            if found.is_empty() {
                return Err("the address is not on the public internet".into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

pub fn client() -> reqwest::Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .user_agent(concat!("nadi/", env!("CARGO_PKG_VERSION")))
        .redirect(reqwest::redirect::Policy::none())
        .dns_resolver(Arc::new(PublicOnly))
        .build()
}

/// An https address that isn't a private IP. Names are checked when connecting.
pub fn acceptable(url: &str) -> bool {
    if url.len() > 2000 {
        return false;
    }
    let Ok(u) = reqwest::Url::parse(url) else { return false };
    let Some(host) = u.host_str() else { return false };
    let ip = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>().ok();
    u.scheme() == "https" && ip.map_or(host != "localhost", is_public)
}

pub async fn post(app: &AppState, url: &str, body: &Value) -> Result<(), Fail> {
    if crate::demo::active() {
        return Ok(());
    }
    if !acceptable(url) {
        return Err(Fail::permanent("not a public https address"));
    }
    channels::check(app.outside.post(url).json(body).send().await).await
}

pub fn is_public(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v) => {
            let [a, b, c, _] = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_documentation()
                || a == 0
                || a >= 224
                || (a == 100 && (64..128).contains(&b))
                || (a == 192 && b == 0 && c == 0)
                || (a == 198 && (b == 18 || b == 19)))
        }
        IpAddr::V6(v) => {
            let s = v.segments();
            let v4 = |hi: u16, lo: u16| IpAddr::V4(Ipv4Addr::from((u32::from(hi) << 16) | u32::from(lo)));
            match s[0] {
                // Addresses that carry an IPv4 address inside.
                0x2002 => is_public(v4(s[1], s[2])),
                0x64 if s[1] == 0xff9b => is_public(v4(s[6], s[7])),
                // The rest of the public internet is 2000::/3.
                0x2000..=0x3fff => !(s[0] == 0x2001 && (s[1] == 0xdb8 || s[1] == 0)),
                _ => false,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_addresses_are_refused() {
        for bad in [
            "http://example.com", "https://127.0.0.1/", "https://10.1.2.3", "https://169.254.169.254/latest", "https://[::1]/", "https://[fd00::1]",
            "https://[::ffff:10.0.0.1]/", "https://2130706433/", "https://0x7f.1/", "https://localhost/", "https://100.100.1.1", "https://[64:ff9b::a00:1]/", "nope",
        ] {
            assert!(!acceptable(bad), "{bad}");
        }
        for good in ["https://example.com/hook?x=1", "https://1.1.1.1/", "https://[2606:4700:4700::1111]/"] {
            assert!(acceptable(good), "{good}");
        }
        assert!(!acceptable(&format!("https://example.com/{}", "x".repeat(3000))));
    }

    #[tokio::test]
    async fn names_that_point_inside_are_refused() {
        // localhost with a dot resolves like localhost but is not caught by its spelling.
        let e = client().unwrap().get("https://localhost./").send().await.unwrap_err();
        assert!(format!("{e:?}").contains("not on the public internet"), "{e:?}");
    }
}

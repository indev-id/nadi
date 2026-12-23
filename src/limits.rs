//! Counts attempts per key, for the few things a stranger can do: guess passwords and subscribe.

use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::time::{Duration, Instant};

pub struct Limiter {
    max: u32,
    window: Duration,
    seen: Mutex<HashMap<String, (u32, Instant)>>,
}

impl Limiter {
    pub fn new(max: u32, window: Duration) -> Self {
        Limiter { max, window, seen: Default::default() }
    }

    pub fn blocked(&self, key: &str) -> bool {
        self.seen.lock().get(key).is_some_and(|(n, since)| *n >= self.max && since.elapsed() < self.window)
    }

    /// Count one attempt. Returns whether it was still allowed.
    pub fn hit(&self, key: &str) -> bool {
        let mut seen = self.seen.lock();
        if seen.len() >= 10_000 {
            seen.retain(|_, (_, since)| since.elapsed() < self.window);
            if seen.len() >= 10_000 {
                seen.clear();
            }
        }
        let e = seen.entry(key.to_string()).or_insert((0, Instant::now()));
        if e.1.elapsed() >= self.window {
            *e = (0, Instant::now());
        }
        e.0 = e.0.saturating_add(1);
        e.0 <= self.max
    }

    pub fn clear(&self, key: &str) {
        self.seen.lock().remove(key);
    }
}

/// Who is asking. Behind a reverse proxy every connection comes from the proxy, which adds the real address as the
/// last entry of X-Forwarded-For. That header is ignored on connections straight from the internet, where anyone can write it.
pub fn client_ip(peer: SocketAddr, headers: &axum::http::HeaderMap) -> IpAddr {
    let ip = peer.ip().to_canonical();
    let local = match ip {
        IpAddr::V4(v) => v.is_loopback() || v.is_private() || v.is_link_local(),
        IpAddr::V6(v) => v.is_loopback() || (v.segments()[0] & 0xfe00) == 0xfc00,
    };
    if !local {
        return ip;
    }
    let forwarded = headers.get_all("x-forwarded-for").iter().next_back().and_then(|v| v.to_str().ok()).and_then(|v| v.rsplit(',').next());
    forwarded.and_then(|v| v.trim().parse().ok()).unwrap_or(ip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_after_the_maximum_and_forgets_after_the_window() {
        let l = Limiter::new(2, Duration::from_millis(40));
        assert!(l.hit("a") && l.hit("a") && !l.hit("a"));
        assert!(l.blocked("a") && !l.blocked("b"));
        std::thread::sleep(Duration::from_millis(50));
        assert!(!l.blocked("a") && l.hit("a"));
    }

    #[test]
    fn forwarded_addresses_only_count_behind_a_proxy() {
        let mut h = axum::http::HeaderMap::new();
        h.insert("x-forwarded-for", "1.1.1.1, 9.9.9.9".parse().unwrap());
        assert_eq!(client_ip("127.0.0.1:1".parse().unwrap(), &h).to_string(), "9.9.9.9");
        assert_eq!(client_ip("8.8.8.8:1".parse().unwrap(), &h).to_string(), "8.8.8.8");
    }
}

//! What nadi knows about each monitor right now. Plain data and no I/O, so every rule about what counts as an outage,
//! a recovery or a warning that something expires lives here and is tested here.

use super::checks::CheckResult;
use super::domain::Registration;
use super::tls::{soonest, Cert};
use crate::app::{DOWN, MAINTENANCE, PENDING, UNKNOWN, UP};
use crate::util::DAY_MS;
use serde::Serialize;
use std::collections::VecDeque;

pub const RECENT_CAP: usize = 90;

#[derive(Clone, Copy, Debug, Serialize)]
pub struct Beat {
    pub t: i64,
    pub s: i8,
    pub l: Option<i64>,
}

/// In-memory, always-fresh view of a monitor.
#[derive(Clone, Debug, Serialize)]
pub struct Live {
    pub status: i8,
    pub latency_ms: Option<i64>,
    pub last_check: i64,
    pub message: String,
    pub since: i64,
    #[serde(skip)]
    pub fails: u32,
    /// When the confirmed outage that is still open began. It outlives maintenance, pauses and restarts, so the
    /// recovery is always noticed and nobody is alerted twice about the same outage.
    #[serde(skip)]
    pub outage: Option<i64>,
    pub cert_expires_at: Option<i64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub certs: Vec<Cert>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub domain: Option<Registration>,
    /// The certificate or domain name (by expiry) and the number of days we last warned about.
    #[serde(skip)]
    pub expiry_warned: Option<(i64, i64)>,
    #[serde(skip)]
    pub last_push: Option<i64>,
    #[serde(skip)]
    pub day: Day,
    pub recent: VecDeque<Beat>,
}

impl Default for Live {
    fn default() -> Self {
        Live {
            status: UNKNOWN,
            latency_ms: None,
            last_check: 0,
            message: String::new(),
            since: crate::util::now_ms(),
            fails: 0,
            outage: None,
            cert_expires_at: None,
            certs: vec![],
            domain: None,
            expiry_warned: None,
            last_push: None,
            day: Day::default(),
            recent: VecDeque::with_capacity(RECENT_CAP),
        }
    }
}

/// Something worth recording or telling people about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Down,
    Up { after_ms: i64 },
    MaintenanceStarted,
    MaintenanceEnded,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExpiryWarning {
    pub expires_at: i64,
    pub level: i64,
    pub days_left: i64,
}

#[derive(Debug, PartialEq)]
pub struct Applied {
    pub status: i8,
    pub change: Option<Change>,
    pub expiry: Option<ExpiryWarning>,
}

impl Live {
    /// What a list needs: the latest checks, not all of them.
    pub fn brief(&self) -> Live {
        let skip = self.recent.len().saturating_sub(40);
        Live {
            message: self.message.clone(),
            certs: vec![],
            domain: self.domain.clone(),
            day: Day::default(),
            recent: self.recent.iter().skip(skip).copied().collect(),
            ..*self
        }
    }

    /// Take in the result of a check.
    pub fn apply(&mut self, now: i64, res: &CheckResult, retries: i64, in_maintenance: bool, warn_days: i64) -> Applied {
        let prev = self.status;
        let mut change = None;
        let status = if in_maintenance {
            // Failures are expected here and don't count towards an alert afterwards.
            self.fails = 0;
            if prev != MAINTENANCE {
                change = Some(Change::MaintenanceStarted);
            }
            MAINTENANCE
        } else if res.ok {
            self.fails = 0;
            match self.outage.take() {
                Some(began) => change = Some(Change::Up { after_ms: now - began }),
                None if prev == MAINTENANCE => change = Some(Change::MaintenanceEnded),
                None => {}
            }
            UP
        } else if res.unsure {
            if self.outage.is_some() { DOWN } else { PENDING }
        } else {
            self.fails = self.fails.saturating_add(1);
            if self.outage.is_some() {
                DOWN
            } else if i64::from(self.fails) > retries {
                self.outage = Some(now);
                change = Some(Change::Down);
                DOWN
            } else {
                PENDING
            }
        };
        // `since` marks the last real state change; short pending blips don't reset it.
        if status == DOWN {
            self.since = self.outage.unwrap_or(now);
        } else if status != prev && status != PENDING && !(status == UP && prev == PENDING) {
            self.since = now;
        }
        self.status = status;
        self.latency_ms = res.latency_ms;
        self.last_check = now;
        self.message.clone_from(&res.message);
        if self.recent.len() >= RECENT_CAP {
            self.recent.pop_front();
        }
        self.recent.push_back(Beat { t: now, s: status, l: res.latency_ms });
        self.day.add(now, status, res.latency_ms);
        let expires_at = soonest(&res.certs).map(|c| c.expires_at);
        if res.ok || expires_at.is_some() {
            self.cert_expires_at = expires_at;
            self.certs.clone_from(&res.certs);
        }
        // When it ran out and the check failed, the outage says so already.
        if res.domain.is_some() {
            self.domain.clone_from(&res.domain);
        }
        let expires_at = expires_at.or(res.domain.as_ref().map(|d| d.expires_at));
        let news = expires_at.filter(|at| res.ok || *at > now);
        Applied { status, change, expiry: news.and_then(|at| self.check_expiry(now, at, warn_days)) }
    }

    /// Warn at the monitor's setting and then at 30, 14, 7, 3 and 1 days before expiry, once each per certificate or registration.
    fn check_expiry(&mut self, now: i64, exp: i64, warn_days: i64) -> Option<ExpiryWarning> {
        let days_left = (exp - now).div_euclid(DAY_MS);
        let level = [warn_days, 30, 14, 7, 3, 1].into_iter().filter(|t| *t <= warn_days && days_left <= *t).min()?;
        // Servers behind one address can answer with different certificates for a while, so an older one only
        // counts when it is more urgent than what we already said.
        let news = match self.expiry_warned {
            Some((warned, at)) => exp > warned || level < at,
            None => true,
        };
        if !news {
            return None;
        }
        self.expiry_warned = Some((exp.max(self.expiry_warned.map_or(exp, |w| w.0)), level));
        Some(ExpiryWarning { expires_at: exp, level, days_left })
    }
}

/// The last 24 hours of checks in half-hour steps. Lists read this instead of adding up a day of rows per request.
#[derive(Clone, Debug, Default)]
pub struct Day(VecDeque<Slot>);

#[derive(Clone, Copy, Debug, Default)]
pub struct Slot {
    /// Half hours since 1970.
    pub at: i64,
    pub up: u32,
    pub down: u32,
    pub latency_sum: i64,
    pub latency_n: u32,
}

impl Day {
    pub const STEP_MS: i64 = DAY_MS / 48;

    pub fn restore(slots: Vec<Slot>) -> Self {
        Day(slots.into())
    }

    fn add(&mut self, ts: i64, status: i8, latency_ms: Option<i64>) {
        if status == MAINTENANCE {
            return;
        }
        let at = ts.div_euclid(Self::STEP_MS);
        if self.0.back().is_none_or(|s| s.at < at) {
            self.0.push_back(Slot { at, ..Default::default() });
            while self.0.front().is_some_and(|s| s.at <= at - 48) {
                self.0.pop_front();
            }
        }
        if let Some(s) = self.0.back_mut() {
            match status {
                DOWN => s.down += 1,
                _ => s.up += 1,
            }
            if let (UP, Some(l)) = (status, latency_ms) {
                s.latency_sum += l;
                s.latency_n += 1;
            }
        }
    }

    pub fn slots(&self, now: i64) -> impl Iterator<Item = &Slot> {
        let oldest = now.div_euclid(Self::STEP_MS) - 48;
        self.0.iter().filter(move |s| s.at > oldest)
    }

    /// (good checks, failed checks, average response time)
    pub fn totals(&self, now: i64) -> (i64, i64, Option<i64>) {
        let (mut up, mut down, mut sum, mut n) = (0, 0, 0, 0);
        for s in self.slots(now) {
            up += i64::from(s.up);
            down += i64::from(s.down);
            sum += s.latency_sum;
            n += i64::from(s.latency_n);
        }
        (up, down, (n > 0).then(|| (sum as f64 / n as f64).round() as i64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const MIN: i64 = 60_000;

    fn ok() -> CheckResult {
        CheckResult::up(Duration::from_millis(50), "HTTP 200")
    }
    fn bad() -> CheckResult {
        CheckResult::down("HTTP 500")
    }
    /// Feeds one result per minute and returns what changed. Maintenance is `m`/`M` for a good/bad check in a window.
    fn run(l: &mut Live, start: i64, retries: i64, checks: &str) -> Vec<(i64, Change)> {
        let mut out = vec![];
        for (i, c) in checks.chars().enumerate() {
            let res = if c == '.' || c == 'm' { ok() } else { bad() };
            if let Some(ch) = l.apply(start + i as i64 * MIN, &res, retries, c.eq_ignore_ascii_case(&'m'), 14).change {
                out.push((i as i64, ch));
            }
        }
        out
    }

    #[test]
    fn alerts_once_after_the_retries_and_once_on_recovery() {
        let mut l = Live::default();
        assert_eq!(run(&mut l, 0, 1, ".x.xxxx.."), vec![(4, Change::Down), (7, Change::Up { after_ms: 3 * MIN })]);
        assert_eq!((l.status, l.since), (UP, 7 * MIN));
    }

    #[test]
    fn recovery_during_or_after_maintenance_is_noticed() {
        let mut l = Live::default();
        let got = run(&mut l, 0, 0, ".xMmm.");
        assert_eq!(got, vec![(1, Change::Down), (2, Change::MaintenanceStarted), (5, Change::Up { after_ms: 4 * MIN })]);
    }

    #[test]
    fn an_outage_that_outlasts_maintenance_is_not_announced_twice() {
        let mut l = Live::default();
        assert_eq!(run(&mut l, 0, 0, "xMMxx"), vec![(0, Change::Down), (1, Change::MaintenanceStarted)]);
        assert_eq!((l.status, l.since), (DOWN, 0));
    }

    #[test]
    fn failures_during_maintenance_do_not_count_afterwards() {
        let mut l = Live::default();
        let got = run(&mut l, 0, 1, ".MMMx.");
        assert_eq!(got, vec![(1, Change::MaintenanceStarted)]);
        assert_eq!(run(&mut Live::default(), 0, 1, "mm."), vec![(0, Change::MaintenanceStarted), (2, Change::MaintenanceEnded)]);
    }

    #[test]
    fn each_certificate_warns_once_per_step_and_again_after_renewal() {
        let mut l = Live::default();
        let mut at = |day: i64, exp_day: i64| l.check_expiry(day * DAY_MS, exp_day * DAY_MS, 14).map(|w| w.level);
        assert_eq!([at(0, 20), at(6, 20), at(7, 20), at(13, 20), at(14, 20)], [None, Some(14), None, Some(7), None]);
        assert_eq!([at(15, 110), at(15, 20), at(16, 110)], [None, None, None], "renewed, old one still served sometimes");
        assert_eq!([at(96, 110), at(97, 110)], [Some(14), None], "the next certificate gets its own warnings");
    }

    #[test]
    fn the_first_certificate_to_expire_counts_and_an_outage_is_not_said_twice() {
        let cert = |host: &str, day: i64| Cert { host: host.into(), expires_at: day * DAY_MS, issuer: String::new(), names: vec![] };
        let with = |ok: bool, certs: Vec<Cert>| CheckResult { certs, ..if ok { CheckResult::up(std::time::Duration::ZERO, "") } else { bad() } };
        let mut l = Live::default();
        let done = l.apply(0, &with(true, vec![cert("a", 90), cert("b", 5)]), 0, false, 14);
        assert_eq!((done.expiry.map(|w| w.expires_at), l.cert_expires_at, l.certs.len()), (Some(5 * DAY_MS), Some(5 * DAY_MS), 2));
        assert_eq!(l.apply(6 * DAY_MS, &with(false, vec![cert("b", 5)]), 0, false, 14), Applied { status: DOWN, change: Some(Change::Down), expiry: None });
        l.apply(6 * DAY_MS, &bad(), 0, false, 14);
        assert_eq!(l.certs.len(), 1, "still shown while nothing answers");
        l.apply(7 * DAY_MS, &with(true, vec![]), 0, false, 14);
        assert_eq!((l.cert_expires_at, l.certs.len()), (None, 0), "gone when the address has none anymore");
    }

    #[test]
    fn an_unsure_result_never_starts_or_ends_an_outage() {
        let unsure = CheckResult { unsure: true, ..bad() };
        let mut l = Live::default();
        for i in 0..5 {
            assert_eq!(l.apply(i, &unsure, 0, false, 14), Applied { status: PENDING, change: None, expiry: None });
        }
        assert_eq!(l.apply(6, &bad(), 1, false, 14).status, PENDING, "the unsure ones did not count");
        assert_eq!(l.apply(7, &bad(), 1, false, 14).change, Some(Change::Down));
        assert_eq!(l.apply(8, &unsure, 1, false, 14), Applied { status: DOWN, change: None, expiry: None });
    }

    #[test]
    fn a_domain_name_warns_and_is_remembered() {
        let until = |day: i64| Some(Registration { expires_at: day * DAY_MS, registrar: "R".into() });
        let mut l = Live::default();
        let good = CheckResult { domain: until(20), ..ok() };
        assert_eq!(l.apply(0, &good, 0, false, 30).expiry.map(|w| (w.level, w.days_left)), Some((30, 20)));
        assert_eq!(l.apply(DAY_MS, &good, 0, false, 30).expiry, None);
        l.apply(2 * DAY_MS, &CheckResult { unsure: true, ..bad() }, 0, false, 30);
        assert_eq!(l.domain, until(20), "still shown while the registry can't be asked");
    }

    #[test]
    fn the_day_forgets_what_is_older_than_24_hours() {
        let mut d = Day::default();
        for i in 0..72 {
            d.add(i * Day::STEP_MS, if i % 2 == 0 { UP } else { DOWN }, Some(i));
        }
        let now = 71 * Day::STEP_MS + 5;
        assert_eq!(d.totals(now).0 + d.totals(now).1, 48);
        assert_eq!(d.totals(now).2, Some(47));
        assert_eq!(d.totals(now + 2 * DAY_MS), (0, 0, None));
        assert!(d.0.len() <= 49);
    }
}

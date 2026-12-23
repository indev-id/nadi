//! What nadi knows about each monitor right now. Plain data and no I/O, so every rule about what counts as an outage,
//! a recovery or a certificate warning lives here and is tested here.

use super::checks::CheckResult;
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
    /// The certificate (by expiry) and the number of days we last warned about.
    #[serde(skip)]
    pub cert_warned: Option<(i64, i64)>,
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
            cert_warned: None,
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
pub struct CertWarning {
    pub expires_at: i64,
    pub level: i64,
    pub days_left: i64,
}

#[derive(Debug, PartialEq)]
pub struct Applied {
    pub status: i8,
    pub change: Option<Change>,
    pub cert: Option<CertWarning>,
}

impl Live {
    /// What a list needs: the latest checks, not all of them.
    pub fn brief(&self) -> Live {
        let skip = self.recent.len().saturating_sub(40);
        Live {
            message: self.message.clone(),
            day: Day::default(),
            recent: self.recent.iter().skip(skip).copied().collect(),
            ..*self
        }
    }

    /// Take in the result of a check.
    pub fn apply(&mut self, now: i64, res: &CheckResult, retries: i64, in_maintenance: bool, cert_warn_days: i64) -> Applied {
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
        Applied { status, change, cert: self.check_cert(now, res.cert_expires_at, cert_warn_days) }
    }

    /// Warn at the monitor's setting and then at 30, 14, 7, 3 and 1 days before expiry, once each per certificate.
    fn check_cert(&mut self, now: i64, expires_at: Option<i64>, warn_days: i64) -> Option<CertWarning> {
        let exp = expires_at?;
        self.cert_expires_at = Some(exp);
        let days_left = (exp - now).div_euclid(DAY_MS);
        let level = [warn_days, 30, 14, 7, 3, 1].into_iter().filter(|t| *t <= warn_days && days_left <= *t).min()?;
        // Servers behind one address can answer with different certificates for a while, so an older one only
        // counts when it is more urgent than what we already said.
        let news = match self.cert_warned {
            Some((warned, at)) => exp > warned || level < at,
            None => true,
        };
        if !news {
            return None;
        }
        self.cert_warned = Some((exp.max(self.cert_warned.map_or(exp, |w| w.0)), level));
        Some(CertWarning { expires_at: exp, level, days_left })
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
        if self.0.back().map_or(true, |s| s.at < at) {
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
        let mut at = |day: i64, exp_day: i64| l.check_cert(day * DAY_MS, Some(exp_day * DAY_MS), 14).map(|w| w.level);
        assert_eq!([at(0, 20), at(6, 20), at(7, 20), at(13, 20), at(14, 20)], [None, Some(14), None, Some(7), None]);
        assert_eq!([at(15, 110), at(15, 20), at(16, 110)], [None, None, None], "renewed, old one still served sometimes");
        assert_eq!([at(96, 110), at(97, 110)], [Some(14), None], "the next certificate gets its own warnings");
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

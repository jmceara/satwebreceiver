// SPDX-License-Identifier: GPL-3.0-or-later

//! Automatic reconnection: the policy, the bounded backoff (a state machine timed by the
//! injectable clock) and the identity rule that decides whether a listed unit is the device that
//! was lost (`docs/modules/swr-device.md#automatic-reconnection`).

use std::time::Duration;

use crate::discovery::DeviceList;
use crate::identity::DeviceEntry;

/// Default first wait before a reconnection attempt.
pub const DEFAULT_INITIAL_INTERVAL: Duration = Duration::from_secs(1);
/// Default longest wait between two attempts.
pub const DEFAULT_MAX_INTERVAL: Duration = Duration::from_secs(30);
/// Shortest interval accepted by the policy.
pub const MIN_INTERVAL: Duration = Duration::from_millis(100);
/// Longest interval accepted by the policy.
pub const MAX_INTERVAL: Duration = Duration::from_secs(600);

/// How a device that was lost unexpectedly is reconnected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReconnectPolicy {
    /// Whether the manager reconnects automatically; off, a lost device is `Lost`.
    pub enabled: bool,
    /// Wait before the first attempt; doubled after each failed attempt.
    pub initial_interval: Duration,
    /// Longest wait between two attempts.
    pub max_interval: Duration,
}

impl ReconnectPolicy {
    /// The policy with both intervals inside [`MIN_INTERVAL`]..=[`MAX_INTERVAL`] and the maximum
    /// not below the initial one.
    #[must_use]
    pub fn bounded(self) -> Self {
        self.bounded_to(MAX_INTERVAL)
    }

    /// The policy with both intervals inside [`MIN_INTERVAL`]..=`limit` and the maximum not below
    /// the initial one. A remote source is bounded to [`crate::MAX_REMOTE_INTERVAL`] (ADR-034).
    #[must_use]
    pub fn bounded_to(self, limit: Duration) -> Self {
        let limit = limit.max(MIN_INTERVAL);
        let initial = self.initial_interval.clamp(MIN_INTERVAL, limit);
        let max = self.max_interval.clamp(initial, limit);
        Self {
            enabled: self.enabled,
            initial_interval: initial,
            max_interval: max,
        }
    }
}

impl Default for ReconnectPolicy {
    fn default() -> Self {
        Self {
            enabled: true,
            initial_interval: DEFAULT_INITIAL_INTERVAL,
            max_interval: DEFAULT_MAX_INTERVAL,
        }
    }
}

/// The backoff of one reconnection: when the next attempt is due and how many were made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Backoff {
    policy: ReconnectPolicy,
    interval: Duration,
    due: Duration,
    attempts: u32,
}

impl Backoff {
    /// A backoff started at `now`: the first attempt is due after the initial interval.
    #[cfg(test)]
    pub(crate) fn start(policy: ReconnectPolicy, now: Duration) -> Self {
        Self::start_within(policy, now, MAX_INTERVAL)
    }

    /// The same with the intervals bounded to `limit` (a remote source: one hour).
    pub(crate) fn start_within(policy: ReconnectPolicy, now: Duration, limit: Duration) -> Self {
        let policy = policy.bounded_to(limit);
        Self {
            policy,
            interval: policy.initial_interval,
            due: now.saturating_add(policy.initial_interval),
            attempts: 0,
        }
    }

    /// Whether an attempt is due at `now`.
    pub(crate) fn is_due(&self, now: Duration) -> bool {
        now >= self.due
    }

    /// A policy changed while reconnecting (ADR-034: the policy of an owned remote source applies
    /// at once): the next waits follow it; the attempt already due keeps its time.
    pub(crate) fn set_policy(&mut self, policy: ReconnectPolicy, limit: Duration) {
        self.policy = policy.bounded_to(limit);
        self.interval = self
            .interval
            .clamp(self.policy.initial_interval, self.policy.max_interval);
    }

    /// Time of the next attempt.
    pub(crate) fn due(&self) -> Duration {
        self.due
    }

    /// Records an attempt; returns its number, from 1.
    pub(crate) fn attempted(&mut self) -> u32 {
        self.attempts = self.attempts.saturating_add(1);
        self.attempts
    }

    /// The attempt made at `now` failed: the next one is due after twice the previous interval,
    /// at most the maximum. Returns the wait.
    pub(crate) fn failed(&mut self, now: Duration) -> Duration {
        self.interval = self
            .interval
            .saturating_mul(2)
            .min(self.policy.max_interval);
        self.due = now.saturating_add(self.interval);
        self.interval
    }
}

/// Whether a listed unit is the device that was lost.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Candidate {
    /// The device is listed again, unambiguously: reconnect with this entry.
    Found(Box<DeviceEntry>),
    /// Not listed.
    Absent,
    /// Listed under its identifier, but the match is not certain (unstable identifier): not
    /// reconnected.
    Ambiguous,
}

/// Looks for the lost device `lost` in `list`.
///
/// - Stable identifier (unique serial): the entry with the same identifier, on any port.
/// - Unstable identifier (connection path): the entry at the same path, only when it reports the
///   same manufacturer, model and serial and no other unit of the driver reports them too.
///   Otherwise the unit at that path may be another one and the match is ambiguous.
pub(crate) fn find(lost: &DeviceEntry, listed: &DeviceList) -> Candidate {
    let Some(entry) = listed.device(&lost.id) else {
        return Candidate::Absent;
    };
    if lost.stable_identifier {
        return Candidate::Found(Box::new((**entry).clone()));
    }
    let same_unit = |e: &DeviceEntry| {
        e.descriptor.driver == lost.descriptor.driver
            && e.descriptor.manufacturer == lost.descriptor.manufacturer
            && e.descriptor.model == lost.descriptor.model
            && e.descriptor.serial == lost.descriptor.serial
    };
    let lookalikes = listed.devices.iter().filter(|e| same_unit(e)).count();
    if same_unit(entry) && lookalikes == 1 {
        Candidate::Found(Box::new((**entry).clone()))
    } else {
        Candidate::Ambiguous
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use swr_sdr_hal::{DeviceDescriptor, DriverId};

    use super::*;
    use crate::identity::identify;

    fn policy(initial_ms: u64, max_ms: u64) -> ReconnectPolicy {
        ReconnectPolicy {
            enabled: true,
            initial_interval: Duration::from_millis(initial_ms),
            max_interval: Duration::from_millis(max_ms),
        }
    }

    #[test]
    fn the_wait_doubles_up_to_the_maximum() {
        let mut backoff = Backoff::start(policy(1000, 5000), Duration::ZERO);
        assert!(!backoff.is_due(Duration::from_millis(999)));
        assert!(backoff.is_due(Duration::from_millis(1000)));
        let waits: Vec<u64> = (0..5)
            .map(|_| {
                backoff.attempted();
                u64::try_from(backoff.failed(backoff.due()).as_millis()).unwrap()
            })
            .collect();
        assert_eq!(waits, [2000, 4000, 5000, 5000, 5000]);
        assert_eq!(backoff.attempted(), 6);
    }

    #[test]
    fn a_remote_source_may_wait_up_to_an_hour() {
        let hour = Duration::from_secs(3600);
        let p = policy(2000, 10_000_000);
        assert_eq!(p.bounded().max_interval, MAX_INTERVAL);
        assert_eq!(p.bounded_to(hour).max_interval, hour);
        let mut backoff = Backoff::start_within(policy(2_000_000, 3_600_000), Duration::ZERO, hour);
        backoff.attempted();
        assert_eq!(backoff.failed(backoff.due()), hour);
        backoff.set_policy(policy(500, 2000), hour);
        backoff.attempted();
        assert_eq!(backoff.failed(backoff.due()), Duration::from_secs(2));
    }

    #[test]
    fn intervals_are_kept_inside_their_limits() {
        let p = policy(1, 0).bounded();
        assert_eq!(p.initial_interval, MIN_INTERVAL);
        assert_eq!(p.max_interval, MIN_INTERVAL);
        let p = policy(10_000_000, 1).bounded();
        assert_eq!(p.initial_interval, MAX_INTERVAL);
        assert_eq!(p.max_interval, MAX_INTERVAL);
    }

    fn unit(serial: Option<&str>, path: &str) -> DeviceDescriptor {
        DeviceDescriptor {
            driver: DriverId::RtlSdr,
            manufacturer: "Maker".to_owned(),
            model: "Receiver".to_owned(),
            serial: serial.map(str::to_owned),
            path: path.to_owned(),
            simulated: false,
        }
    }

    fn list(units: Vec<DeviceDescriptor>) -> DeviceList {
        DeviceList {
            revision: 1,
            last_scan: None,
            devices: identify(DriverId::RtlSdr, units)
                .into_iter()
                .map(Arc::new)
                .collect(),
            drivers: Vec::new(),
        }
    }

    #[test]
    fn a_stable_identity_is_found_on_another_port() {
        let lost = identify(DriverId::RtlSdr, vec![unit(Some("A"), "usb-1")]).remove(0);
        let found = find(&lost, &list(vec![unit(Some("A"), "usb-7")]));
        assert!(matches!(found, Candidate::Found(e) if e.descriptor.path == "usb-7"));
        assert_eq!(find(&lost, &list(vec![])), Candidate::Absent);
    }

    #[test]
    fn an_unstable_identity_is_found_only_when_unambiguous() {
        let lost = identify(DriverId::RtlSdr, vec![unit(None, "usb-1")]).remove(0);
        assert!(matches!(
            find(&lost, &list(vec![unit(None, "usb-1")])),
            Candidate::Found(_)
        ));
        // A second identical unit: the one at usb-1 may be either.
        assert_eq!(
            find(&lost, &list(vec![unit(None, "usb-1"), unit(None, "usb-2")])),
            Candidate::Ambiguous
        );
        // Another model at the same port is another unit.
        let mut other = unit(None, "usb-1");
        other.model = "Other".to_owned();
        assert_eq!(find(&lost, &list(vec![other])), Candidate::Ambiguous);
        assert_eq!(
            find(&lost, &list(vec![unit(None, "usb-2")])),
            Candidate::Absent
        );
    }
}

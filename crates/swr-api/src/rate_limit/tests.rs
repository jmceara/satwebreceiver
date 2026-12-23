// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the limiter core with an injected clock (nanoseconds passed in).

use std::net::IpAddr;

use super::*;

const SECOND: u64 = 1_000_000_000;

fn limits(per_minute: u32, burst: u32) -> RateLimits {
    let limit = ClassLimit { per_minute, burst };
    RateLimits {
        enabled: true,
        classes: [limit; 6],
        max_keys: 1_024,
    }
}

fn limiter(limits: RateLimits) -> RateLimiter {
    RateLimiter::new(limits, Arc::new(RateCounters::default()))
}

fn address(text: &str) -> Key {
    address_key(Some(text.parse::<IpAddr>().unwrap()))
}

fn admitted(limiter: &RateLimiter, key: Key, class: RateClass, now: u64, count: u32) -> u32 {
    (0..count)
        .filter(|_| limiter.check(key, class, now) == Decision::Admit)
        .count()
        .try_into()
        .unwrap()
}

#[test]
fn a_burst_is_admitted_then_the_steady_rate() {
    // 60 per minute: one per second, burst 10.
    let limiter = limiter(limits(60, 10));
    let key = address("192.0.2.1");
    let start = 1_000 * SECOND;
    assert_eq!(admitted(&limiter, key, RateClass::Read, start, 50), 10);
    let Decision::Refuse { retry_after, .. } = limiter.check(key, RateClass::Read, start) else {
        panic!("refused");
    };
    assert_eq!(retry_after, 1);
    // Refill: one request per second from then on, never a second burst.
    for second in 1..=30 {
        let now = start + second * SECOND;
        assert_eq!(
            admitted(&limiter, key, RateClass::Read, now, 5),
            1,
            "second {second}"
        );
    }
    // After a pause the bucket fills up to the burst again, not beyond.
    let later = start + 1_000 * SECOND;
    assert_eq!(admitted(&limiter, key, RateClass::Read, later, 50), 10);
}

#[test]
fn the_retry_interval_is_the_time_to_the_next_token() {
    // 6 per minute: one every 10 s, burst 1.
    let limiter = limiter(limits(6, 1));
    let key = address("192.0.2.1");
    let start = 1_000 * SECOND;
    assert_eq!(limiter.check(key, RateClass::Heavy, start), Decision::Admit);
    let Decision::Refuse { retry_after, .. } =
        limiter.check(key, RateClass::Heavy, start + 3 * SECOND)
    else {
        panic!("refused");
    };
    assert_eq!(retry_after, 7);
    assert_eq!(
        limiter.check(key, RateClass::Heavy, start + 10 * SECOND),
        Decision::Admit
    );
}

#[test]
fn keys_and_classes_are_independent() {
    let limiter = limiter(limits(60, 3));
    let now = 1_000 * SECOND;
    let one = address("192.0.2.1");
    let two = address("192.0.2.2");
    assert_eq!(admitted(&limiter, one, RateClass::Read, now, 10), 3);
    assert_eq!(admitted(&limiter, two, RateClass::Read, now, 10), 3);
    assert_eq!(admitted(&limiter, one, RateClass::Write, now, 10), 3);
    assert_eq!(admitted(&limiter, one, RateClass::Static, now, 10), 3);
    let user = limiter.user_key("Admin");
    assert_eq!(
        user,
        limiter.user_key("admin"),
        "names compare in lower case"
    );
    assert_eq!(admitted(&limiter, user, RateClass::Read, now, 10), 3);
}

#[test]
fn an_ipv6_host_is_one_key_for_its_whole_network() {
    let limiter = limiter(limits(60, 2));
    let now = 1_000 * SECOND;
    assert_eq!(address("2001:db8:1:2::1"), address("2001:db8:1:2:ffff::9"));
    assert_ne!(address("2001:db8:1:2::1"), address("2001:db8:1:3::1"));
    assert_eq!(address("::ffff:192.0.2.1"), address("192.0.2.1"));
    assert_eq!(
        admitted(
            &limiter,
            address("2001:db8:1:2::1"),
            RateClass::Read,
            now,
            2
        ),
        2
    );
    assert_eq!(
        admitted(
            &limiter,
            address("2001:db8:1:2::7"),
            RateClass::Read,
            now,
            2
        ),
        0
    );
}

#[test]
fn each_class_has_its_own_limit_from_the_profile_and_the_configuration() {
    let defaults = RateLimits::default();
    assert_eq!(
        defaults.limit(RateClass::Read).per_minute,
        DEFAULT_READ_PER_MINUTE
    );
    assert_eq!(
        defaults.limit(RateClass::Static).per_minute,
        DEFAULT_READ_PER_MINUTE
    );
    assert_eq!(
        defaults.limit(RateClass::Write).per_minute,
        DEFAULT_WRITE_PER_MINUTE
    );
    assert_eq!(
        defaults.limit(RateClass::Heavy).per_minute,
        DEFAULT_HEAVY_PER_MINUTE
    );
    assert_eq!(defaults.limit(RateClass::Auth).per_minute, AUTH_PER_MINUTE);
    assert_eq!(
        defaults.limit(RateClass::WebSocket).per_minute,
        WEBSOCKET_PER_MINUTE
    );
    assert_eq!(
        defaults.limit(RateClass::Read).burst,
        DEFAULT_READ_PER_MINUTE * DEFAULT_BURST_SECONDS / 60
    );
    let pi3 = PerformanceProfile::catalog(
        ProfileId::RaspberryPi3,
        swr_core::SelectionReason::Board,
        None,
    );
    let pi3 = RateLimits::for_profile(&pi3);
    assert_eq!(pi3.limit(RateClass::Read).per_minute, PI3_READ_PER_MINUTE);
    assert_eq!(pi3.max_keys, PI3_MAX_KEYS);

    let mut security = swr_config::Security::default();
    assert_eq!(
        pi3.with_security(&security)
            .limit(RateClass::Read)
            .per_minute,
        PI3_READ_PER_MINUTE
    );
    security.rate_limit_read_per_minute = 6_000;
    security.rate_limit_heavy_per_minute = 6;
    security.rate_limit_burst_seconds = 60;
    security.rate_limit_enabled = false;
    let configured = pi3.with_security(&security);
    assert_eq!(
        configured.limit(RateClass::Read),
        ClassLimit {
            per_minute: 6_000,
            burst: 6_000
        }
    );
    assert_eq!(configured.limit(RateClass::Static).per_minute, 6_000);
    assert_eq!(
        configured.limit(RateClass::Heavy),
        ClassLimit {
            per_minute: 6,
            burst: 6
        }
    );
    assert_eq!(
        configured.limit(RateClass::Write).per_minute,
        PI3_WRITE_PER_MINUTE
    );
    assert_eq!(
        configured.limit(RateClass::Auth).per_minute,
        AUTH_PER_MINUTE
    );
    assert!(!configured.enabled);
    assert_eq!(configured.max_keys, PI3_MAX_KEYS);
}

#[test]
fn a_disabled_limiter_admits_everything() {
    let mut limits = limits(1, 1);
    limits.enabled = false;
    let limiter = limiter(limits);
    assert_eq!(
        admitted(&limiter, Key::Unknown, RateClass::Heavy, SECOND, 1_000),
        1_000
    );
}

#[test]
fn a_flood_of_distinct_addresses_keeps_the_tables_at_their_bound() {
    let mut limits = limits(60, 2);
    limits.max_keys = 256;
    let limiter = limiter(limits);
    let now = 1_000 * SECOND;
    for n in 0..200_000_u32 {
        let [a, b, c, d] = n.to_be_bytes();
        let key = address_key(Some(IpAddr::from([0x0a ^ a, b, c, d])));
        limiter.check(key, RateClass::Read, now);
    }
    let per_shard = 256_usize.div_ceil(SHARDS);
    assert!(limiter.tracked_keys() <= per_shard * SHARDS);
    assert!(limiter.tracked_keys() > 0);
    for shard in &*limiter.shards {
        let table = lock(shard);
        assert_eq!(table.capacity(), per_shard);
        assert!(table.len() <= per_shard);
    }
    assert!(limiter.counters().evicted() > 0);
}

/// Eviction tolerance: an abusive key that is forgotten comes back with one full burst, never
/// more. To be forgotten it must be the least recently used of its table, which takes a whole
/// table of newer keys (`docs/security/rate-limiting.md#bounded-state`).
#[test]
fn an_evicted_key_regains_at_most_one_burst() {
    let mut limits = limits(60, 5);
    limits.max_keys = SHARDS; // one key per table
    let limiter = limiter(limits);
    let now = 1_000 * SECOND;
    let abuser = address("192.0.2.66");
    assert_eq!(admitted(&limiter, abuser, RateClass::Read, now, 100), 5);
    // While it keeps sending it stays the most recent key of its table and is never forgotten.
    assert_eq!(admitted(&limiter, abuser, RateClass::Read, now, 100), 0);
    // Other keys push it out of its table; it returns with one burst only.
    for n in 0..=255_u8 {
        limiter.check(
            address_key(Some(IpAddr::from([198, 51, 100, n]))),
            RateClass::Read,
            now,
        );
    }
    let regained = admitted(&limiter, abuser, RateClass::Read, now, 100);
    assert!(regained <= 5, "{regained}");
}

#[test]
fn refusals_are_logged_once_per_key_and_minute_with_their_count() {
    let limiter = limiter(limits(60, 1));
    let key = address("192.0.2.1");
    let start = 6_000 * SECOND;
    assert_eq!(limiter.check(key, RateClass::Read, start), Decision::Admit);
    let logs: Vec<Option<u32>> = (0..100)
        .map(|_| match limiter.check(key, RateClass::Read, start) {
            Decision::Refuse { log, .. } => log,
            Decision::Admit => panic!("refused"),
        })
        .collect();
    assert_eq!(logs[0], Some(1));
    assert!(logs[1..].iter().all(Option::is_none));
    // In the next minute the next entry carries the 99 refusals not logged.
    let next = start + 60 * SECOND;
    limiter.check(key, RateClass::Read, next);
    let Decision::Refuse { log, .. } = limiter.check(key, RateClass::Read, next) else {
        panic!("refused");
    };
    assert_eq!(log, Some(100));
    assert_eq!(limiter.counters().refused(RateClass::Read), 101);
    assert_eq!(limiter.counters().refused(RateClass::Write), 0);
}

#[test]
fn the_log_budget_bounds_the_entries_of_a_flood_of_keys() {
    let limiter = limiter(limits(60, 1));
    let now = 6_000 * SECOND;
    let mut written = 0;
    for n in 0..=255_u8 {
        let key = address_key(Some(IpAddr::from([192, 0, 2, n])));
        limiter.check(key, RateClass::Read, now);
        if let Decision::Refuse {
            log: Some(refused), ..
        } = limiter.check(key, RateClass::Read, now)
            && limiter.log_refusal(now, "x", RateClass::Read, refused)
        {
            written += 1;
        }
    }
    assert_eq!(written, LOG_LIMIT);
    let mut budget = lock(&limiter.log);
    assert_eq!(
        budget.take(now + 60 * SECOND),
        Budget::Write {
            suppressed: 256 - LOG_LIMIT
        }
    );
}

#[test]
fn the_source_reports_every_counter() {
    let counters = Arc::new(RateCounters::default());
    let limiter = RateLimiter::new(limits(60, 1), Arc::clone(&counters));
    limiter.check(Key::Unknown, RateClass::Heavy, SECOND);
    limiter.check(Key::Unknown, RateClass::Heavy, SECOND);
    counters.count_throttled();
    let mut source = RateLimitSource::new(counters);
    assert_eq!(source.specs().len(), MEASUREMENTS.len());
    for spec in source.specs() {
        assert!(swr_monitor::is_valid_name(spec.name), "{}", spec.name);
    }
    let readings = source.sample().unwrap();
    let value = |name: &str| {
        readings
            .iter()
            .find(|r| r.name == name)
            .and_then(|r| r.value.clone())
    };
    assert_eq!(value("api.rate_limited.heavy"), Some(Value::Integer(1)));
    assert_eq!(value("api.rate_limited.read"), Some(Value::Integer(0)));
    assert_eq!(value("api.sign_in_throttled"), Some(Value::Integer(1)));
}

#[test]
fn the_decision_never_overflows_at_the_ends_of_the_clock() {
    let limiter = limiter(limits(1, 1));
    assert_eq!(
        limiter.check(Key::Unknown, RateClass::Read, 0),
        Decision::Admit
    );
    assert!(matches!(
        limiter.check(Key::Unknown, RateClass::Read, 0),
        Decision::Refuse {
            retry_after: 60,
            ..
        }
    ));
    // At the end of the clock the arithmetic saturates instead of wrapping.
    assert_eq!(
        limiter.check(Key::Unknown, RateClass::Write, u64::MAX),
        Decision::Admit
    );
    let _ = limiter.check(Key::Unknown, RateClass::Write, u64::MAX);
}

/// The memory per tracked key that `docs/security/rate-limiting.md#bounded-state` documents: the
/// node of the table plus two index slots (the index is reserved at twice the capacity).
#[test]
fn the_memory_per_key_stays_within_the_documented_bound() {
    let node = std::mem::size_of::<((Key, RateClass), Slot, usize, usize)>();
    let index = 2 * (std::mem::size_of::<((Key, RateClass), usize)>() + 1);
    println!("limiter: node {node} B, index {index} B per key");
    assert!(node + index <= 160, "{node} + {index}");
}

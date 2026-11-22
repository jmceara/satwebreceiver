// SPDX-License-Identifier: GPL-3.0-or-later

//! Name resolution off the control path (ADR-034 decision 6).
//!
//! The system resolver blocks for as long as the DNS takes. A literal address is parsed without a
//! thread; a name is looked up on a short-lived thread (`swr-resolve`) that the caller waits for at
//! most the time left of the connect timeout, so a slow DNS never holds a device worker beyond it.
//! A lookup that outlives its wait is abandoned, not stopped: it finishes on its own, and until it
//! does the next resolution of the same source fails at once with `sdr.name_unresolved` without a
//! new thread, so a source never has more than one lookup in flight.

use std::collections::BTreeSet;
use std::io;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::sync::mpsc;
use std::sync::{Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use crate::contract::bare_host;
use crate::error::SdrHalError;

/// A blocking lookup of `host` and `port`; the system resolver unless a test injects another.
pub type LookupFn = fn(&str, u16) -> io::Result<Vec<SocketAddr>>;

/// Sources with a lookup in flight (bounded by the number of sources).
static IN_FLIGHT: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

/// Name resolution of the transport.
#[derive(Clone, Copy, Debug)]
pub struct Resolver {
    lookup: LookupFn,
}

impl Default for Resolver {
    fn default() -> Self {
        Self::SYSTEM
    }
}

/// The system resolver.
fn system_lookup(host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    Ok((host, port).to_socket_addrs()?.collect())
}

/// Removes the source from the in-flight set when the lookup thread ends, even by a panic.
struct InFlight(String);

impl Drop for InFlight {
    fn drop(&mut self) {
        IN_FLIGHT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.0);
    }
}

impl Resolver {
    /// The system resolver.
    pub const SYSTEM: Self = Self {
        lookup: system_lookup,
    };

    /// A resolver with another lookup (tests: a slow or failing DNS).
    #[must_use]
    pub const fn with_lookup(lookup: LookupFn) -> Self {
        Self { lookup }
    }

    /// The addresses of `host`, in the resolver's order.
    ///
    /// # Errors
    ///
    /// `NameUnresolved` when the name has no address, the lookup fails, it does not finish within
    /// `timeout`, or a lookup of the same `key` is still in flight.
    // By reference, as the test support exports it; the lint fires only in a build without it.
    #[allow(clippy::trivially_copy_pass_by_ref)]
    pub fn resolve(
        &self,
        key: &str,
        host: &str,
        port: u16,
        timeout: Duration,
    ) -> Result<Vec<SocketAddr>, SdrHalError> {
        let host = bare_host(host);
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(vec![SocketAddr::new(ip, port)]);
        }
        if host.is_empty() || timeout.is_zero() {
            return Err(SdrHalError::NameUnresolved);
        }
        if !IN_FLIGHT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(key.to_owned())
        {
            return Err(SdrHalError::NameUnresolved);
        }
        let guard = InFlight(key.to_owned());
        let (sender, receiver) = mpsc::sync_channel(1);
        let lookup = self.lookup;
        let name = host.to_owned();
        let spawned = thread::Builder::new()
            .name("swr-resolve".into())
            .spawn(move || {
                let _guard = guard;
                // The receiver may be gone (abandoned lookup): nothing to do then.
                let _ = sender.send(lookup(&name, port));
            });
        if spawned.is_err() {
            // The closure, and with it the guard, was dropped: the key is free again.
            return Err(SdrHalError::NameUnresolved);
        }
        match receiver.recv_timeout(timeout) {
            Ok(Ok(addresses)) if !addresses.is_empty() => Ok(addresses),
            _ => Err(SdrHalError::NameUnresolved),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Instant;

    use super::*;

    #[allow(clippy::unnecessary_wraps)] // the signature of `LookupFn`
    fn unreachable_lookup(_: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
        unreachable!("a literal address needs no lookup")
    }

    #[allow(clippy::unnecessary_wraps)] // the signature of `LookupFn`
    fn empty_lookup(_: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
        Ok(Vec::new())
    }

    #[allow(clippy::unnecessary_wraps)] // the signature of `LookupFn`
    fn failing_lookup(_: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
        Err(io::Error::new(io::ErrorKind::NotFound, "no such host"))
    }

    #[allow(clippy::unnecessary_wraps)] // the signature of `LookupFn`
    fn found_lookup(_: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        Ok(vec![SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port)])
    }

    #[test]
    fn literal_addresses_are_parsed_without_a_lookup() {
        let resolver = Resolver::with_lookup(unreachable_lookup);
        let second = Duration::from_secs(1);
        assert_eq!(
            resolver.resolve("lit-a", "127.0.0.1", 9, second),
            Ok(vec![SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 9)])
        );
        for host in ["::1", "[::1]"] {
            assert_eq!(
                resolver.resolve("lit-b", host, 9, second),
                Ok(vec![SocketAddr::new(Ipv6Addr::LOCALHOST.into(), 9)])
            );
        }
    }

    #[test]
    fn a_name_without_addresses_is_unresolved() {
        let second = Duration::from_secs(1);
        for lookup in [empty_lookup as LookupFn, failing_lookup] {
            assert_eq!(
                Resolver::with_lookup(lookup).resolve("none", "nowhere.test", 1, second),
                Err(SdrHalError::NameUnresolved)
            );
        }
        assert_eq!(
            Resolver::with_lookup(found_lookup).resolve("found", "", 1, second),
            Err(SdrHalError::NameUnresolved),
            "an empty name"
        );
        let started = Instant::now();
        assert_eq!(
            Resolver::with_lookup(found_lookup).resolve("found", "pi.test", 7, second),
            Ok(vec![SocketAddr::new(Ipv4Addr::LOCALHOST.into(), 7)])
        );
        assert!(started.elapsed() < second);
    }

    static SLOW_CALLS: AtomicUsize = AtomicUsize::new(0);

    /// A DNS that answers after 600 ms.
    #[allow(clippy::unnecessary_wraps)] // the signature of `LookupFn`
    fn slow_lookup(_: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        SLOW_CALLS.fetch_add(1, Ordering::SeqCst);
        thread::sleep(Duration::from_millis(600));
        Ok(vec![SocketAddr::new(Ipv4Addr::LOCALHOST.into(), port)])
    }

    #[test]
    fn a_slow_lookup_is_bounded_and_never_doubled() {
        let resolver = Resolver::with_lookup(slow_lookup);
        let limit = Duration::from_millis(100);
        let started = Instant::now();
        assert_eq!(
            resolver.resolve("slow", "slow.test", 1, limit),
            Err(SdrHalError::NameUnresolved)
        );
        assert!(
            started.elapsed() < limit + Duration::from_millis(400),
            "{:?}",
            started.elapsed()
        );
        // The abandoned lookup is still running: the next attempt fails at once, without a thread.
        let again = Instant::now();
        assert_eq!(
            resolver.resolve("slow", "slow.test", 1, Duration::from_secs(5)),
            Err(SdrHalError::NameUnresolved)
        );
        assert!(again.elapsed() < Duration::from_millis(100));
        assert_eq!(SLOW_CALLS.load(Ordering::SeqCst), 1);
        // Another source is not held by it.
        assert!(
            resolver
                .resolve("other", "slow.test", 1, Duration::from_secs(5))
                .is_ok()
        );
        // Once the abandoned lookup ends, the source resolves again.
        let deadline = Instant::now() + Duration::from_secs(10);
        while IN_FLIGHT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .contains("slow")
        {
            assert!(
                Instant::now() < deadline,
                "the abandoned lookup never ended"
            );
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            resolver
                .resolve("slow", "slow.test", 1, Duration::from_secs(5))
                .is_ok()
        );
    }
}

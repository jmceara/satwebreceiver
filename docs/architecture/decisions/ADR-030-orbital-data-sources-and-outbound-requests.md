# ADR-030 — Orbital data: sources, outbound requests and propagation

- **Status:** Accepted within task 110 (the task names an evaluated, pinned library and a network fetch that is off
  unless the operator enables it). The owner is asked to review the TLS dependency (decision 4) in the task report.
- **Date:** 2026-11-19
- **Related:** task 110, task 109 (NORAD numbers), tasks 111, 112, 208 (consumers),
  [ADR-006](ADR-006-persistence.md) and [ADR-024](ADR-024-database-backends.md) (persistence),
  [ADR-013](ADR-013-runtime-agnostic-core.md), [network-security.md](../../security/network-security.md),
  [baseline.md](../../security/baseline.md).

## Context

Pointing an antenna at a non-geostationary satellite, and checking how far a geostationary one has drifted from its
nominal longitude, need orbital elements (TLE or OMM) that are recent. The product is local-first: until now it has
made no outbound connection and has no HTTP client or TLS library. The default public source (CelesTrak) is HTTPS
only. The elements must be parsed, checked, kept with their age and propagated with SGP4/SDP4 against the official
verification vectors.

## Decision

1. **Sources are configuration, and the fetch is off.** `antenna.orbitalData` holds the sources (id, name, URL,
   format `tle` or `omm-json`), the refresh interval (1 to 168 hours, default 24), the age after which elements are
   flagged (1 to 365 days, default 7) and `enabled` (default **false**). With it off the station makes no request;
   the operator can still upload a file. When `sources` is absent the documented default is offered: CelesTrak, one
   request per satellite, `https://celestrak.org/NORAD/elements/gp.php?CATNR={noradId}&FORMAT=json`. A URL is `http`
   or `https`, has no credentials and no braces other than the `{noradId}` placeholder.
2. **A request can only go to a configured address.** The API builds every URL from a configured source and the
   catalog numbers of the tracked satellites; no request body or query of the API carries a URL. At most 40 requests
   per refresh, a pause between them, a 20 s deadline, a 2 MiB body limit, at most three redirects, no cookies, no
   credentials, no proxy read from the environment, a fixed `User-Agent` (`SatWebReceiver`). Nothing about the
   station (location, name) is ever sent. Only satellites the station knows (a built-in profile or an operator
   satellite with a NORAD number) are stored; the rest of an answer is counted as ignored.
3. **Layering.** `swr-satellite::orbit` is pure (parsing, validation, age, propagation, the `Fetcher` contract and the
   URL expansion): no file, database or network. `swr-storage::orbital` keeps the latest set per satellite in
   SQLite (migration 15, table `orbital_elements`: NORAD number, name, epoch, format, original text, source, fetch
   time), because the elements are small, bounded to 64 satellites and part of the records of what the station
   used; a newer epoch replaces, the same epoch refreshes the source and fetch time, an older epoch never replaces.
   `swr-api::orbital` holds the resources and the refresh. The HTTP client and the scheduled refresh are the
   composition root's (`app`), injected into the API, so the only outbound HTTP of the application lives in one file.
4. **Dependencies (pinned).** `sgp4` 2.4.0 (MIT, pure Rust, a port of the reference implementation; adds `chrono`).
   `ureq` 3.5.2 (MIT OR Apache-2.0) with its `rustls` feature: rustls 0.23.46 with the `ring` provider and the
   compiled-in Mozilla roots (`webpki-roots`, CDLA-Permissive-2.0, added to the license allow list of `deny.toml`),
   no gzip, no cookies. `ring` is the provider ADR-024 already evaluated for the server database drivers. The check
   of certificates does not depend on the operating system store.
5. **Propagation mode.** The `sgp4` crate's AFSPC compatibility mode: the WGS72 constants and sidereal expression the
   element sets are fitted with. Verified against the official vectors of "Revisiting Spacetrack Report #3" (near
   earth, geostationary, Molniya) to 1e-6 km and 1e-9 km/s. The result is TEME; the ECEF position turns it by the
   Greenwich mean sidereal time (UTC taken as UT1, no polar motion).
6. **OMM XML is not read.** It carries the same fields as the JSON form, which the default source serves; an XML
   parser would be a new dependency for no data that cannot be had otherwise.
7. **Age is the age of the epoch,** not of the fetch, and is returned with every set of elements and every position.

## Consequences

- The binary grows by the TLS stack (rustls, ring, webpki-roots); the build gains `ring` (C and assembly, built by the
  `cc` crate) on the three targets. Windows x86_64 builds and runs the tests here; Linux x86_64, Linux ARM64 and
  Raspberry Pi are not built by this task.
- The unit tests use local plain-HTTP servers; one real HTTPS request to CelesTrak was made once (2026-11-19, owner's
  go-ahead) through an ignored test and passed on Windows x86_64. The certificate check is the library's.
- Later tasks 111, 112 and 208 read `OrbitalElements` and `Propagator`; they do not fetch.
- The scheduled refresh is a low-priority thread that never touches reception; a failed refresh is logged and
  retried after at most an hour.

## Alternatives considered

- **Plain HTTP only, no TLS dependency:** rejected, the default source is HTTPS only and a mirror on the LAN is the
  exception.
- **Hand-written HTTPS over `rustls`:** more code and more risk than `ureq`, which is small and maintained.
- **`reqwest`:** pulls an asynchronous client stack and `hyper`; the refresh is one blocking `GET` on a low-priority
  thread.
- **The operating system TLS (`native-tls`):** a different library and root store per platform, and OpenSSL on Linux
  ARM64 is a build and packaging burden.
- **A data file instead of SQLite:** the project has the database for exactly this kind of record, with backup and
  export; a second persistence format would not.
- **Porting SGP4 by hand:** a second implementation to verify; the `sgp4` crate passes the official vectors.

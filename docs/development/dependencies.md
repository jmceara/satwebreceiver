# Dependencies

Pinned toolchain and libraries of the project, with the evaluation required by
[standards.md](standards.md#dependencies). Decision basis: [ADR-004](../architecture/decisions/ADR-004-technology-stack.md).
License inventory: [../compliance/licensing.md](../compliance/licensing.md).

Versions, licenses and minimum Rust versions were read from crates.io and the npm registry on
**2026-11-10**. A dependency enters a manifest only in the task that first uses it, at the version
below; a version change happens in a dedicated task that updates this page.

## Toolchain

| Tool | Version | Note |
|---|---|---|
| Rust | stable channel; **MSRV 1.95** (`rust-version = "1.95"`) | Edition 2024. MSRV set by `sysinfo` 0.40. Verified with 1.99.1 and 1.95; 1.94 rejected by Cargo |
| MSVC (Windows) | Visual Studio 2022 Build Tools 17.14, C++ workload | Needed for the `x86_64-pc-windows-msvc` target and for bundled C code |
| Node.js | **24 LTS** (`engines.node >= 24.15`) | Build time only. Verified with 24.19.0. `jsdom` 31 requires `^24.15.0` |
| npm | 11 (bundled with Node.js 24) | `package-lock.json` committed |

## Backend (Phases 1–3)

Rows marked "later phase" are pinned now and added by the task named.

| Crate | Version | License | Purpose | Features |
|---|---|---|---|---|
| `tokio` | 1.54.1 | MIT | Async runtime for I/O and API ([threading](../architecture/threading.md)) | `rt-multi-thread`, `macros`, `net`, `signal`, `time`, `sync` (workspace); `fs` when first used; `io-util` in `swr-api` tests |
| `axum` | 0.8.9 | MIT | HTTP server (task 024); WebSocket (task 025) | `http1`, `matched-path` (task 117: the authorization layer looks up the matched route; no new crate), `tokio`, `ws` (default features off). `ws` adds `tokio-tungstenite` 0.29.0 and `tungstenite` 0.29.0 (MIT), `sha1` 0.10.7 and `base64` 0.22.1 (MIT OR Apache-2.0), `rand` 0.9.5, `data-encoding` 2.11.1 and small RustCrypto/support crates; 23 crates in all, every license permissive (`cargo deny check` passes) |
| `hyper` | 1.12.0 | MIT | HTTP/1 connection loop of `swr-api` with a header-read timeout (task 343); the version `axum` already uses, direct dependency of `swr-api` only | `http1`, `server` (default features off) |
| `hyper-util` | 0.1.21 | MIT | `TokioIo` and `TokioTimer` adapters for that loop (task 343); already in the graph through `axum` | `tokio`, `service` (default features off) |
| `tokio-tungstenite` | 0.29.0 | MIT | WebSocket **test client** of `swr-api` (dev-dependency only; the same version axum's `ws` feature already brings) | `handshake` (default features off) |
| `futures-util` | 0.3.34 | MIT OR Apache-2.0 | `SinkExt` and `StreamExt` for the test client (dev-dependency only; already in the graph through axum) | `std`, `sink` |
| `libfuzzer-sys` | 0.4.13 | MIT OR Apache-2.0 OR NCSA | libFuzzer wrapper of the fuzz targets in `fuzz/` (task 025). Only in the `fuzz/` project, which is outside the workspace and built by `cargo fuzz` on the nightly toolchain; it never reaches a released binary | default |
| `tower` | 0.5.3 | MIT | `ServiceExt::oneshot` to drive the router in the `swr-api` contract tests and, since task 343, to call it per request in the connection loop | `util` |
| `tower-http` | 0.7.1 | MIT | **Not adopted by task 024**: the request identifier, duration limit, header checks and security headers are 200 lines of middleware in `swr-api` and the body limit is axum's `DefaultBodyLimit`; the crate stays recorded for a later need (for example compression) | — |
| `serde` | 1.0.229 | MIT OR Apache-2.0 | Serialization of the API bodies (`swr-api`), of the configuration document (`swr-config`) and of the product catalog (`swr-image`, task 218) | `derive` |
| `serde_json` | 1.0.154 | MIT OR Apache-2.0 | JSON configuration and API | — |
| `tracing` | 0.1.44 | MIT | Structured logs and diagnostics | — |
| `tracing-subscriber` | 0.3.23 | MIT | Log formatting and filtering | `env-filter`, `fmt`, `json`, `time` |
| `tracing-appender` | 0.2.5 | MIT | Log writer thread with bounded lossy queue; file rotation | — |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | Typed error enums | — |
| `rusqlite` | 0.41.1 | MIT | SQLite backend of the database store in `swr-storage` (task 154, [ADR-024](../architecture/decisions/ADR-024-database-backends.md)); the only crate that links it ([database_boundary test](../modules/app.md#tests)) | `bundled` (SQLite 3.54.1 through `libsqlite3-sys` 0.39.1), `hooks` (task 378: the progress handler that cancels a text search statement past its time limit; no new crate, it only enables the engine call in the bindings already built), default features |
| `sysinfo` | 0.40.1 | MIT | Platform identification in `swr-core` (task 024: OS name and version, hardware model on Windows and macOS); CPU, memory, disk and temperature in the monitor (tasks 031–033) | `system` only (default features off). Task 032 uses CPU, memory and process figures from it (no new feature); task 033 adds the `disk` feature for the volume statistics (it adds no crate to the graph on the checked platforms: Cargo.lock is unchanged, `cargo tree` identical before and after, checked 2026-11-11); temperatures are read from `/sys` directly and are `unavailable` on Windows |
| `rust-embed` | 8.13.0 | MIT | Frontend files embedded in the binary (task 024) | `mime-guess` (content types), `debug-embed` (same behavior in `dev` and `release`). The `interpolate-folder-path` feature is **not** used: it pulls `shellexpand`, `dirs` and `option-ext` (MPL-2.0, not in the accepted list); `swr-api/build.rs` instead writes the embedding declaration with the absolute folder path |
| `async-channel` | 2.5.0 | Apache-2.0 OR MIT | Runtime-agnostic bounded queues and event bus base ([ADR-013](../architecture/decisions/ADR-013-runtime-agnostic-core.md)); also a direct dependency of `swr-pipeline` for the answer of a pipeline command, awaited on the Tokio runtime or waited for on a thread (task 070; same version, no new crate) | default |
| `windows-service` | 0.8.1 | MIT OR Apache-2.0 | The station as a Windows service (`app`, Windows only, task 140): the dispatcher, the control handler and the status, which are unsafe calls with strict rules. Maintained by Mullvad (release of 2026-05-08), over the `windows-sys` already in the graph; brings only `widestring` (MIT OR Apache-2.0). Calling `windows-sys` directly was rejected: the same unsafe code would be ours | default |
| `libc` | 0.2.191 | MIT OR Apache-2.0 | Linux only, `swr-core` thread priority and affinity (task 060); already in the graph | default |
| `windows-sys` | 0.61.2 | MIT OR Apache-2.0 | Windows only, `swr-core` thread priority and affinity (task 060); already in the graph | `Win32_System_Threading` |
| `concurrent-queue` | 2.5.0 | Apache-2.0 OR MIT | Lock-free bounded ring of the sample-path queues of `swr-core` (task 058); already in the graph through `async-channel`, now a direct dependency at the same version | `std` (default features off; no `loom`, no `portable-atomic`) |
| `time` | 0.3.55 | MIT OR Apache-2.0 | RFC 3339 timestamps, durations | `formatting`, `parsing`, `macros`, `serde` |
| `tempfile` | 3.27.0 | MIT OR Apache-2.0 | Tests only (`dev-dependencies`) | — |
| `argon2` | 0.6.0 | MIT OR Apache-2.0 | Argon2id password hashing in `swr-auth` (task 116), PHC string format | default (`alloc`, `getrandom`, `password-hash`). Adds `password-hash` 0.6.1, `phc` 0.6.1, `blake2` 0.11.0, `base64ct` 1.8.3, `ctutils` 0.4.8 and `cmov` 0.5.4 (all MIT OR Apache-2.0); `getrandom` 0.4.3, `digest` and `cpufeatures` were already in the graph |
| `getrandom` | 0.4.3 | MIT OR Apache-2.0 | Operating system random source of the session tokens in `swr-auth` (task 116); already in the graph through `argon2` (salts) and `tempfile`, now a direct dependency at the same version | none (default features off: no `std`, no `sys_rng`) |
| `sha2` | 0.11.1 | MIT OR Apache-2.0 | SHA-512 of IQ recordings (`core:sha512`, task 064) in `swr-dsp`; already in the graph at this version, now a direct dependency | default features off |
| `rustfft` | 6.4.1 | MIT OR Apache-2.0 | FFT engine of `swr-dsp` (task 047) | `avx`, `sse`, `neon` (the default set, listed explicitly; `wasm_simd` not used). Adds `num-complex` 0.4.6, `num-integer` 0.1.47, `num-traits` 0.2.19, `primal-check` 0.3.4, `strength_reduce` 0.2.4 and `transpose` 0.2.3, all MIT OR Apache-2.0 |
| `proptest` | 1.12.0 | MIT OR Apache-2.0 | Property tests (dev-dependency only; first used by task 047 in `swr-dsp`) | `std` only (default features off: no `fork`/`timeout`, so no `rusty-fork` and no `tempfile` from it). Adds `rand` 0.10.3, `rand_core` 0.10.1, `rand_xorshift` 0.5.0, `chacha20` 0.10.2, `regex-syntax` 0.8.11 and `unarray` 0.1.4, all MIT OR Apache-2.0 |
| `miniz_oxide` | 0.9.1 | MIT OR Zlib OR Apache-2.0 | Raw DEFLATE of the EMWIN ZIP members in `swr-plugin-goes-hrit` (task 084); the ZIP structure, limits and CRC-32 are the project's own code. Also the zlib stream of the PNG images of task 085 (`deflate::core`), whose PNG writer is the project's own code (moved to `swr-plugin` by task 302 and shared by the protocol plugins); and the zlib stream of the gallery thumbnails in `swr-image` (task 089), whose PNG decoder and encoder are the project's own code (no image library was added); and the DEFLATE entry of the World Magnetic Model archive in `swr-satellite` (ADR-033), whose zip reading is the project's own code; and the entries of the backup archive in `swr-storage` (task 030, streaming `deflate::core` and `inflate::stream` under the declared length), whose container is the project's own code | `with-alloc` (the default set, listed explicitly). Adds `adler2` 2.0.1 (0BSD OR MIT OR Apache-2.0) |
| `jpeg-encoder` | 0.7.1 | (MIT OR Apache-2.0) AND IJG | JPEG of the image renditions in `swr-image` (task 219): previews and zoom tiles, one-component baseline | `std` only (default features off; the `simd` feature, the only one with `unsafe` code, is not used). No dependency |
| `image-webp` | 0.2.4 | MIT OR Apache-2.0 | Lossless WebP of the storage compaction in `swr-image` (task 223): encoding of an image original again and the decoding that verifies it, and the reading of a compacted original by the renditions | None (the crate has no features besides a benchmark one). Adds `byteorder-lite` 0.1.0 (Unlicense OR MIT) and `quick-error` 2.0.1 (MIT/Apache-2.0) |
| `gif` | 0.14.2 | MIT OR Apache-2.0 | Animated GIF of the animation export in `swr-image-proc` (task 222): the encoder only (the global palette, the frames, the loop extension); the decoder is used by the tests | `std` only (default features off: `color_quant`, the NeuQuant quantizer, is not used: the palettes are the project's own, `animation/palette.rs`). Adds `weezl` 0.1.12 (MIT OR Apache-2.0), the LZW coder |
| `zune-jpeg` | 0.5.15 | MIT OR Apache-2.0 OR Zlib | JPEG decoding of the previews that the animation export reads back, in `swr-image` (task 222): the decoder paired with the `jpeg-encoder` that writes them; and of the land tints of USRG GeoColor, in `swr-image-proc` (task 381) | `std` only (default features off: the `x86` and `neon` features, the only ones with platform intrinsics, are not used, so only scalar code is built). Adds `zune-core` 0.5.3 (same license) |
| `ab_glyph` | 0.2.33 | Apache-2.0 | Outlines and advances of the shipped fonts for the watermark in `swr-image-proc` (task 394) | `std` only (default features off). Adds `ab_glyph_rasterizer` 0.1.10 and `owned_ttf_parser` 0.25.3 (Apache-2.0) and `ttf-parser` 0.25.1 (MIT OR Apache-2.0) |
| `sgp4` | 2.4.0 | MIT | TLE and OMM (JSON) parsing and SGP4/SDP4 propagation in `swr-satellite::orbit` (task 110): a port of the reference implementation, used in its AFSPC compatibility mode and checked against the official verification vectors | `std` and `serde` (default features off, `alloc` implied). Adds `chrono` 0.4.45 (MIT OR Apache-2.0) and `num-traits` 0.2.19 (already in the graph) |
| `ureq` | 3.5.2 | MIT OR Apache-2.0 | The HTTPS client of the orbital data refresh and of the alert webhook (task 318), in `app` only (task 110, [ADR-030](../architecture/decisions/ADR-030-orbital-data-sources-and-outbound-requests.md)): one blocking `GET` per call on a low-priority thread, with a deadline, a body limit and at most three redirects | `rustls` (default features off, so no gzip): rustls 0.23.46 with the `ring` 0.17.14 provider (Apache-2.0 AND ISC) and the compiled-in Mozilla roots `webpki-roots` 1.0.12 (CDLA-Permissive-2.0). Adds `ureq-proto` 0.7.1, `rustls-pki-types` 1.16.0, `rustls-webpki` 0.103.17 (ISC), `untrusted` 0.9.0 (ISC), `subtle` 2.6.1 (BSD-3-Clause), `zeroize` 1.9.2, `base64` 0.23.1, `getrandom` 0.2.17, `utf8-zero` 0.8.1 and the `windows-sys` 0.52.0 target crates (all MIT or Apache-2.0) |
| `rustls`, `webpki-roots`, `base64` | 0.23.46, 1.0.12, 0.23.1 | Apache-2.0 OR ISC OR MIT; CDLA-Permissive-2.0; MIT OR Apache-2.0 | TLS, root certificates and base64 of the SMTP client of the alerts (`app`, `src/smtp.rs`, task 319); the versions `ureq` already links, now direct dependencies | `rustls`: `ring`, `std`, `tls12`; `base64`: `alloc` (default features off). No new crate in `Cargo.lock` |
| `tokio-rustls` | 0.26.6 | MIT OR Apache-2.0 | The asynchronous TLS acceptor of the native HTTPS of `swr-api` (task 124, [network-security](../security/network-security.md#native-https)): the handshake of each connection on the Tokio runtime, with the server configuration of `rustls` | `ring`, `tls12` (default features off: no `aws_lc_rs`, so no `aws-lc-sys` and no C++ toolchain, no `logging`). Adds only itself: `rustls` 0.23.46, `rustls-pki-types`, `rustls-webpki`, `ring`, `untrusted`, `subtle` and `zeroize` are the crates `ureq` already brought; `swr-api` now links them too |
| `rcgen` | 0.14.10 | MIT OR Apache-2.0 | The local certificate authority and the server certificate the station generates for `network.https` `generated` (`swr-api`, task 124): X.509 DER and PEM with ECDSA P-256 through `ring`; the project writes no ASN.1 | `crypto`, `pem`, `ring` (the crate's defaults, listed explicitly; no `x509-parser`, no `aws_lc_rs`). Adds `pem` 4.0.0 (MIT), `yasna` 0.6.0 (MIT OR Apache-2.0) and `getrandom` 0.2.17 (already in the graph); `Cargo.lock` also records `x509-parser` 0.18.1, `asn1-rs`, `der-parser`, `oid-registry`, `nom` and a few small crates (all MIT or Apache-2.0) that the optional `x509-parser` feature would use: they are **not built** (`cargo tree` shows none) |

### Evaluation

All crates above: maintained by established organizations or long-standing maintainers (Tokio, Serde,
RustCrypto, smol-rs, time-rs, rusqlite), stable 1.x or widely adopted 0.x lines, a release within the
last 12 months, and pure Rust except `rusqlite` (bundled C SQLite). The resolved graph of the
verification build has 160 crates, all under permissive licenses compatible with GPL-3.0-or-later
(MIT, Apache-2.0, Unlicense, Zlib, BSD-2/3-Clause, BSL-1.0, Unicode-3.0). Specific notes:

- `async-channel` over `flume` and `crossbeam-channel`: it offers blocking (`send_blocking`,
  `recv_blocking`) and asynchronous sides on the same bounded channel without a runtime, plus
  `force_send` (drop the oldest message), which the event bus needs. `crossbeam-channel` has no
  asynchronous side; `flume` has fewer maintainers and less recent activity. Lossy per-subscriber
  queues and the sample-block pool are written in `swr-core` on top of it or of the standard library.
- `time` over `chrono` and `jiff`: it is already the timer backend of `tracing-subscriber` and has
  `rusqlite` integration, so one date library serves logs, API and storage.
- `rusqlite` with `bundled`: one SQLite version on every platform, no system library required.
  Cost: a C compiler for each target (MSVC on Windows, GCC for Linux targets).
- `sysinfo` 0.40 constructors return `Result`; temperature sensors may be absent on some hardware,
  which the monitoring module shows as `Unsupported`.
- `argon2` 0.6 is the RustCrypto implementation of Argon2id; its API moved the salt into the hasher
  (`hash_password(password)`).
- Not adopted for Phases 1–3: `anyhow` (typed errors are enough), `clap` and `uuid` (no need identified
  in the module contracts; added by the task that needs them, after evaluation).

Task 154 notes (database store, evaluation of `standards.md#dependencies`, read on crates.io 2026-11-15):
`rusqlite` 0.41.1 enters `swr-storage` at the version pinned above (0.43.0 exists; an update is a dedicated
task). It adds `libsqlite3-sys` 0.39.1 (MIT, the bundled C SQLite built with `cc` 1.11.2), `hashlink` 0.12.2 and
`hashbrown` 0.17.1 (MIT OR Apache-2.0, the statement cache), `foldhash` 0.2.0 (Zlib), `fallible-iterator` 0.3.0
and `fallible-streaming-iterator` 0.1.9 (MIT/Apache-2.0), and build-time `pkg-config` 0.3.34, `vcpkg` 0.2.15,
`shlex` 2.0.1 and `find-msvc-tools` 0.1.15 (MIT OR Apache-2.0); `sqlite-wasm-rs` 0.6.3 and `rsqlite-vfs` 0.2.0
(MIT) are listed in `Cargo.lock` for the wasm target only and are never built here. Every license is in the
accepted list; `cargo deny` is not installed on the verification host, so the check runs in CI. `swr-storage`
also uses `async-channel`, `sha2` (migration checksums) and `serde_json` (export format), already in the graph;
`tokio` (`rt`) is a dev-dependency of its tests. Bundled SQLite verified on Windows x86_64; the Linux targets
build it in CI (the cross C compiler is still missing on the verification host).

Server drivers, evaluated for tasks 235 and 236 and **not added** here ([ADR-024](../architecture/decisions/ADR-024-database-backends.md)):
`postgres` 0.19.14 (MIT OR Apache-2.0, sfackler, released 2026-06-12, synchronous wrapper over
`tokio-postgres` 0.7.18 with a private current-thread runtime) with `tokio-postgres-rustls` 0.14.0 (MIT,
2026-05-21; `postgres_rustls` 0.1.6 needs Rust 1.97, above the MSRV), and `mysql` 28.0.4 (MIT/Apache-2.0,
blackbeam, 2026-10-16, pure Rust with `minimal-rust` and `rustls-tls-ring`; MariaDB speaks its protocol), all
three with rustls and the `ring` provider. Measured on Windows x86_64 with the release profile of the workspace
(a scratch binary that opens each engine, 2026-11-15): `rusqlite` alone 1.83 MB, 10 crates, 34 s clean build;
with both server drivers 6.34 MB, 194 crates (`mysql` 122, `postgres` 69, `tokio-postgres-rustls` 90, much of it
shared, Tokio included), 87 s. Rejected: `sqlx` (asynchronous queries on the runtime, compile-time checks need a
database), `diesel` (MySQL needs the C client library), `sea-orm` (built on `sqlx`, an ORM).

Task 116 notes (authentication, evaluation of `standards.md#dependencies`, read on crates.io and in the crate source
2026-11-20): `argon2` 0.6.0 was decided by task 003 and `authentication.md`; it is the RustCrypto implementation
(maintained organization, `#![no_std]` with lints on casts and panics, a release within the last 12 months,
pure Rust), used through its `PasswordHasher`/`PasswordVerifier` traits only: the project writes no cryptography. Its
default features are kept: `password-hash` (the PHC string with algorithm, version, parameters and salt) and `getrandom`
(16-byte salts from the operating system). The `parallel` (rayon) and `zeroize` features are not used: one lane per hash,
and a password buffer is overwritten by the project's own `Password` type on drop. The session tokens take 32 bytes from
`getrandom` 0.4.3 directly (`getrandom::fill`), the same version `argon2` already brings, with no feature, rather than
adding `rand`. SHA-256 of the tokens uses `sha2`, already a workspace dependency. Six crates are new to the graph (listed
in the table), all MIT OR Apache-2.0, a license already accepted, so `deny.toml` is unchanged. Hash time measured with
the release profile on the verification host (Intel Core i7-7700K, Windows 11): 21.6 ms per hash or verification with
the parameters of `authentication.md`; 357 ms with the `dev` profile (no optimization). Measured on real hardware the same day: 195 ms on a
Raspberry Pi 3 Model B+ and 90 ms on a Raspberry Pi 4 ([authentication](../security/authentication.md#implementation-state)).

Task 124 notes (native HTTPS and generated certificates, evaluation of `standards.md#dependencies`, read on crates.io and
in the crate source 2026-11-20): `tokio-rustls` 0.26.6 (rustls organization, MIT OR Apache-2.0, a release within the last 12
months, `rust-version` 1.71) is the standard asynchronous acceptor over `rustls`, which the project already uses
(`ureq`, task 110); one TLS library for both directions, no system OpenSSL and no `native-tls`, so Linux ARM64, Linux
x86_64 and Windows x86_64 build the same code. The provider is `ring` 0.17.14, the one already compiled for `ureq`
(`aws-lc-rs` was rejected: it needs `aws-lc-sys`, a C++ toolchain and `cmake` on the Pi targets), so no new C code is built;
`tls12` is kept because Android 9 and older and iOS 12 browsers may not offer TLS 1.3. The TLS settings are the
library's defaults (suites with forward secrecy, TLS 1.2 and 1.3 only). Certificate and key files are read with the PEM
parser of `rustls-pki-types` (no `rustls-pemfile`, archived upstream). `rcgen` 0.14.10 (rustls organization, MIT OR
Apache-2.0, `rust-version` 1.88 is below the MSRV 1.95) generates ECDSA P-256 certificates through `ring`; the
alternative, hand-writing DER, is cryptographic code the project does not write. A certificate that was already issued
is not parsed again (its names and expiry are kept in `state.json`), which is why `x509-parser` is not enabled. The
SHA-256 fingerprint uses `sha2`, already a direct dependency of other crates. Licenses are all in the accepted list
(`deny.toml` unchanged); `cargo deny` is not installed on the verification host, so the check runs in CI. Built and
tested on Windows x86_64 only; the Linux targets build `ring` in CI exactly as they do for `ureq` (pending there).

Task 084 notes (evaluation of `standards.md#dependencies`, read on crates.io and in the crate source
2026-11-13): `miniz_oxide` 0.9.1 — MIT OR Zlib OR Apache-2.0; released 2026-03-13; maintained since 2017
(Frommi/miniz_oxide), the DEFLATE implementation under `flate2` and `png` and in the Rust standard library's
dependency graph, over 1.1 billion downloads; `#![forbid(unsafe_code)]`, pure Rust, so the three targets build
the same code; no advisory in `cargo deny`. Used through `inflate::decompress_to_vec_with_limit`, which never grows
its output past the given limit (the entry's declared size, itself checked against the EMWIN limits first), so
memory and time stay bounded on hostile archives. Not adopted: the `zip` crate (a large graph, with encryption and
many compression formats EMWIN does not use; the archive reader EMWIN needs is a few hundred lines with explicit
limits) and `flate2` (a wrapper over the same backend). The C zlib of Goestools is avoided as decided by task 075.
`cargo deny check` passes (2026-11-13).

Task 219 notes (JPEG encoding of the renditions, evaluation of `standards.md#dependencies`, read on crates.io and in
the crate source 2026-11-15): `jpeg-encoder` 0.7.1. 1. License `(MIT OR Apache-2.0) AND IJG`: the IJG part covers what
the crate takes from the Independent JPEG Group's library; it is a permissive license, listed by the FSF as a free
license compatible with the GPL, and it asks that the documentation of a binary distribution state that the software is
based in part on the work of the Independent JPEG Group (done in `THIRD-PARTY-NOTICES.md`). `IJG` was added to the
accepted licenses ([licensing.md](../compliance/licensing.md#accepted-licenses)) and to `deny.toml`. 2. Maintenance:
created 2021-04-29, releases 0.6.1 (2025-03-23), 0.7.0 (2026-01-20) and 0.7.1 (2026-07-27), one maintainer
(vstroebel/jpeg-encoder). 3. Maturity: a 0.x line with about 10 million downloads. 4. No advisory known to this
evaluation; `cargo deny` is not installed on the development host, so the license and advisory check of this crate runs
in CI first. 5. Performance: a 2048 x 2048 preview is reduced and encoded in about 0.1 s and the 171 tiles of a full
disk are encoded and written in about 0.65 s on the development host (measurement of
[swr-image.md](../modules/swr-image.md#renditions)); the encoder holds its output and a few blocks, not a copy of the
image. 6. Pure Rust without dependencies, `#![forbid(unsafe_code)]` unless the `simd` feature (AVX2, x86 only) is
enabled, which it is not: the three targets build the same code; minimum Rust 1.87. Not adopted: the `image` crate
(many codecs and a large graph for one encoder) and `mozjpeg` (a C library). `Cargo.lock` gains one package.

Task 223 notes (lossless WebP of the compaction, evaluation of `standards.md#dependencies`, read on crates.io and in the
crate source 2026-11-17): `image-webp` 0.2.4. 1. License `MIT OR Apache-2.0`, in the accepted list; its two
dependencies are `Unlicense OR MIT` and `MIT/Apache-2.0`. 2. Maintenance: the crate of the `image-rs` organization (the
`image` and `png` crates), created 2024-02, eight releases, the last (0.2.4) on 2025-08-27; this task uses nothing that
changed after 0.2.1. 3. Maturity: a 0.2 line with about 112 million downloads, the WebP backend of the `image` crate.
4. No advisory known to this evaluation; `cargo deny` is not installed on the development host, so the license and
advisory check runs in CI first. 5. Performance and memory: lossless encoding without a match search (LZ77) and with a
simple predictor choice; a 5424 x 5424 image is encoded and verified in about 1 s and decoded in 0.35 s on the development
host, with a peak of 246 MiB for the process (measurement of
[swr-image.md](../modules/swr-image.md#lossless-compaction)); the compaction refuses images over 36 Mpx so the memory is
bounded. 6. `#![forbid(unsafe_code)]` in the crate and in `byteorder-lite`, pure Rust, no platform code: the three
targets build the same code (only Windows x86_64 was run in this task). Not adopted: the `webp` crate (a binding to the C
`libwebp`: a C toolchain and a native library on three targets, and it would encode lossy too) and the whole `image` crate
(many codecs and a large graph for one format). `Cargo.lock` gains three packages.

Task 222 notes (animated GIF and JPEG decoding for the animation export, evaluation of `standards.md#dependencies`, read on
crates.io and in the crate sources 2026-11-19): `gif` 0.14.2 and `zune-jpeg` 0.5.15. **`gif`:** 1. License `MIT OR
Apache-2.0`, in the accepted list; its only dependency, `weezl`, has the same. 2. Maintenance: the crate of the `image-rs`
organization (the `image` crate's GIF codec), release 0.14.2 the latest of the 0.14 line, about 100 million downloads.
3. No advisory known to this evaluation; `cargo deny` is not installed on the development host, so the license and
advisory check runs in CI first. 4. Memory: it writes each frame through an LZW coder with a bounded buffer; the animation
holds one frame and one held-back frame in memory, not the file. 5. Platform: `#![forbid(unsafe_code)]`-style pure Rust
with no platform code; the three targets build the same code (only Windows x86_64 was run in this task). Not adopted: a
GIF writer of the project's own (the LZW coder is small but its edge cases are not worth owning) and `color_quant`
(NeuQuant takes seconds on a 768-pixel frame and its palette depends on the order of the pixels, so it flickers between
frames; the palette of a colour animation is a median cut over a histogram, deterministic and global). **`zune-jpeg`:**
1. License `MIT OR Apache-2.0 OR Zlib`, all in the accepted list. 2. The previews are JPEG files that `jpeg-encoder` writes
(task 219) and no decoder was in the project; the export needs a frame from a preview of 2 048 pixels (milliseconds) instead
of decoding a full original (a 5424 x 5424 image takes 0.35 s and 118 MiB, too much for a Raspberry Pi 3). 3. Maintenance:
active, many releases, about 40 million downloads; 0.5.15 is the latest stable of the 0.5 line (release candidates exist and
are not used). 4. Its SIMD paths are `unsafe` because of intrinsics; they are behind the `x86` and `neon` features, which
are off, so the workspace builds only the scalar code. 5. Output colour space is chosen explicitly (luma for a
single-component JPEG, RGB otherwise). Not adopted: `jpeg-decoder` (the older crate that `zune-jpeg` replaces; its default
features bring `rayon`) and the whole `image` crate (many codecs and a large graph for one decoder). `Cargo.lock` gains four
packages (`gif`, `weezl`, `zune-jpeg`, `zune-core`).

Task 394 notes (fonts of the watermark, evaluation of `standards.md#dependencies`, read on crates.io and in the crate sources
2026-12-23): `ab_glyph` 0.2.33. 1. **Need:** the watermark is drawn at any size with a choice of fonts; the bitmap font of task 248 cannot.
2. **License:** Apache-2.0, like two of its three dependencies; `ttf-parser` is MIT OR Apache-2.0; `cargo deny check` passes.
3. **Maintenance:** released 2026-12-11, about 65 million downloads; `ttf-parser` was last released 2024-11-29 and is stable. The pin is
0.2.33 because 0.2.32 does not compile with `owned_ttf_parser` 0.25.3. 4. **Security:** `ttf-parser` forbids `unsafe`; the rasterizer has a small
amount for its SIMD paths. Only the fonts embedded in the program are parsed. 5. **Platform:** pure Rust; only Windows x86_64 was run in
this task. Not adopted: `fontdue` 0.9.5 (its own parser, no advantage here), `swash` 0.2.11 (shaping, much larger), `ttf-parser` alone (needs a
rasterizer of our own). `Cargo.lock` gains four packages.

Task 096 notes (image enhancement): no new crate. The new `swr-image-proc` crate depends on `swr-core` and `serde_json` (already in the graph: a chain is JSON); `swr-image` and `swr-api` gain a dependency on it (the table of `modules.md` and `crates/app/tests/dependency_direction.rs` were updated). The PNG writer of the derived versions is the project's own code over `miniz_oxide`, like the thumbnails'. `Cargo.lock` gains one package (the workspace member).

Task 085 notes (image encoding, evaluation of `standards.md#dependencies`, 2026-11-14): no new crate. The images are
written as grayscale PNG by the project's own writer (`crates/swr-plugin-goes-hrit/src/png.rs`, about 250 lines from
the PNG specification: signature, IHDR, sBIT, one IDAT, IEND, the five filters) over `miniz_oxide::deflate::core`, the
compressor of the crate already used for EMWIN, streamed line by line into an output whose size is bounded (no
unbounded growth on hostile dimensions). Not adopted: the `png` crate (its 0.17 line depends on `bitflags`, `crc32fast`,
`fdeflate` and `flate2`, as recalled, not re-read on crates.io in this task, for a writer that needs only grayscale) and the `image` crate (many codecs and a large graph); OpenCV
(task 075). The plugin's tests add `sha2` and `serde_json` as dev-dependencies (pixel hashes and the reference-set
manifests), both already pinned in the workspace and in the graph; `Cargo.lock` gains no package. `cargo deny check`
is not affected (no new package).

Task 060 notes: no new crate in the graph. `libc` 0.2.191 (rust-lang) and `windows-sys` 0.61.2
(Microsoft) were already resolved through Tokio and its dependencies; `swr-core` now names them
directly, per target, for four system calls. `thread-priority` 3.1.1 (MIT) was evaluated and not
adopted: it brings the `windows` crate, `log`, `bitflags` and `rustversion` for the same calls;
`core_affinity` 0.8.3 brings the unmaintained `winapi` 0.3 and `num_cpus`. `cargo deny check`
passes (2026-11-12).

Task 058 notes: `concurrent-queue` 2.5.0 — Apache-2.0 OR MIT, smol-rs organization (the queue under
`async-channel`, so no new crate enters the graph and `Cargo.lock` keeps the same package), bounded
lock-free MPMC ring with `force_push` (drop the oldest) and close, no allocation after construction,
verified upstream with loom; pure Rust, no target-specific code beyond atomics. `async-channel` itself
was not enough for the sample path: it has no blocking receive with a timeout, its blocking receive
allocates an event listener per wait, and it does not report where a gap is. `crossbeam-queue`
(`ArrayQueue`, same algorithm) would add a crate for no gain. `cargo deny check` passes (2026-11-12).

Task 047 notes (evaluation of `standards.md#dependencies`, read on crates.io and GitHub 2026-11-12):
`rustfft` 6.4.1 — MIT OR Apache-2.0; maintained since 2015 (ejmahler/RustFFT), the FFT used by most
of the Rust audio and DSP ecosystem; no advisory in `cargo deny`; pure Rust, no `unsafe` in our code,
runtime selection of AVX/SSE on `x86_64` and NEON on ARM64 (the `neon` feature, stable since Rust
1.61); builds on the three targets (verified 2026-11-10 for Windows; Linux targets by CI). Plans
are created once per size and reused; `process_with_scratch` allocates nothing, which the
zero-allocation test confirms. `proptest` 1.12.0 — MIT OR Apache-2.0, the reference property-testing
crate (proptest-rs organization), MSRV 1.88, dev-dependency only, used with `std` and without the
fork/timeout features. The earlier tasks avoided it with hand-written generators; the FFT task needs
shrinking over sizes and windows, which `testing.md` assigns to `proptest`. `cargo deny check` passes
with both (2026-11-12).

Task 039 notes: no new crate. The property tests of the capability validator (random capability sets and commands, accepted if and only if inside the declared limits) run on a deterministic `SplitMix64` generator with fixed seeds (`crates/swr-sdr-hal/src/contract/validation/tests.rs`), as in tasks 025 and 027, so `swr-sdr-hal` keeps `swr-core` as its only dependency.

Task 027 notes: `swr-config` adds `serde` (already pinned, `derive`) to serialize the configuration document. `proptest` is still not added: the configuration round-trip property runs on a deterministic generator with a fixed printed seed (`crates/swr-config/tests/document.rs`), as in task 025, which covers the property without a new dependency graph. No new crate.

Task 025 notes: the WebSocket server is the one of Axum (ADR-004), so no separate WebSocket crate is a production dependency; its size limits (`max_message_size`, `max_frame_size`) are enforced by the transport before a payload is buffered. The test client is `tokio-tungstenite` used through `client_async` over a `TcpStream` the test opens, plus raw TCP clients for the cases a conforming client cannot produce (a client that never reads or answers). No property-test or mocking crate was added: the parser is also exercised by a deterministic generator in the normal test run (seed printed) and by the libFuzzer target. `libfuzzer-sys` carries C++ code (libFuzzer) but is built only for fuzzing. `cargo deny check` accepts the added graph (checked 2026-11-11).

Task 024 notes: `axum` is used without its `json`, `query`, `form` and `tracing` features (bodies are read as bytes and parsed with `serde_json`, so no parser error text can reach a response). `rust-embed` replaces `include_dir`/hand-written embedding: it gives content types and a name lookup that cannot escape the embedded set. `sysinfo` is called only at startup and through `System::name`, `System::os_version` and `Product::name`; on Linux the hardware model is read from the device tree and the DMI table directly, because the board model of a Raspberry Pi is only in the device tree. `cargo deny check` accepts the added graph (all permissive licenses; checked 2026-11-11).

Task 110 notes (orbital data, evaluation of `standards.md#dependencies`, read on crates.io and in the crate source
2026-11-19): **`sgp4` 2.4.0.** 1. License MIT, in the accepted list. 2. Maintained by the International Centre for
Neuromorphic Systems (`neuromorphicsystems/sgp4`), a port of the Vallado reference implementation with the official
verification vectors in its own test suite; the vectors this project uses (`SGP4-VER.TLE`, `tcppver.out`: near earth,
geostationary, Molniya) pass to 1e-6 km and 1e-9 km/s through the crate's AFSPC compatibility mode. 3. Pure Rust, no
`unsafe` needed by this task, no platform code: the three targets build the same code. 4. It reads TLE (with checksum
validation) and OMM JSON, so no parser was written. 5. Its default mode (WGS84, modern sidereal expression) differs from the
constants the element sets are fitted with, so the AFSPC mode is the one used. Alternatives: a hand port of the reference
code (a second implementation to verify) and the `satellite` crate (older, no OMM). **`ureq` 3.5.2 with rustls.** 1.
Licenses MIT OR Apache-2.0, `ring` Apache-2.0 AND ISC, `rustls-webpki` ISC, `webpki-roots` CDLA-Permissive-2.0 (added to
`deny.toml`: a permissive data license without copyleft, its text kept with the notices). 2. Maintained (`algesten/ureq`,
`rustls/rustls`); `ring` is the provider ADR-024 already evaluated. 3. One blocking client without an asynchronous stack,
fitting one `GET` on a low-priority thread. 4. `cargo deny` and `cargo audit` are not installed on the development host: the
license, advisory and duplicate-version checks run in CI first (`windows-sys` 0.52 beside 0.61 is a duplicate-version warning).
5. `ring` compiles C and assembly with the `cc` crate: built on Windows x86_64 (MSVC) here; **not built** for Linux x86_64,
Linux ARM64 or a Raspberry Pi. 6. The size of the release binary was not measured. Rejected: `reqwest` (an asynchronous
stack and `hyper`), `native-tls` (a library and a root store per platform), a hand-written client over `rustls`.

Task 319 notes (e-mail channel, 2026-12-23): **no SMTP crate; a minimal client of the project over `rustls`.** The candidate was `lettre`
(the usual SMTP client of the ecosystem). It was **not evaluated from its source**: it is not in the local registry and the task ran
without network, so its licence, current version, advisories and dependency graph were not read. Technical reasons for the client of the project:
ADR-039 requires the connection to go to an address checked after the name is resolved, which a client that receives a host name and resolves it itself does not
give; the need is one plain-text message to a few recipients (under 400 lines, with the TLS itself left to `rustls`); and it adds no crate to the
graph. Cost: the project maintains the SMTP exchange, covered by the tests against a stand-in server; not supported are client certificates, OAuth sign-in
(`XOAUTH2`), non-ASCII addresses and private certificate authorities. `rcgen` is now also a development dependency of `app` (the certificate of the stand-in).
Review the choice if one of those is needed.

## Frontend (Phase 2)

| Package | Version | License | Purpose | Kind |
|---|---|---|---|---|
| `react`, `react-dom` | 19.3.1 | MIT | Interface | runtime |
| `react-router` | 8.5.1 | MIT | Screen routing and deep links ([navigation](../frontend/navigation.md)) | runtime |
| `lucide-react` | 1.71.0 | ISC | Stroke SVG icons on a 24×24 grid, tree-shaken, no CDN ([icons](../frontend/components.md#icons)) | runtime |
| `@fontsource/sora`, `@fontsource-variable/manrope`, `@fontsource/jetbrains-mono` | 5.3.0 | OFL-1.1 | Self-hosted fonts ([ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)). Manrope is the variable-font package, as the design system asks for a variable Manrope (the static `@fontsource/manrope` was listed here before task 020) | runtime |
| `uplot` | 1.6.32 | MIT | Real-time time-series charts (System Monitor history, task 157; metrics). Spectrum and waterfall use own canvas | runtime |
| `typescript` | 6.0.3 | Apache-2.0 | Strict type checking | dev |
| `vite` | 8.3.7 | MIT | Dev server and build | dev |
| `@vitejs/plugin-react` | 6.3.0 | MIT | React support for Vite | dev |
| `@types/react`, `@types/react-dom` | 19.3.0 | MIT | Type declarations | dev |
| `vitest` | 5.1.0 | MIT | Unit and component tests | dev |
| `jsdom` | 31.0.0 | MIT | DOM environment for tests | dev |
| `@testing-library/react` | 16.3.3 | MIT | Component tests | dev |
| `@testing-library/user-event` | 14.6.9 | MIT | User interaction in tests | dev |
| `@testing-library/jest-dom` | 7.0.1 | MIT | DOM assertions | dev |
| `@playwright/test` | 1.65.0 | Apache-2.0 | End-to-end tests (task 023) | dev |
| `@axe-core/playwright` | 4.14.0 | MPL-2.0 | Automated accessibility scan in the E2E tests, in a real browser (task 023). Depends on `axe-core ~4.14.0`, the version already pinned; file-level copyleft, compatible with GPL-3.0-or-later, development tool not shipped | dev |
| `@types/node` | 24.19.2 | MIT | Types for the E2E support code (process, file system, network), which runs in Node.js 24; types only, no runtime code (task 023) | dev |
| `eslint` | 10.14.0 | MIT | Lint | dev |
| `@eslint/js` | 10.0.1 | MIT | Base lint rules | dev |
| `typescript-eslint` | 8.72.2 | MIT | TypeScript lint rules | dev |
| `eslint-plugin-react-hooks` | 7.1.1 | MIT | Hooks lint rules | dev |
| `prettier` | 3.9.10 | MIT | Formatting | dev |
| `axe-core` | 4.14.0 | MPL-2.0 | Automated accessibility rules run inside component tests (`src/test/axe.ts`); added by task 019 | dev |

### Evaluation

- Task 019 installed `react`, `react-dom` and the tool chain, test and lint packages above. `prettier` and `uplot` stay pinned here and enter `package.json` in the task that first uses them (`@playwright/test` entered with task 023). Task 021 added `react-router` (path-based routes, `useMatches` for page metadata; 8.5.1, MIT, already evaluated above). Task 020 added `lucide-react`, the three font packages and `@testing-library/user-event`.
- `uplot` entered `package.json` with task 227 (Reception Quality), pinned at 1.6.32 as evaluated above: it is imported only by `frontend/src/components/TimeSeriesChart.tsx`, which the screen loads as a separate chunk (`import()`), so the rest of the interface does not carry it. `uplot` reads `matchMedia` when it is loaded, which jsdom lacks, so the tests of the chart mock the module.
- `axe-core` (task 019): the engine behind the accessibility check required by the interface tasks; used directly instead of a Jest/Vitest wrapper to avoid an extra dependency. MPL-2.0 is file-level copyleft and is compatible with GPL-3.0-or-later; it is a development tool and is not part of the shipped build. `@axe-core/playwright` remains the choice for E2E scans.
- `@testing-library/dom` 10.4.2 is installed automatically as the peer dependency of `@testing-library/react` and is locked.
- Runtime packages are pure JavaScript and CSS; the browser is the only platform they need. The
  production audit (`npm audit --omit=dev`) reported no vulnerabilities.
- `typescript` stays on 6.0: `typescript-eslint` 8.72 declares `typescript >=4.8.4 <6.1.0`, so
  TypeScript 7 is not usable yet. TypeScript 6 checks side-effect imports, so CSS imports need
  `vite/client` in `compilerOptions.types`.
- Build tools with native code (`rolldown` 1.2.18 inside Vite, `lightningcss`) publish bindings for
  `linux-arm64-gnu`, `linux-x64-gnu` and `win32-x64-msvc`.
- Known advisory: `minimatch` 10.2.6 (GHSA-g3hv-75wg-m249, moderate, denial of service through
  glob patterns), reached only through `eslint` and `typescript-eslint`. Development tool, patterns
  come from the repository; accepted until those packages update (dependency audit, task 123).
- Internationalization (task 155, implemented in `frontend/src/i18n/`, [i18n.md](../frontend/i18n.md)) uses no library: typed dictionaries for English and Brazilian
  Portuguese plus the browser `Intl` API for numbers and dates. `i18next` was evaluated and not
  adopted for two languages with static texts.
- `uplot`: canvas-based, small, no runtime dependencies; one main maintainer with continuous
  activity (commits on 2026-11-10). SVG-based or dependency-heavy chart libraries were set aside
  because of the bundle served by the Raspberry Pi and the modest client browsers. Chart update
  cost is measured in task 157.

## Decided in later phases

Recorded candidates, not added to any manifest yet.

| Library | Version checked | License | Phase · task | Note |
|---|---|---|---|---|
| `realfft` | 3.5.1 | MIT | 5 · 047 | Real-input wrapper over `rustfft`, only if a real-input path appears. Not adopted by task 047: every input of the FFT engine is complex IQ |
| `cargo-fuzz` (tool) | — | — | first parser task | Fuzz targets in `fuzz/`, nightly toolchain, outside the workspace |
| Native DSP libraries | — | — | 6 | Only with a measured gain ([ADR-004](../architecture/decisions/ADR-004-technology-stack.md)) |
| SDR driver libraries | — | see [third-party](../compliance/third-party.md#native-libraries-linked-phase-4) | 4 | Licenses verified in task 009. Task 035 fixed the binding approach (hand-written minimal declarations; no `bindgen`, no `*-sys` crate, no `pkg-config` by default) and the linking policy ([swr-sdr-hal.md](../modules/swr-sdr-hal.md#binding-approach)); versions and packages are recorded by each driver task. Task 161 added the optional SoapySDR driver the same way, with **no crate**: the `soapysdr` crate (bindings by `bindgen`, `pkg-config` lookup) was not taken because the driver needs fewer than 40 functions of a stable C API, and the crate would add build tools and hide the calls whose failures must be told apart ([soapysdr.md](../hardware/soapysdr.md)) |

Task 248 (colour legend and caption band) adds **no dependency**. Text is drawn with a 5 x 7 pixel bitmap font written for the project (`crates/swr-image-proc/src/font.rs`). The alternative evaluated was a font rasterizer (`fontdue`, `ab_glyph`) plus a shipped TrueType file with its own license, for glyphs of at most a few tens of pixels in a band of ticks, a unit and a caption; a bitmap font is deterministic, license-free and enough. Revisit if a language that needs more than the Latin glyphs is added. The watermark of task 394 does use a rasterizer; the band keeps the bitmap font.

### NetCDF (task 350)

Evaluated 2026-12-23 on crates.io and in the published source, for [ADR-040](../architecture/decisions/ADR-040-export-and-integration-hooks.md) decision 3. **Nothing adopted:**
the project writes the classic format itself.

| Candidate | License | Maintenance and maturity | Builds | Result |
|---|---|---|---|---|
| `netcdf` 0.12.1 (2026-07-26) with `netcdf-src` 0.5.3 | MIT OR Apache-2.0; `netcdf-src` declares a non-standard license | Active | C libraries netCDF-C and HDF5, compiled with CMake or installed on each target (Linux ARM64, Linux x86_64, Windows) | Rejected: two large C libraries and a CMake toolchain for a file of one image |
| `netcdf3` 0.6.1 (2026-05-03) | MIT OR Apache-2.0 | One author, marked `experimental`, no release between 2022-02 and 2025-07 | Pure Rust (`byteorder`, `nom`) | Rejected: a fixed-size variable is handed over whole (118 MB for a full disk) and the writer needs a seekable destination, so an answer cannot be streamed |
| Writer of the project | — | A header and big-endian arrays, published specification | Standard library | Chosen: rows are streamed, memory is bounded, no license or target question. Write only; read back in the tests with Python `netCDF4` (task 353) |

Builds and vulnerabilities of the rejected candidates were not tested. Revisit if netCDF-4 (compression, groups) is asked for.
`hmac` 0.13.0 (MIT OR Apache-2.0) and `csv` 1.4.0 (Unlicense/MIT) were considered for the webhook signature and the tables and are not needed.

### bzip2 (task 369)

Evaluated 2026-12-23 on crates.io (licence, versions and dates only). **Nothing adopted:** the project reads the format itself
([swr-plugin-himawaricast.md](../modules/swr-plugin-himawaricast.md#decompression)).

| Candidate | License | Maintenance | Result |
|---|---|---|---|
| `bzip2` 0.6.1 (2025-10-16) over `libbz2-rs-sys` 0.2.8 (2026-12-15) | MIT OR Apache-2.0; the library is `bzip2-1.0.6`, not in the [accepted list](../compliance/licensing.md#accepted-licenses) | Active | Rejected: a new licence to accept for one file format |
| `bzip2-rs` 0.1.2 (2021-02-16) | MIT/Apache-2.0 | No release for almost six years | Rejected: a parser of untrusted data without maintenance |
| Reader of the project | — | About 300 lines, read only, bounded output, every checksum verified | Chosen; tested against files of libbzip2 and received files |

### OpenAPI (task 360)

Evaluated 2026-12-23 from the crates.io and PyPI records, for [ADR-041](../architecture/decisions/ADR-041-public-api.md) decision 9. **Nothing adopted in the product:**
the description of the external API is one JSON file written by hand and checked against the code by the tests.

| Candidate | License | Maintenance | Result |
|---|---|---|---|
| `utoipa` 6.0.0 (2026-09-22) | MIT OR Apache-2.0 | Active; new major version three months ago | Rejected: adds `indexmap` and a macro crate, and annotations on each handler that repeat what the route table already declares; they can be wrong without failing, so the tests against real answers would be needed anyway |
| `aide` 0.15.1 (2026-04-14) | MIT OR Apache-2.0 | Active, 0.16 in alpha; uses `schemars` 0.9 while 1.2 is current | Rejected: replaces the registration of routes, which here goes through `swr_api::Routes` so that access is declared (deny by default) |
| `schemars` 1.2.3 (2026-10-12) | MIT | Active | Rejected: gives schemas of types only, not routes, scopes or errors |
| `jsonschema` 0.67.0 (2026-12-20), only for tests | MIT | Active, frequent releases | Rejected: a full validator for the few keywords the file uses; a small checker in the tests refuses any other keyword |
| `openapi-spec-validator` 0.9.0 (Python) | Apache-2.0 | Active; reads OpenAPI 3.1 | Chosen as a development and CI tool, not a dependency of the product (task 366 pins it) |

None was built or run here. Revisit if the external API grows beyond what a person can review in one file.

## Release build environment

The release archives build the native libraries from pinned sources (libusb 1.0.29, libairspy of
`airspyone_host` 1.0.10, librtlsdr of `rtl-sdr-blog` 1.4.0) in Debian 11 with Rust 1.100.0 and the
interface in `node:24`; versions, digests and checksums are in `scripts/build-linux.sh` and
`packaging/linux/builder.Dockerfile` ([release-artifacts.md](release-artifacts.md)). Changing one of
them is a dependency update.

### Windows installer tool (task 139)

Evaluated 2026-12-25. A build tool: nothing of it is a dependency of the program.

| Candidate | License | Assessment | Result |
|---|---|---|---|
| WiX Toolset 5.0.2 (2024) | MS-RL | Makes an MSI: transactional installation, updates and removal by Windows itself, services and permissions as data (tasks 140 to 142), silent installation; a single file run by the .NET runtime, checked by the consistency rules of Windows Installer | **Chosen**, pinned by SHA-256 in `scripts/build-msi.ps1`. No extension is used, so no code of the tool runs on the computer of the user |
| WiX Toolset 6 and 7 | MS-RL source; the compiled tool requires accepting an agreement with a maintenance fee (`OSMFEULA.txt`, read in 7.0.1) | The maintained versions | Not chosen for that agreement; the project file has the same format, so moving is a change of version |
| NSIS, Inno Setup | zlib; own permissive licence | An installer program written as a script: update, rollback, removal and the service would be code of this project | Rejected |

WiX 5 receives no new versions. It only runs at build time on files of this project, so an unfixed
defect does not reach a station; review the choice when a Windows release needs something it lacks.

## Audit and maintenance

Audit jobs, triage, ignore and update policies, abandoned-dependency criteria (current status: none) and
native library tracking: [../security/dependency-audit.md](../security/dependency-audit.md).

## Verification

Throwaway projects outside the repository, 2026-11-10:

| Check | Platform | Result |
|---|---|---|
| Build and run of all backend crates above plus `rustfft` (SQLite query, system information, embedded file, channel blocking → async with `force_send`, RFC 3339, Argon2 hash and verify, FFT, Axum bind) | Windows x86_64, `x86_64-pc-windows-msvc`, Rust 1.99.1 | Passed |
| Build with the MSRV | Windows x86_64, Rust 1.95 | Passed |
| `cargo check` of all crates except `rusqlite` | `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu` (cross, from Windows) | Passed |
| `rusqlite` bundled for Linux targets | `aarch64-unknown-linux-gnu`, `x86_64-unknown-linux-gnu` | **Not verified**: no cross C compiler on the verification host |
| `cargo audit` 0.23.0 of the resolved graph (183 crates, all targets; 1446 RustSec advisories) | — | Passed: no advisories |
| `npm install` with the pinned versions, `tsc`, `vite build` (including a `uplot` chart, router, icons and fonts), `vitest run`, `eslint` | Windows x86_64, Node.js 24.19.0 | Passed |
| Playwright run of the Dashboard tests against the real binary, with `@axe-core/playwright` | Windows x86_64, Microsoft Edge (`channel: msedge`) | Passed (task 023); the downloaded Chromium is installed by the CI job and was not run here |

Not verified on real hardware: Linux ARM64 (Raspberry Pi 3/4/5) and Linux x86_64. Native builds on
those platforms happen in task 013 (build configuration) and in the CI matrix (task 018); this page
is updated with the result.

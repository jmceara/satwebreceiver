# ADR-004 — Technology stack

- **Status:** Accepted (libraries and versions pinned by task 003 in
  [../../development/dependencies.md](../../development/dependencies.md))
- **Date:** 2026-11-10

## Context

The system does real-time signal processing on ARM64 and x86_64, on Linux and Windows, with limited
memory, and is operated through a browser.

## Decision

| Area | Choice | Note |
|---|---|---|
| Main language | Rust, stable channel, edition 2024, MSRV 1.95 | Native performance, memory safety and concurrency safety |
| Asynchronous runtime | Tokio | Only for I/O and API; DSP and acquisition use dedicated threads |
| HTTP and WebSocket | Axum | |
| Serialization | Serde (JSON) | |
| Logs and diagnostics | Tracing (`tracing`, `tracing-subscriber`, `tracing-appender`) | |
| Errors | `thiserror` | Typed errors per module |
| Channels between contexts | `async-channel` | Runtime-agnostic, blocking and async sides ([ADR-013](ADR-013-runtime-agnostic-core.md)) |
| Dates and times | `time` | |
| System information | `sysinfo` | |
| Embedded frontend files | `rust-embed` | |
| Password hashing | `argon2` (Argon2id) | |
| Metadata database | SQLite | `rusqlite` with bundled SQLite |
| FFT and DSP | `rustfft` preferred (confirmed in task 047) and own blocks; native libraries when there is a measured gain | |
| SDR drivers | Native libraries through FFI ([ADR-009](ADR-009-sdr-hal-native-drivers.md)) | |
| Frontend | React + TypeScript (strict mode) + Vite; `react-router` | Node.js 24 LTS at build time |
| Icons | `lucide-react` | ISC, stroke 24×24, bundled |
| Internationalization | No library: typed dictionaries and the browser `Intl` API | |
| Unit and component tests | Vitest + Testing Library (jsdom) | |
| Interface styling | Own CSS with tokens ([ADR-005](ADR-005-frontend-visual-identity.md)) | No CSS framework |
| Real-time charts | Own canvas for spectrum and waterfall; series charts: `uplot` | |
| E2E tests | Playwright | |
| Communication | REST (JSON) + WebSocket | Spectrum data in binary messages |
| Distribution | Single binary with the frontend embedded | |
| CI | GitHub Actions | Matrix Linux x86_64, Linux ARM64, Windows x86_64 |

Other languages are used with technical justification: C/C++ for native libraries, DSP and SDKs;
TypeScript, HTML and CSS for the interface. Mature libraries are not reimplemented just to keep a
single language.

Dependency versions are pinned (`Cargo.lock` and `package-lock.json` versioned) and updated in a
controlled way. Evaluation criteria: [../../development/standards.md](../../development/standards.md#dependencies).

## Consequences

- FFI with C libraries requires cross-compilation care for ARM64 and Windows (handled in Phases 4,
  13 and 14).
- An embedded frontend implies that the release build depends on Node.js; execution does not.

## Alternatives considered

- C++ (like Goestools and SatDump): direct reuse of code, at a cost in memory safety and concurrency
  safety.
- Server-rendered interface, as in the reference project: unsuitable for real-time spectrum and
  waterfall.

## Open items

Versions, licenses and the verification build are recorded in
[../../development/dependencies.md](../../development/dependencies.md). Native builds on Linux
ARM64 and Linux x86_64 (including bundled SQLite) are pending tasks 013 and 018.

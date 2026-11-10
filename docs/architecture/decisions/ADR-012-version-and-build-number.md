# ADR-012 — Version and build number

- **Status:** Accepted
- **Date:** 2026-11-10

## Context

The project owner wants every build identified as `MAJOR.MINOR.PATCH.BUILD` (for example `1.0.0.137`),
with the build number incremented automatically on every build — through the run scripts, `cargo`,
the IDE or a development agent — on any platform. The repository is cloned and built on several hosts
(Windows, Linux, Raspberry Pi). A build counter stored in a tracked file would change on every host and
conflict on every pull; committing it automatically would pollute the history.

## Decision

- **Tracked version:** `MAJOR.MINOR.PATCH` (Semantic Versioning) is the single tracked version, in
  `[workspace.package]` of the root `Cargo.toml`, mirrored in `frontend/package.json` by the build
  tooling. It changes only in a deliberate release commit (process in `docs/development/release.md`,
  created by task 010).
- **Build number (`BUILD`) is never tracked.** Its source, in order of precedence:
  1. the environment variable `SWR_BUILD_NUMBER`, set by CI to the workflow run number for official
     builds (unique and increasing for the repository);
  2. otherwise a per-host counter in `.build/build-number` at the repository root, listed in
     `.gitignore`, incremented by the build script of the application crate each time that crate is
     compiled — which covers `cargo build`, `cargo test`, `cargo run`, the run scripts and agents.
- **Exclusions:** the counter is not incremented when `SWR_BUILD_NUMBER_FREEZE=1` is set (used by
  rust-analyzer and other IDE checks, configured in the editor settings) — the last value is reused.
- **Concurrency:** increments take an exclusive file lock, so parallel builds on one host never reuse a
  number.
- **Identity:** because a local counter is unique only per host, the binary also embeds the source
  revision (short commit hash, `-dirty` when the tree has changes) and, for local builds only, a short
  host tag (first characters of a hash of the machine identifier — never the host name or user name).
  Example: `0.1.0.137 (a1b2c3d-dirty, local h3f9a2)`; official: `0.1.0.4521 (a1b2c3d, ci)`.
- **Formats:** Cargo accepts only three-part versions, so the full version is carried internally as
  `MAJOR.MINOR.PATCH+BUILD` (SemVer build metadata) and displayed as `MAJOR.MINOR.PATCH.BUILD`; the
  Windows file version resource uses the four parts natively.
- **Reproducibility:** official builds are reproducible for a given commit and `SWR_BUILD_NUMBER`
  (no host data, no timestamp). Local builds are not reproducible by design.

## Consequences

- No version file conflicts between hosts; nothing to commit after a build.
- Two hosts can produce the same local number; the commit hash and host tag tell them apart. Only CI
  numbers are globally unique, and only CI builds are released.
- The application crate recompiles its version module on every build (a small, constant cost).
- Implemented by task 196; used by the run scripts (task 197) and the release automation (task 174).

## Alternatives considered

- **Counter in a tracked file:** conflicts on every pull from another host; rejected.
- **Counter committed automatically:** history noise, push races between hosts; rejected.
- **Build number = commit count (`git rev-list --count HEAD`):** reproducible and conflict-free, but does
  not change between builds of the same commit, which the owner requires; rejected by the owner.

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
     builds (unique and increasing for the repository; amended by task 174, 2026-12-25: a published version
     uses 10000 plus the run number of the release workflow, to stay above the local numbers);
  2. otherwise a persistent per-user counter outside any working tree (amended by task 436,
     2026-12-24: the earlier per-checkout `.build/build-number` restarted at 1 in every `git archive`
     or fresh cross-build folder, so a deployed binary showed a lower number than before),
     incremented by the build script of the application crate each time that crate is compiled —
     which covers `cargo build`, `cargo test`, `cargo run`, the run scripts and agents. The file is
     `SWR_BUILD_COUNTER_FILE`, else `%LOCALAPPDATA%\SatWebReceiver\build-number` (Windows) or
     `$XDG_DATA_HOME` / `~/.local/share` + `/SatWebReceiver/build-number`. A new counter starts above
     `max(1000, the number of the old .build/build-number)` and never goes backwards. Builds in a
     tree without that counter (archive, WSL) receive the number allocated on the developer PC
     through `SWR_BUILD_NUMBER` (`scripts/next-build-number.py`); that number keeps the build kind
     `local` unless the `CI` variable is also set.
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

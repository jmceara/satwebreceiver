# Continuous integration

Workflow: [`.github/workflows/ci.yml`](../../.github/workflows/ci.yml) (GitHub Actions). Policy:
[testing.md](testing.md#continuous-integration). Commands: [build.md](build.md).

## Triggers

Push to `main`, every pull request, manual dispatch, and a weekly schedule (Mondays 05:17 UTC) so new advisories are found on an unchanged tree ([dependency-audit.md](../security/dependency-audit.md)). A new push to the same branch cancels the
run in progress. The workflow token is read-only (`permissions: contents: read`).

## Jobs

| Job | Runs when | Platforms | Checks |
|---|---|---|---|
| `detect` | always | Linux x86_64 | Whether `frontend/package.json` exists |
| `docs` | always | Linux x86_64 | `python3 scripts/check-docs.py`, then `python3 scripts/check-ui-schemas.py` (the preference schema of the interface, its example and the ADR-044 block, and the invalid variations that must be refused; task 407); the tests of the release and build number scripts |
| `rust-format` | always | Linux x86_64 | `cargo fmt --all --check` |
| `rust` | always | Linux x86_64, Linux ARM64, Windows x86_64 | clippy (`-D warnings`), build (`dev`, then the frontend build, then `release`, `--locked`: the release binary embeds the interface), level 1 tests including the process-level tests of the binary; clippy and tests of `swr-sdr-hal` (and clippy of the binary) with every SDR driver feature, after installing the native libraries of the drivers that link one (libairspy: `libairspy-dev` on Linux, the official Windows build pinned by SHA-256 on Windows, [airspy.md](../hardware/airspy.md#library); librtlsdr: the RTL-SDR Blog release tag V1.4.0 built with CMake on Linux, its commit checked, and the release's Windows build pinned by SHA-256 on Windows, [rtl-sdr.md](../hardware/rtl-sdr.md#library); SoapySDR: `libsoapysdr-dev` on Linux; on Windows its driver is checked by clippy only, because there is no build to pin and link, [soapysdr.md](../hardware/soapysdr.md#library)), and of `swr-sdr-hal` with none (`--no-default-features`; the default build has the simulated driver) ([swr-sdr-hal.md](../modules/swr-sdr-hal.md#build-features)) |
| `scripts` | always | Linux x86_64, Windows x86_64 | ShellCheck of `run.sh` and PSScriptAnalyzer of `run.ps1`; `help` and `check` without a terminal (nothing is installed) |
| `rust-msrv` | always | Linux x86_64 | `cargo +1.95 check` (MSRV in [dependencies.md](dependencies.md)) |
| `rust-dependencies` | always | Linux x86_64 | `cargo deny check`, `cargo audit`, `scripts/check-audit-ignores.py` (every ignore has a reason and an unexpired date) |
| `frontend` | frontend project exists (since task 019) | Linux x86_64, Linux ARM64, Windows x86_64 | `npm ci`, lint, typecheck, tests, build |
| `frontend-audit` | frontend project exists | Linux x86_64 | `npm audit --omit=dev --audit-level=moderate` (runtime) and `npm audit --audit-level=high` (build tooling) |
| `security` | Rust project exists (task 125) | Linux x86_64 | The security suite of `swr-api` (endpoint matrix, API-input fuzzing, abuse, leakage and the earlier security tests), then a 20 s libFuzzer run of every target in `fuzz/` on the nightly toolchain ([security-tests.md](../security/security-tests.md)) |
| `report` | always (after all others) | Linux x86_64 | Test report in the run summary; fails if any job failed or was cancelled |

Formatting, MSRV and audits are platform-independent and run once. Lint, build and tests run on the
three platforms because native code (`rusqlite` bundled SQLite, Vite's native bindings) differs per
target. Passing on a runner proves the build on that platform, not support on the target hardware
(Raspberry Pi validation: milestone M9).

Runners: `ubuntu-24.04`, `ubuntu-24.04-arm` and `windows-2025`. The ARM64 job is **native** (an
ARM64 machine, not emulation): it runs the same steps as the x86_64 job, including the clippy,
build, release build and the whole level 1 suite, and it is part of the required `report` check, so a
failure on ARM64 blocks the merge. Its run on a Raspberry Pi 4 is recorded in
[../hardware/platform-linux-arm64.md](../hardware/platform-linux-arm64.md); the hosted runner itself
has not run yet (the repository has no remote). The ARM64 Linux runner is free for
public repositories only; for a private repository it requires a paid larger runner or a
self-hosted ARM64 runner with the same label.

Level 2 (hardware) tests and tests that need external reference data never run in CI; the report
lists hardware tests as "Requires real hardware".

A version has its own workflow, `release.yml`, started by a `v*` tag; it runs these same checks first ([release.md](release.md#automation)).
The release archives have `release-builds.yml`, started by hand or by `release.yml`, with a job per platform
(Linux x86_64, Linux ARM64, Windows x86_64)
([release-artifacts.md](release-artifacts.md#ci)).

## End-to-end job

The `e2e` job (task 023) runs on `ubuntu-24.04` only: it builds the interface, builds the binary (the
interface is embedded at build time), installs Chromium with `npx playwright install --with-deps chromium`
and runs `npx playwright test`; on failure the Playwright report and traces are uploaded for 7 days. The test
starts the real binary with a temporary data directory on a free local port. The report lists it as
"Executed", and lists the other platforms (Linux ARM64, Windows) as "Not executed" with the reason, never
as passed. How to run it locally: [../modules/frontend.md](../modules/frontend.md#end-to-end-tests).

## Report

The `report` job writes the four-category table of [testing.md](testing.md#test-report) to the run
summary. A skipped job appears as "Not executed" with its reason (no frontend project), so a green run with no code never reads as "tests passed".

## Action versions

Actions are referenced by major version tag (`actions/checkout@v5`, `actions/setup-node@v5`,
`Swatinem/rust-cache@v2`, `taiki-e/install-action@v2`). Pinning to commit SHAs with automated
update is deferred ([dependency-audit.md](../security/dependency-audit.md#update-policy)).

## Main branch protection

Rules to apply in the repository settings (rule set on `main`) once the remote exists:

| Rule | Setting |
|---|---|
| Require a pull request before merging | On; approvals: 0 while the project has a single maintainer |
| Required status check | `Test report` (the `report` job), plus `Documentation links and indexes` |
| Require branches to be up to date | On |
| Block force pushes and deletion | On |
| Require linear history | On (squash or rebase merge) |
| Bypass | Repository administrators only, for emergencies recorded in a task |

Requiring only the `report` job keeps the rule valid while jobs are skipped or added. Application
of these rules is verified in task 018.

## Local equivalent

```bash
python3 scripts/check-docs.py
python3 scripts/check-ui-schemas.py
```

On Windows use `python` instead of `python3`. Rust and frontend commands: [build.md](build.md).

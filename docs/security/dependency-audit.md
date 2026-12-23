# Dependency audit

Process for finding vulnerable, unlicensed or abandoned dependencies (control DEP-1 of
[baseline.md](baseline.md)). Task 123. Versions and evaluations:
[../development/dependencies.md](../development/dependencies.md). Licenses:
[../compliance/licensing.md](../compliance/licensing.md). Jobs: [../development/ci.md](../development/ci.md).

## What runs

| Check | Tool | Fails the build on | Where |
|---|---|---|---|
| Rust advisories | `cargo audit` | Any RustSec advisory not ignored (vulnerabilities, and yanked crates through `cargo deny`) | CI job `rust-dependencies` |
| Licenses, bans, sources, advisories, yanked | `cargo deny --locked check` with [`deny.toml`](../../deny.toml) | Licence outside the allow-list, wildcard versions, a registry or Git source not allowed | same job |
| Ignore hygiene | `scripts/check-audit-ignores.py` | An ignore without reason, without `# expires:` date, or expired | same job |
| Frontend runtime packages | `npm audit --omit=dev --audit-level=moderate` | Moderate or higher | CI job `frontend-audit` |
| Frontend build tooling | `npm audit --audit-level=high` | High or critical | same job |

The whole workflow also runs **every Monday 05:17 UTC** (`schedule`) and on manual dispatch, because
new advisories appear against a tree that did not change. A red scheduled run is triaged within one
week. Build tooling gets a lower bar than runtime packages because it does not ship in the binary.

## Triage

Each finding gets one of three outcomes, recorded in the pull request or task that handles it:

1. **Fix**: update the dependency (own change per the update policy below).
2. **Replace or remove**: when the crate or package is abandoned or cannot be fixed.
3. **Ignore with expiry**: only when no fix exists and the code path is unreachable or the impact is
   accepted; see the policy.

## Ignore policy

No advisory is ignored without a written reason and an expiry. In `deny.toml`:

```toml
[advisories]
ignore = [
    # expires: 2027-01-31
    { id = "RUSTSEC-0000-0000", reason = "unreachable: we do not call X; fix pending upstream" },
]
```

The expiry is at most 90 days ahead. When it passes, CI fails until the entry is renewed with a new
reason or removed. For npm there is no ignore file: a moderate finding in build tooling is listed
below instead, and a runtime finding is fixed or the package replaced.

## Update policy

- Versions stay pinned and lock files committed (`--locked`, `npm ci`).
- Security fixes: a dedicated change as soon as triaged, with the full test run.
- Routine updates: a dedicated change per group (Rust, frontend), at least before each milestone
  boundary; never mixed with features (AGENTS.md section 4).
- Actions in `ci.yml` use major-version tags; pinning them to commit SHAs with automated updates is
  deferred until the repository has a remote with Dependabot available.

## Abandoned dependencies

A dependency is a candidate for replacement when any holds: its repository is archived; no release
for more than 24 months and unfixed advisories or open build failures on the current toolchain; it is
flagged `unmaintained` by RustSec (reported by `cargo audit` as a warning: review each warning at the
weekly run); or its sole maintainer has announced the end of maintenance. A candidate is recorded in
the table below with the planned action. Current status (2026-11-25): `chrono` 0.4.45 is flagged
unmaintained by RustSec (RUSTSEC-2026-0543, a warning, no fix available); see the accepted findings.

## Native libraries

Native libraries are not covered by `cargo audit` or `npm audit`. Check at every milestone boundary,
and when a driver task changes the version, the upstream release page and the security advisories of
the repository (GitHub Security tab) plus the distribution's tracker for the packaged ones.

| Library | Version in use | Source and pin | Advisory check | Status (2026-11-25) |
|---|---|---|---|---|
| libairspy | v1.0.10 | Linux: distribution package `libairspy-dev`; Windows: official release archive pinned by SHA-256 in `ci.yml` | `airspy/airspyone_host` releases and advisories; distribution tracker | Not checked against upstream in this task (no network review done): first check at the next milestone boundary |
| librtlsdr (RTL-SDR Blog) | V1.4.0, commit `aed0ea19f3a2` | Release tag built from source, commit verified in `ci.yml`; Windows archive pinned by SHA-256 | `rtlsdrblog/rtl-sdr-blog` releases and advisories | idem |
| libusb (inside the Windows builds above, not shipped yet) | as bundled | Checked by the packaging task (139) before shipping | `libusb/libusb` advisories | Pending 139 |
| libiio | not used yet | — | `analogdevicesinc/libiio` | Not applicable until a driver task adopts it |
| SoapySDR | 0.8.1 (optional driver, task 161, off by default) | Linux: distribution package `libsoapysdr-dev`; Windows: none. Its device modules are code the operator installs and the library loads into the process | `pothosware/SoapySDR` releases and advisories; distribution tracker | Not checked against upstream advisories in task 161: first check at the next milestone boundary |

When a native library gains a published advisory: record it here, assess whether the code path is
used, and follow the triage above (the fix is a version bump of the pin in `ci.yml` and in the
hardware document of the driver).

## Accepted findings

| Date | Source | Finding | Decision | Review by |
|---|---|---|---|---|
| 2026-11-25 | `cargo audit` | `chrono` 0.4.45 unmaintained (RUSTSEC-2026-0543), warning only, no vulnerability | Accepted: used for RFC 3339 time handling; no fixed version or successor adopted. Replacement (for example `jiff` or `time`) goes through the evaluation in dependencies.md as its own task if it becomes a vulnerability | 2027-02-25 |
| 2026-11-25 | `npm audit` (dev dependencies) | `minimatch` 7.0.0–11.0.0, moderate, DoS through glob pattern amplification (GHSA-g3hv-75wg-m249), reached through ESLint and typescript-eslint | Accepted: build and lint tooling only, never in the shipped interface or binary, input is the repository's own glob patterns. The fix needs a `typescript-eslint` version outside the current range: handled by the next frontend tooling update | 2027-02-25 |

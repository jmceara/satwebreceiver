# Release process

How a version is prepared, verified, tagged and documented. Versions and their content per
milestone: [roadmap.md](roadmap.md). Build and verification commands: [build.md](build.md). CI jobs:
[ci.md](ci.md). Packaging and update mechanics belong to Phase 14 (tasks of M10) and are not defined
here.

## Version numbering

- Format `MAJOR.MINOR.PATCH` ([Semantic Versioning](https://semver.org/)). Pre-1.0 versions follow the
  milestone plan: `0.1` (M1), `0.2` (M2), and so on up to `0.9`; `1.0` is the first stable version.
- Before 1.0 a MINOR increment may change a public contract (REST/WebSocket API, `satwebreceiver.json`
  schema, SQLite schema, plugin traits) when the change is documented in the release notes and
  accompanied by a migration. After 1.0 incompatible changes require a MAJOR increment.
- A PATCH release contains only fixes, each with a regression test.
- The version lives in `[workspace.package]` of the root `Cargo.toml` and in `frontend/package.json`;
  both must be equal. The build number and version metadata follow
  [ADR-012](../architecture/decisions/ADR-012-version-and-build-number.md) and
  [build.md](build.md#version-and-build-number).
- **Release builds come only from CI**: the build number is the workflow run number
  (`SWR_BUILD_NUMBER`), unique for the repository. A local build number comes from a per-user counter (unique on that
  PC, shared with archive and cross builds through `SWR_BUILD_NUMBER`) and is never released.
- Pre-release identifiers: `-rc.N` for release candidates. Only M11 produces candidates for 1.0.

## What each version requires

A version is not done because it compiles. It is released only when all of the following hold:

1. Every task of the milestone is completed and archived in `tasks/done/`.
2. All CI jobs pass on the release commit, on every platform in the matrix
   ([ci.md](ci.md)).
3. The milestone's "Outcome" ([roadmap.md](roadmap.md)) was demonstrated, not only unit-tested.
4. Tests that require real hardware were executed for every compatibility claim, and the result is
   recorded in the release notes ([testing.md](testing.md)). A device or platform without an executed
   test is listed as untested, never as compatible.
5. Documentation of the affected modules and the indexes are up to date.
6. Security review of the changes since the previous version
   ([../security/baseline.md](../security/baseline.md)); dependency audit result recorded.
7. Release notes written from the template below.

## Procedure

1. Confirm the main branch is green and the working tree is clean.
2. Set the version in `Cargo.toml` and `frontend/package.json`; refresh the lock files.
3. Run the full verification from [build.md](build.md) and the hardware tests available.
4. Write `docs/releases/<version>.md` from the template, creating the `docs/releases/` section and its `INDEX.md` at the first release.
5. Commit: `chore(release): <version>`.
6. Create an annotated tag `v<version>` on that commit. Tags are never moved or reused.
7. Publish artifacts only after the tag exists (packaging: Phase 14).

A defect found after tagging is fixed in a new PATCH version; the faulty version stays documented with
its known limitation.

## Release notes template

Copy to `docs/releases/<version>.md`.

```markdown
# SatWebReceiver <version> — release notes

- **Date:** YYYY-MM-DD
- **Milestone:** Mn — <name>
- **Commit / tag:** <hash> / v<version>

## Summary

One paragraph: what the station can do with this version that it could not before.

## Implemented features

- <feature> — <task number>

## Contract changes

REST/WebSocket API, configuration schema, SQLite schema, plugin traits: what changed, version of
each, migration steps. "None" when nothing changed.

## Tests

- Automated: <suites and result>.
- Hardware: <device, host, date, result>.

## Known compatibility

| Item | Platform / hardware | Test executed | Result |
|---|---|---|---|

Only items with an executed test appear as compatible.

## Known limitations

- <limitation and, when it exists, the task that addresses it>

## Upgrade notes

Steps for users of the previous version, or "Not applicable" for the first release.

## Dependencies and licenses

Changes to [../compliance/third-party.md](../compliance/third-party.md) and the audit result.
```

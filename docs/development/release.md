# Release process

How a version is prepared, verified, tagged and documented. Versions and their content per
milestone: [roadmap.md](roadmap.md). Build and verification commands: [build.md](build.md). CI jobs:
[ci.md](ci.md). Packages: [packaging.md](../operations/packaging.md); updating a station: [update.md](../operations/update.md).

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
- **Release builds come only from CI**: the build number is 10000 plus the run number of the release workflow
  (`SWR_BUILD_NUMBER`), unique for the repository, above every number of the development computers (a station with a
  local build can update to a release) and below 65535, the limit of Windows Installer. A local build number comes from a per-user counter (unique on that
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
7. Push the tag. The workflow below builds and drafts the version; read the draft, then approve it.

A defect found after tagging is fixed in a new PATCH version; the faulty version stays documented with
its known limitation.

## Automation

Workflow: [`.github/workflows/release.yml`](../../.github/workflows/release.yml), GitHub Actions.

| Job | What it does | Stops when |
|---|---|---|
| `prepare` | Compares the tag with the source and looks for `docs/releases/<version>.md` | They differ, or the notes are missing |
| `checks` | The whole [CI](ci.md), audits included | Any check fails |
| `builds` | The files of the three platforms, tested on clean systems ([release-artifacts.md](release-artifacts.md#ci)) | A build or a test fails |
| `assemble` | `scripts/release.py assemble`: every file present, with its checksum, the same version and the commit of the tag; writes `SHA256SUMS` and the component lists | Anything is missing or different |
| `draft` | Creates the draft release with the notes and the files; a repeated run replaces the draft | The version is already published |
| `publish` | Waits for the approval of a reviewer of the environment `release`, then publishes | The environment has no required reviewers |

- **Component list (SBOM):** `satwebreceiver-<version>-<platform>.cdx.json`, CycloneDX 1.6, one for each platform; the archive and the
  package of a platform hold the same program. It has the crates linked into the program, the npm packages of the interface and
  the native libraries, with versions, licenses and the checksums of the crates and of the library sources. The license texts are inside
  each package.
- **Dry run:** *Run workflow* on any branch, or in a fork, does everything up to `assemble` and keeps the result as the workflow
  artifact `release`. It creates no release and needs no tag or notes.
- **On one computer:** `python scripts/release.py assemble <folder> <new folder> --commit <hash>` with the files of the three
  platforms, built with the same `SWR_BUILD_NUMBER` ([release-artifacts.md](release-artifacts.md)).
- **Secrets:** none. The workflow uses the token GitHub gives to each run, and only `draft` and `publish` may write.
- **Once, before the first version:** in the settings of the repository, create the environment `release` with at least one
  required reviewer.
- **Signing:** the files are not signed. A certificate that Windows trusts is bought and renewed by a person or a company, and
  the project has none. Until then Windows warns about an unknown publisher, and the checksums only show that a download is
  complete and equal to the file of the release page.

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

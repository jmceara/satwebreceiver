# Development standards

Initial version. Task 006 completes it with lint and formatting configurations and examples, once
the workspace exists.

## Code

- Language: English for identifiers, comments, logs, API and configuration keys, documentation and
  commit messages ([ADR-001](../architecture/decisions/ADR-001-project-identity.md)).
- Rust: `cargo fmt` and `cargo clippy` with no warnings are an acceptance condition. `unsafe` only in
  FFI and in measured performance hot spots, always with a `// SAFETY:` comment explaining the
  invariant.
- Errors: error types per module, propagated with context; no `unwrap`/`expect` outside tests and
  proven invariants; no `panic` in reception paths.
- Critical paths (acquisition, DSP): no per-block allocation, no blocking I/O, no per-block logs.
- TypeScript: strict mode, ESLint with no warnings, no implicit `any`.
- CSS: tokens only (`var(--token)`); no raw color or measurement in components
  ([../frontend/design-system.md](../frontend/design-system.md)).
- Comments explain the why, not the what. No dead code and no commented-out code.
- SPDX header in code files, once the license is defined
  ([ADR-007](../architecture/decisions/ADR-007-project-license.md)).

## Commits

Conventional Commits format, in English, imperative mood:

```
<type>(<scope>): <summary of up to 72 characters>

<optional body: what changed and why>

Task: NNN
```

- Types: `feat`, `fix`, `docs`, `test`, `refactor`, `perf`, `build`, `ci`, `chore`.
- Scope: module or area (`sdr-hal`, `dsp`, `api`, `frontend`, `docs`, `tasks`…).
- One commit covers one subject. Refactoring is not mixed with features.
- The text describes the technical change only. No references to automated tools, no co-authorship
  lines or tool-generated signatures (section 7 of `AGENTS.md`).
- Never commit secrets, local configuration files, databases or IQ recordings.

## Branches

- `main` is the main branch and must remain sound: nothing gets in with an unjustified failure in
  the mandatory tests.
- Work happens in one branch per task: `task/NNN-short-title`. Integration through pull request with
  CI approved, once the remote repository and CI exist.

## Dependencies

Before adding a dependency, evaluate and record in the task:

1. License (compatible with [../compliance/licensing.md](../compliance/licensing.md)).
2. Maintenance (recent activity, maintainers).
3. Maturity (stable version, adoption).
4. Known vulnerabilities.
5. Performance and memory consumption.
6. Compatibility with Linux ARM64, Linux x86_64 and Windows x86_64.

Versions are pinned; `Cargo.lock` and `package-lock.json` are committed; updates happen in a
dedicated task. Prefer the standard library and what is already in the project. A mature library is
not reimplemented without a technical reason; an abandoned library is not adopted.

## Refactoring

Before refactoring, answer in the task:

1. Which concrete problem will be solved?
2. What is the impact?
3. Is there a smaller solution?
4. Which modules will be affected?
5. Which tests protect the change?
6. Is the refactoring really necessary?

Mandatory strategies: localized changes; stable interfaces; documented contracts; regression tests;
gradual migrations; feature flags when appropriate; schema versioning; diff review; mandatory CI.

## Contracts

A change to a public trait, the REST/WebSocket API, the JSON schema, the SQLite schema or plugin
metadata requires: a survey of the consumers, a new version when incompatible, a migration and an
update of the contract document in the same change.

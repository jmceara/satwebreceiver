# Development standards

Rules for code, commits and dependencies. Tool configuration: [tooling.md](tooling.md). Commands:
[build.md](build.md).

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
- SPDX header on the first line of every code file
  ([ADR-007](../architecture/decisions/ADR-007-project-license.md), text in `LICENSE`):
  `SPDX-License-Identifier: GPL-3.0-or-later` — `//` in Rust and TypeScript, `/* */` in CSS, `#` in
  TOML, YAML, Python and shell (after a shebang line), `<!-- -->` in HTML. JSON and Markdown carry
  none. Files with third-party code add the origin lines of
  [licensing](../compliance/licensing.md#procedure-for-reusing-code).

## Naming and organization

- Rust: `snake_case` for functions, modules and files; `UpperCamelCase` for types and traits;
  `SCREAMING_SNAKE_CASE` for constants. Crates are named `swr-<module>`.
- TypeScript: `camelCase` values, `PascalCase` components and types; one component per file named
  after it; CSS classes in `kebab-case`.
- A crate has `src/lib.rs` (public surface, re-exports), one module per responsibility, `error.rs`
  for its error type, unit tests in the module (`#[cfg(test)]`) and integration tests in `tests/`.
  Keep the public surface small; everything else is `pub(crate)`.

## Errors

One `thiserror` enum per module, with context in each variant; callers add context with `?` and
`map_err`. Example:

```rust
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("cannot read configuration file {path}")]
    Read { path: PathBuf, #[source] source: std::io::Error },
    #[error("invalid value for `{key}`: {reason}")]
    Invalid { key: &'static str, reason: String },
}
```

Each module error converts into the common `swr_core::Error` at the public boundary, through a
`From` implementation that chooses the stable code, the class and the safe operator message and keeps
the original error as the cause (real example: `crates/swr-config/src/error.rs`):

```rust
impl From<ConfigError> for swr_core::Error {
    fn from(error: ConfigError) -> Self {
        swr_core::Error::new("config", error.code(), error.class(), error.safe_message())
            .with_source(error)
    }
}
```

Rules: the operator message is fixed English text with no path, identifier or secret; paths and
internal detail go in `with_detail` or in the cause, which only the log reads; values that are
secret are wrapped in `swr_core::Sensitive`; codes are `<module>.<snake_case_name>`, listed in the
crate's `ERROR_CODES` and never reused (a workspace test checks uniqueness); no `unwrap`, `expect`,
`panic!` or `dbg!` outside tests (workspace lints); `anyhow`-style catch-all errors are not used in
library crates. Code on the critical reception paths does not create errors: it counts them and the
count is reported outside the path.

## `unsafe`

Denied by the workspace lint. Allowed only in FFI bindings and measured hot spots, with a local
`#[allow(unsafe_code)]`, a `// SAFETY:` comment stating the invariant, a test, and a mention in the
task. Safe abstractions wrap it; callers never see `unsafe`.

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
- Line endings: text files are LF in the index and in the working copy (`.gitattributes` `* text=auto eol=lf`,
  `.editorconfig`); a file saved as CRLF is normalised, in a commit of its own with no content change.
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

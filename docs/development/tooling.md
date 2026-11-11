# Tooling configuration

Concrete configuration of the verification tools. Rules they enforce:
[standards.md](standards.md). Versions: [dependencies.md](dependencies.md).

## Rust files at the repository root

| File | Purpose | Deviation from the default |
|---|---|---|
| `rust-toolchain.toml` | Stable channel with `rustfmt` and `clippy`, minimal profile | None. MSRV 1.95 is enforced by `rust-version` and checked in CI |
| `rustfmt.toml` | Formatting | `max_width = 100` stated explicitly, edition 2024 |
| `clippy.toml` | Thresholds | `unwrap`/`expect`/`panic` allowed inside tests only |
| `deny.toml` | Licenses, advisories, bans, sources | License allow-list limited to the permissive set in [licensing](../compliance/licensing.md) plus GPL-3.0-or-later; wildcard versions denied except path references to workspace members (`allow-wildcard-paths`, because the crates are not published); unknown registries and git sources denied |

## Workspace lint policy

The workspace `Cargo.toml` (created in Phase 1) carries this table; each member crate opts in with
`[lints] workspace = true`.

```toml
[workspace.lints.rust]
unsafe_code = "deny"            # allowed per module with #[allow] + // SAFETY: (see standards)
missing_docs = "warn"
unused_must_use = "deny"

[workspace.lints.clippy]
all = { level = "deny", priority = -1 }
pedantic = { level = "warn", priority = -1 }
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"
dbg_macro = "deny"
todo = "deny"
print_stdout = "warn"           # use tracing
module_name_repetitions = "allow"   # noisy pedantic lint
missing_errors_doc = "allow"        # errors are documented on the error types
```

CI runs `cargo clippy --workspace --all-targets -- -D warnings`, so warnings fail the build.

## Frontend reference (created with the frontend project, Phase 2)

TypeScript (`tsconfig.json` `compilerOptions`): `strict`, `noUncheckedIndexedAccess`,
`noImplicitOverride`, `noFallthroughCasesInSwitch`, `exactOptionalPropertyTypes`,
`verbatimModuleSyntax`, `isolatedModules`, `types: ["vite/client"]`.

ESLint (flat config): `@eslint/js` recommended, `typescript-eslint` `strictTypeChecked` and
`stylisticTypeChecked`, `eslint-plugin-react-hooks` recommended; `no-explicit-any`,
`no-non-null-assertion` and `consistent-type-imports` as errors; `--max-warnings 0`. Prettier:
`printWidth` 100, double quotes, trailing commas `all`.

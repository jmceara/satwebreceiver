# Build, verification and tests

Commands run from the repository root once the Cargo workspace exists (Phase 1). Configuration:
[tooling.md](tooling.md). Test policy: [testing.md](testing.md).

| Goal | Command |
|---|---|
| Format check | `cargo fmt --all --check` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Build | `cargo build --workspace` (add `--release` for distribution) |
| Tests | `cargo test --workspace` |
| Licenses, advisories, bans, sources | `cargo deny check` |
| Documentation links, anchors and indexes | `python3 scripts/check-docs.py` (`python` on Windows); works today |
| Frontend (Phase 2) | `npm ci`, `npm run lint`, `npm run typecheck`, `npm test`, `npm run build` |

Hardware tests are separate and marked; they are not part of the default commands
([testing.md](testing.md#rust-test-conventions)). Before committing run, at least, format check,
lint, tests and the documentation check. CI runs the same commands ([ci.md](ci.md)).

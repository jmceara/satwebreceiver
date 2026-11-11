# Build, verification and tests

Commands run from the repository root. Configuration:
[tooling.md](tooling.md). Test policy: [testing.md](testing.md).

| Goal | Command |
|---|---|
| Format check | `cargo fmt --all --check` |
| Lint | `cargo clippy --workspace --all-targets -- -D warnings` |
| Build | `cargo build --workspace --locked` (add `--release` for the release profile) |
| Tests | `cargo test --workspace` |
| Licenses, advisories, bans, sources | `cargo deny check` |
| Documentation links, anchors and indexes | `python3 scripts/check-docs.py` (`python` on Windows); works today |
| Frontend (Phase 2) | `npm ci`, `npm run lint`, `npm run typecheck`, `npm test`, `npm run build` |

Hardware tests are separate and marked; they are not part of the default commands
([testing.md](testing.md#rust-test-conventions)). Before committing run, at least, format check,
lint, tests and the documentation check. CI runs the same commands ([ci.md](ci.md)).

## Profiles

Defined in the root `Cargo.toml`. Panic strategy is `unwind` in both: a failure in a later stage must
be isolated without stopping acquisition ([data-flow](../architecture/data-flow.md), rule 8); changing
it requires an ADR.

| Profile | Settings | Reason |
|---|---|---|
| `dev` | `opt-level 0`, `debug = "line-tables-only"`, debug assertions and overflow checks on | Fast compilation; backtraces with line numbers |
| `release` | `opt-level 3`, `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, no debug info, `incremental = false` | Speed of the DSP paths; smaller binary; deterministic output. Thin LTO keeps link time acceptable on a Raspberry Pi |

Measured on Windows x86_64, Rust 1.99.1, 2026-11-11 (skeleton of 8 crates, no dependencies; these
numbers say nothing about the final application and must be re-measured when real code exists):
clean release build about 4 s, binary 126,976 bytes; dev binary 141,824 bytes. Alternatives
(`lto = "fat"`, other codegen units) were not compared yet: there is no workload to justify them
(task 132 owns optimization).

## Feature flags

- One Cargo feature per SDR driver, declared in `swr-sdr-hal` and forwarded by `crates/app` when those
  crates exist. Drivers: RTL-SDR, Airspy, Airspy Mini, PlutoSDR, optional SoapySDR.
- Names are lowercase, hyphen-separated and prefixed by the area: `sdr-<driver>` (for example
  `sdr-rtlsdr`).
- Features are additive and never change the behavior of another feature. A build with no driver
  feature is valid; the interface then shows the drivers as `Unsupported`.
- No feature exists yet; each driver task creates its own.

## Targets

Tier information from the Rust platform support page (https://doc.rust-lang.org/rustc/platform-support.html,
read 2026-11-11): all three targets are Tier 1 with host tools.

| Platform | Target triple | Notes |
|---|---|---|
| Linux x86_64 | `x86_64-unknown-linux-gnu` | Build tools per [setup.md](setup.md) |
| Linux ARM64 (Raspberry Pi 3/4/5 with a 64-bit OS) | `aarch64-unknown-linux-gnu` | Native build on ARM64, or cross build |
| Windows x86_64 | `x86_64-pc-windows-msvc` | Visual Studio Build Tools; native build |

Commands (identical on every host; `--locked` makes a stale `Cargo.lock` an error):

```bash
cargo build --workspace --locked                      # dev profile, host platform
cargo build --workspace --release --locked            # release profile, host platform
rustup target add aarch64-unknown-linux-gnu
cargo build --release --locked --target aarch64-unknown-linux-gnu   # needs an ARM64 linker
```

For the ARM64 cross build from an x86_64 Linux host install a cross linker (Debian/Ubuntu:
`gcc-aarch64-linux-gnu`) and set `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc`.
These Linux steps are not verified yet. Compiling for a target is not a support declaration; support
is declared only after the tests of Phase 13.

## Reproducible builds

`Cargo.lock` is committed and CI builds with `--locked`; the toolchain is pinned by
`rust-toolchain.toml`; the version string comes from the package version. On Windows MSVC the linker
embeds a build-dependent timestamp and debug GUID; `.cargo/config.toml` passes `/Brepro` for
`x86_64-pc-windows-msvc` to remove it. Without it two clean release builds differed in 19 bytes.
Checked on Windows x86_64: two clean release builds are byte-identical (SHA-256 `2313123e...`).
Linux reproducibility was not checked. Note that `RUSTFLAGS` in the environment replaces the
`rustflags` of `.cargo/config.toml`.

## Verification status of this document

| Item | Result |
|---|---|
| `dev` and `release` builds with `--locked`, Windows x86_64 | Executed, passed |
| `--locked` with an out-of-date `Cargo.lock` | Executed: build fails as expected |
| `cargo check --target aarch64-unknown-linux-gnu` from Windows | Executed, passed (type check only) |
| ARM64 release link | Blocked: no ARM64 linker on the development machine |
| Linux x86_64 builds | Not executed: no machine in this session |
| CI run | Not executed: the repository has no remote yet |

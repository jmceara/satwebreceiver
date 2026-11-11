# Environment setup

Prepare a development machine. Versions: [dependencies.md](dependencies.md). Commands after
setup: [build.md](build.md).

**Verification status.** Only the Windows x86_64 steps were exercised in practice (2026-11-10).
Linux x86_64 and Linux ARM64 steps follow the standard tool documentation and are **not verified**
on those systems yet; native verification happens in tasks 013 and 018.

## Common

1. Install Git.
2. Install `rustup`, then in the repository run `rustup show`: `rust-toolchain.toml` installs
   stable with `rustfmt` and `clippy`.
3. Install Node.js 24 LTS (npm 11 is bundled).
4. Install the Rust tools: `cargo install cargo-deny --locked` (licenses, advisories).
5. Enable the commit template: `git config commit.template .gitmessage`.

## Windows x86_64 (verified)

Install Visual Studio 2022 Build Tools 17.14 with the "Desktop development with C++" workload (MSVC
and Windows SDK), required by `rusqlite` bundled SQLite. Use PowerShell or Git Bash.

## Linux x86_64 (not verified)

Debian/Ubuntu: `sudo apt install build-essential pkg-config git curl`. Other distributions: a C
compiler (GCC or Clang), `make`, `pkg-config`.

## Linux ARM64, Raspberry Pi 3/4/5 (not verified)

64-bit operating system required. Same packages as Linux x86_64. Prefer building on a faster
machine or in CI; a native build on a Pi 3 is slow and memory-limited. SDR driver packages are added
in Phase 4.

// SPDX-License-Identifier: GPL-3.0-or-later

//! The security test suite (task 125): the endpoint matrix derived from the route registry, the
//! fuzzing of the API inputs, the abuse tests and the secret-leakage scan. Run it with
//! `cargo test -p swr-api --test security`; what it covers and how its results are recorded:
//! `docs/security/security-tests.md`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::expect_used,
    clippy::print_stdout,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::too_many_lines
)]

mod abuse;
mod alerts;
mod api_fuzz;
mod common;
mod leakage;
mod matrix;

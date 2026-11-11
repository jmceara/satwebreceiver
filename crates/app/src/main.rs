// SPDX-License-Identifier: GPL-3.0-or-later

//! `SatWebReceiver` application binary.

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let line = format!("{} {}", swr_core::APP_NAME, swr_core::APP_VERSION);
    match writeln!(std::io::stdout(), "{line}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! `SatWebReceiver` application binary.

mod args;
mod datadir;
mod exit;
mod lifecycle;
mod modules;
mod run;
mod signals;

use std::process::ExitCode;

fn main() -> ExitCode {
    ExitCode::from(run::run(std::env::args_os().skip(1)).code())
}

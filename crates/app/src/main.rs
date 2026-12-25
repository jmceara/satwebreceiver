// SPDX-License-Identifier: GPL-3.0-or-later

//! `SatWebReceiver` application binary.

mod account;
mod alerts;
mod args;
mod auth;
mod backup;
mod bulletin_worker;
mod bulletins;
mod chain;
mod check;
mod constellation;
mod database;
mod datadir;
mod downgrade;
mod exit;
mod file_audit;
mod goes_hrit;
mod images;
mod instances;
mod lifecycle;
mod meteor_link;
mod meteor_lrpt;
mod modules;
mod orbital;
mod outbound;
mod panic_hook;
mod pass_gate;
mod pipeline_metrics;
mod pipelines;
mod preferences_sweep;
mod plugins;
mod products;
mod quality_history;
mod reception_history;
mod reception_metrics;
mod recording;
mod recovery;
mod recovery_pipelines;
mod remote_sources;
mod retention;
mod run;
#[cfg(windows)]
mod service;
mod signals;
mod smtp;
mod snr;
mod spectrum;
mod storage_log;
mod text_index;
mod thread_log;
mod tuning;
mod version;

use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;

/// Runs `f`; a panic that reaches the top level becomes the fatal exit status.
fn guarded(f: impl FnOnce() -> exit::ExitStatus) -> exit::ExitStatus {
    panic::catch_unwind(AssertUnwindSafe(f)).unwrap_or(exit::ExitStatus::Fatal)
}

fn main() -> ExitCode {
    panic_hook::install();
    let status = guarded(|| run::run(std::env::args_os().skip(1)));
    ExitCode::from(status.code())
}

#[cfg(test)]
#[path = "../build_support/counter.rs"]
mod build_counter;

#[cfg(test)]
#[path = "../build_support/revision.rs"]
mod build_revision;

#[cfg(test)]
#[path = "../build_support/version_resource.rs"]
mod build_version_resource;

#[cfg(test)]
mod tests {
    use super::*;
    use exit::ExitStatus;

    #[test]
    fn panic_at_top_level_maps_to_the_fatal_exit_code() {
        let status = guarded(|| {
            panic!("deliberate test panic");
        });
        assert_eq!(status, ExitStatus::Fatal);
        assert_ne!(status.code(), 0);
    }

    #[test]
    fn normal_status_passes_through() {
        assert_eq!(guarded(|| ExitStatus::Usage), ExitStatus::Usage);
    }
}

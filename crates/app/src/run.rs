// SPDX-License-Identifier: GPL-3.0-or-later

//! Composition root: the only place that creates and connects the modules.
//!
//! Startup order: arguments, logging, banner, data directory, configuration (task 017), services,
//! ready, wait for shutdown. Shutdown stops the services in the reverse order.

use std::ffi::OsString;
use std::io::Write;
use std::time::Duration;

use swr_core::{Service, ShutdownSignal};

use crate::args::{self, Command, Options, USAGE};
use crate::datadir::{self, Paths};
use crate::exit::ExitStatus;
use crate::lifecycle::{Lifecycle, StopOutcome};
use crate::modules;
use crate::signals::Terminator;

/// Maximum time to stop all services after a termination signal.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(15);
/// Maximum time to wind the runtime down after the services stopped.
const RUNTIME_GRACE: Duration = Duration::from_secs(1);
/// Blocking pool limit until the performance profiles of task 153 exist
/// (`docs/architecture/threading.md`).
const BLOCKING_THREADS: usize = 32;

/// Runs the process for the given arguments (without the program name).
pub fn run<I>(args: I) -> ExitStatus
where
    I: IntoIterator<Item = OsString>,
{
    match args::parse(args) {
        Err(error) => {
            let _ = writeln!(std::io::stderr(), "error: {error}\n\n{USAGE}");
            ExitStatus::Usage
        }
        Ok(Command::Version) => {
            let _ = writeln!(
                std::io::stdout(),
                "{} {}",
                swr_core::APP_NAME,
                swr_core::APP_VERSION
            );
            ExitStatus::Success
        }
        Ok(Command::Help) => {
            let _ = writeln!(std::io::stdout(), "{USAGE}");
            ExitStatus::Success
        }
        Ok(Command::Run(options)) => serve(&options),
    }
}

fn serve(options: &Options) -> ExitStatus {
    if let Err(error) = swr_logging::init() {
        let _ = writeln!(
            std::io::stderr(),
            "error: cannot initialize logging: {error}"
        );
        return ExitStatus::Fatal;
    }
    let paths = match datadir::resolve(options.data_dir.as_deref(), options.config.as_deref()) {
        Ok(paths) => paths,
        Err(error) => {
            tracing::error!(%error, "cannot resolve the configured paths");
            return ExitStatus::Startup;
        }
    };
    banner(&paths);
    if let Err(error) = datadir::prepare(&paths.data_dir) {
        tracing::error!(%error, "data directory is not usable");
        return ExitStatus::Startup;
    }
    let runtime = match build_runtime() {
        Ok(runtime) => runtime,
        Err(error) => {
            tracing::error!(%error, "cannot start the asynchronous runtime");
            return ExitStatus::Startup;
        }
    };
    let status = runtime.block_on(supervise());
    runtime.shutdown_timeout(RUNTIME_GRACE);
    status
}

fn banner(paths: &Paths) {
    tracing::info!(
        name = swr_core::APP_NAME,
        version = swr_core::APP_VERSION,
        os = std::env::consts::OS,
        arch = std::env::consts::ARCH,
        pid = std::process::id(),
        config = %paths.config.display(),
        data_dir = %paths.data_dir.display(),
        "starting"
    );
    for module in modules::descriptors() {
        tracing::info!(
            module = module.id(),
            layer = module.layer(),
            state = module.state().name(),
            "module"
        );
    }
}

/// Worker threads: `min(4, logical cores / 2)`, at least 1 (`docs/architecture/threading.md`).
fn worker_threads() -> usize {
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    (cores / 2).clamp(1, 4)
}

fn build_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(worker_threads())
        .max_blocking_threads(BLOCKING_THREADS)
        .thread_name("swr-tokio")
        .enable_time()
        .build()
}

/// Services in startup order. None exists yet: each module task adds its service here.
fn services() -> Vec<Box<dyn Service>> {
    Vec::new()
}

async fn supervise() -> ExitStatus {
    let mut terminator = match Terminator::install() {
        Ok(terminator) => terminator,
        Err(error) => {
            tracing::error!(%error, "cannot register the termination signal handlers");
            return ExitStatus::Startup;
        }
    };
    let shutdown = ShutdownSignal::new();
    // Configuration loading is filled by task 017 at this point of the sequence.
    let mut lifecycle = Lifecycle::new(services());
    if let Err(failure) = lifecycle.start(&shutdown, SHUTDOWN_TIMEOUT) {
        tracing::error!(
            service = failure.service,
            message = failure.message,
            rollback = ?failure.rollback,
            "service failed to start"
        );
        return ExitStatus::Startup;
    }
    tracing::info!("ready");

    let reason = terminator.wait().await;
    tracing::info!(reason, "termination requested, stopping");
    shutdown.trigger();
    let stopping = tokio::task::spawn_blocking(move || lifecycle.stop(SHUTDOWN_TIMEOUT));
    let status = tokio::select! {
        outcome = stopping => match outcome {
            Ok(StopOutcome::Clean) => ExitStatus::Success,
            Ok(StopOutcome::TimedOut(service)) => {
                tracing::error!(service, "shutdown timed out");
                ExitStatus::ShutdownForced
            }
            Err(error) => {
                tracing::error!(%error, "shutdown task failed");
                ExitStatus::Fatal
            }
        },
        second = terminator.wait() => {
            tracing::error!(signal = second, "second termination signal, forcing exit");
            ExitStatus::ShutdownForced
        }
    };
    tracing::info!(reason, exit_code = status.code(), "stopped");
    status
}

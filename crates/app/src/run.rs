// SPDX-License-Identifier: GPL-3.0-or-later

//! Composition root: the only place that creates and connects the modules.
//!
//! Startup order: arguments, logging, banner, data directory, configuration (task 017), services,
//! ready, wait for shutdown. Shutdown stops the services in the reverse order.

use std::ffi::OsString;
use std::io::Write;
use std::time::Duration;

use swr_core::{Service, ShutdownSignal};
use swr_logging::LogSettings;

use crate::args::{self, Command, Options, USAGE};
use crate::datadir::{self, Paths};
use crate::exit::ExitStatus;
use crate::lifecycle::{Lifecycle, StopOutcome};
use crate::modules;
use crate::signals::Terminator;

/// Directory of the log files, inside the data directory.
const LOG_DIR: &str = "logs";
/// Maximum time to write the pending log entries at the end.
const LOG_FLUSH_TIMEOUT: Duration = Duration::from_secs(5);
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
    let paths = match datadir::resolve(options.data_dir.as_deref(), options.config.as_deref()) {
        Ok(paths) => paths,
        Err(error) => {
            return startup_failure(&format!("cannot resolve the configured paths: {error}"));
        }
    };
    if let Err(error) = datadir::prepare(&paths.data_dir) {
        return startup_failure(&format!("data directory is not usable: {error}"));
    }
    let settings = LogSettings {
        directory: Some(paths.data_dir.join(LOG_DIR)),
        ..LogSettings::default()
    };
    let logging = match swr_logging::init(settings) {
        Ok(handle) => handle,
        Err(error) => {
            let _ = writeln!(
                std::io::stderr(),
                "error: cannot initialize logging: {error}"
            );
            return ExitStatus::Fatal;
        }
    };
    let status = start(&paths);
    if !logging.shutdown(LOG_FLUSH_TIMEOUT) {
        let _ = writeln!(std::io::stderr(), "error: log writer did not stop in time");
    }
    status
}

/// Failure before logging exists: the message goes to standard error.
fn startup_failure(message: &str) -> ExitStatus {
    let _ = writeln!(std::io::stderr(), "error: {message}");
    ExitStatus::Startup
}

fn start(paths: &Paths) -> ExitStatus {
    banner(paths);
    let runtime = match build_runtime() {
        Ok(runtime) => runtime,
        Err(error) => {
            swr_logging::system!(error, %error, "cannot start the asynchronous runtime");
            return ExitStatus::Startup;
        }
    };
    let status = runtime.block_on(supervise());
    runtime.shutdown_timeout(RUNTIME_GRACE);
    status
}

fn banner(paths: &Paths) {
    swr_logging::system!(info,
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
        swr_logging::system!(
            info,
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
            swr_logging::system!(error, %error, "cannot register the termination signal handlers");
            return ExitStatus::Startup;
        }
    };
    let shutdown = ShutdownSignal::new();
    // Configuration loading is filled by task 017 at this point of the sequence.
    let mut lifecycle = Lifecycle::new(services());
    if let Err(failure) = lifecycle.start(&shutdown, SHUTDOWN_TIMEOUT) {
        swr_logging::system!(error,
            service = failure.service,
            message = failure.message,
            rollback = ?failure.rollback,
            "service failed to start"
        );
        return ExitStatus::Startup;
    }
    swr_logging::system!(info, "ready");

    let reason = terminator.wait().await;
    swr_logging::system!(info, reason, "termination requested, stopping");
    shutdown.trigger();
    let stopping = tokio::task::spawn_blocking(move || lifecycle.stop(SHUTDOWN_TIMEOUT));
    let status = tokio::select! {
        outcome = stopping => match outcome {
            Ok(StopOutcome::Clean) => ExitStatus::Success,
            Ok(StopOutcome::TimedOut(service)) => {
                swr_logging::system!(error, service, "shutdown timed out");
                ExitStatus::ShutdownForced
            }
            Err(error) => {
                swr_logging::system!(error, %error, "shutdown task failed");
                ExitStatus::Fatal
            }
        },
        second = terminator.wait() => {
            swr_logging::system!(error, signal = second, "second termination signal, forcing exit");
            ExitStatus::ShutdownForced
        }
    };
    swr_logging::system!(info, reason, exit_code = status.code(), "stopped");
    status
}

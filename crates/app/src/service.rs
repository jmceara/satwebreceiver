// SPDX-License-Identifier: GPL-3.0-or-later

//! The station as a Windows service (task 140): `--service`, started by the service control
//! manager and never by hand. The run is the same as on a console; only the stop request comes
//! from the manager, through [`stop_requested`].

use std::sync::OnceLock;
use std::sync::mpsc;
use std::time::Duration;

use tokio::sync::Notify;
use windows_service::service::{
    ServiceControl, ServiceControlAccept, ServiceExitCode, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::{define_windows_service, service_dispatcher};

use crate::args::Options;
use crate::exit::ExitStatus;

/// Name of the service, as the installer registers it.
const NAME: &str = "SatWebReceiver";
/// How long the manager is asked to wait for the stop (longer than the shutdown sequence).
const STOP_HINT: Duration = Duration::from_secs(25);

static OPTIONS: OnceLock<Options> = OnceLock::new();
static STOP: Notify = Notify::const_new();

/// Completes when the service manager asks for the stop; never on a console run. A request made
/// before anybody waits is kept.
pub async fn stop_requested() {
    STOP.notified().await;
}

define_windows_service!(ffi_service_main, service_main);

/// Hands the process to the service manager; returns when the service has stopped.
pub fn run(options: Options) -> ExitStatus {
    let _ = OPTIONS.set(options);
    match service_dispatcher::start(NAME, ffi_service_main) {
        Ok(()) => ExitStatus::Success,
        Err(error) => {
            eprintln!(
                "error: --service is only for the Windows service manager ({error}); start the station without it"
            );
            ExitStatus::Usage
        }
    }
}

fn status(state: ServiceState, exit: ExitStatus) -> ServiceStatus {
    ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: state,
        controls_accepted: if state == ServiceState::Running {
            ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
        } else {
            ServiceControlAccept::empty()
        },
        exit_code: match exit {
            ExitStatus::Success => ServiceExitCode::Win32(0),
            other => ServiceExitCode::ServiceSpecific(u32::from(other.code())),
        },
        checkpoint: 0,
        wait_hint: if state == ServiceState::StopPending {
            STOP_HINT
        } else {
            Duration::ZERO
        },
        process_id: None,
    }
}

fn service_main(_arguments: Vec<std::ffi::OsString>) {
    let (stopping, stopped) = mpsc::channel();
    let handler = move |control| match control {
        ServiceControl::Stop | ServiceControl::Shutdown => {
            let _ = stopping.send(());
            STOP.notify_one();
            ServiceControlHandlerResult::NoError
        }
        ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
        _ => ServiceControlHandlerResult::NotImplemented,
    };
    // Without a handler the manager cannot stop the station, so it does not start.
    let Ok(handle) = service_control_handler::register(NAME, handler) else {
        return;
    };
    // Running from the first moment: a start that fails is reported by the exit code.
    let _ = handle.set_service_status(status(ServiceState::Running, ExitStatus::Success));
    std::thread::spawn(move || {
        if stopped.recv().is_ok() {
            let _ =
                handle.set_service_status(status(ServiceState::StopPending, ExitStatus::Success));
        }
    });
    let options = OPTIONS.get().cloned().unwrap_or_default();
    let exit =
        std::panic::catch_unwind(|| crate::run::serve(&options)).unwrap_or(ExitStatus::Fatal);
    let _ = handle.set_service_status(status(ServiceState::Stopped, exit));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failed_start_reaches_the_service_manager_as_its_exit_code() {
        let failed = status(ServiceState::Stopped, ExitStatus::Startup);
        assert_eq!(failed.exit_code, ServiceExitCode::ServiceSpecific(4));
        assert!(failed.controls_accepted.is_empty());
        let clean = status(ServiceState::Stopped, ExitStatus::Success);
        assert_eq!(clean.exit_code, ServiceExitCode::Win32(0));
        assert!(
            status(ServiceState::Running, ExitStatus::Success)
                .controls_accepted
                .contains(ServiceControlAccept::STOP)
        );
    }
}

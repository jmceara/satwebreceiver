// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared helpers for the process-level tests: run the built binary in a temporary data
//! directory, detect readiness from its output, request termination like an operator would and
//! collect the result. Every wait is bounded. [`reference_sets`]: the GOES HRIT reference data
//! sets and the replay of their IQ recordings.

// Not every test file uses every helper; helpers outside `#[test]` functions may expect and panic.
#![allow(dead_code, unused_imports, clippy::expect_used, clippy::panic)]

pub mod chain_checks;
pub mod reference_sets;

use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Longest wait for the readiness line.
pub const READY_TIMEOUT: Duration = Duration::from_secs(120);
/// Longest wait for the process to exit after a termination request.
pub const STOP_TIMEOUT: Duration = Duration::from_secs(120);

/// Result of a finished run.
pub struct Outcome {
    /// Exit status.
    pub status: ExitStatus,
    /// Everything written to standard output.
    pub stdout: String,
}

/// A running application process.
pub struct Running {
    /// Port the application was told to listen on.
    pub port: u16,
    child: Child,
    lines: Receiver<String>,
    reader: Option<JoinHandle<()>>,
    seen: Vec<String>,
}

/// Command for the built binary with the project environment variables removed.
pub fn command() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_satwebreceiver"));
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("SATWEBRECEIVER_") {
            command.env_remove(name);
        }
    }
    command
}

/// A TCP port on the loopback interface that is free now. Another program could take it before
/// the application does, which is rare enough for tests.
pub fn free_port() -> u16 {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port exists");
    listener.local_addr().expect("local address").port()
}

/// Starts the application with the given data directory and extra environment variables. Unless
/// the caller gives `SATWEBRECEIVER_NETWORK_PORT`, the application listens on a free port.
pub fn start(data_dir: &Path, env: &[(&str, &str)]) -> Running {
    let mut command = command();
    let port = env
        .iter()
        .find(|(name, _)| *name == "SATWEBRECEIVER_NETWORK_PORT")
        .map_or_else(free_port, |(_, value)| {
            value.parse().expect("a numeric port")
        });
    command
        .arg("--data-dir")
        .arg(data_dir)
        .env("SATWEBRECEIVER_NETWORK_PORT", port.to_string())
        .envs(env.iter().copied())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .stdin(Stdio::null());
    new_process_group(&mut command);
    let mut child = command.spawn().expect("the binary starts");
    let stdout = child.stdout.take().expect("stdout is piped");
    let (sender, lines) = mpsc::channel();
    let reader = thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if sender.send(line).is_err() {
                break;
            }
        }
    });
    Running {
        port,
        child,
        lines,
        reader: Some(reader),
        seen: Vec::new(),
    }
}

impl Running {
    /// Waits until a line contains `needle`, up to `timeout`.
    pub fn wait_for(&mut self, needle: &str, timeout: Duration) {
        let deadline = Instant::now() + timeout;
        while Instant::now() < deadline {
            let left = deadline.saturating_duration_since(Instant::now());
            match self
                .lines
                .recv_timeout(left.min(Duration::from_millis(200)))
            {
                Ok(line) => {
                    let found = line.contains(needle);
                    self.seen.push(line);
                    if found {
                        return;
                    }
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        let _ = self.child.kill();
        panic!(
            "no line containing {needle:?} within {timeout:?}; output so far:\n{}",
            self.seen.join("\n")
        );
    }

    /// Ends the process abruptly, as a crash or a power cut would (no shutdown sequence runs),
    /// and returns the output.
    pub fn kill(mut self) -> Outcome {
        let _ = self.child.kill();
        let status = self.child.wait().expect("wait succeeds");
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        self.seen.extend(self.lines.try_iter());
        Outcome {
            status,
            stdout: self.seen.join("\n"),
        }
    }

    /// Requests a clean stop as an operator would, waits for the exit and returns the output.
    pub fn terminate(mut self) -> Outcome {
        request_termination(&self.child);
        let deadline = Instant::now() + STOP_TIMEOUT;
        let status = loop {
            if let Some(status) = self.child.try_wait().expect("wait succeeds") {
                break status;
            }
            if Instant::now() >= deadline {
                let _ = self.child.kill();
                panic!("the process did not stop within {STOP_TIMEOUT:?}");
            }
            thread::sleep(Duration::from_millis(50));
        };
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
        self.seen.extend(self.lines.try_iter());
        Outcome {
            status,
            stdout: self.seen.join("\n"),
        }
    }
}

/// Path of the current log file inside a data directory.
pub fn log_file(data_dir: &Path) -> PathBuf {
    data_dir.join("logs").join("satwebreceiver.log")
}

#[cfg(unix)]
fn new_process_group(_command: &mut Command) {}

#[cfg(windows)]
fn new_process_group(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    command.creation_flags(CREATE_NEW_PROCESS_GROUP);
}

/// Linux: the terminate signal, as a service manager sends it.
#[cfg(unix)]
fn request_termination(child: &Child) {
    let status = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(status.success(), "kill -TERM failed");
}

/// Windows: a Ctrl+Break console event to the child's own process group, which the application
/// handles like the console events of an operator.
#[cfg(windows)]
#[allow(unsafe_code)]
fn request_termination(child: &Child) {
    const CTRL_BREAK_EVENT: u32 = 1;
    unsafe extern "system" {
        fn GenerateConsoleCtrlEvent(event: u32, process_group: u32) -> i32;
    }
    // SAFETY: plain Win32 call with integer arguments; the process group id is the child's
    // process id because it was created with CREATE_NEW_PROCESS_GROUP.
    let ok = unsafe { GenerateConsoleCtrlEvent(CTRL_BREAK_EVENT, child.id()) };
    assert_ne!(ok, 0, "GenerateConsoleCtrlEvent failed");
}

mod http;

pub use http::{http_get, http_post};

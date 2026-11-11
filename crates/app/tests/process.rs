// SPDX-License-Identifier: GPL-3.0-or-later

//! Process-level tests of the built `satwebreceiver` binary. Each test uses its own temporary
//! data directory and no fixed port.

mod common;

use std::fs;

use common::{READY_TIMEOUT, command, log_file, start};

const CONFIG_EXIT: i32 = 3;
const USAGE_EXIT: i32 = 2;

#[test]
fn starts_reports_ready_and_stops_cleanly() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0), "{}", outcome.stdout);
    assert!(outcome.stdout.contains("termination requested"));
    let log = fs::read_to_string(log_file(dir.path())).unwrap();
    assert!(log.contains(r#""message":"stopped""#), "{log}");
    assert!(log.contains(r#""message":"starting""#));
}

#[test]
fn without_a_configuration_file_the_defaults_are_used_and_logged() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0));
    assert!(
        outcome.stdout.contains("using defaults"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome
            .stdout
            .contains("key=network.listenAddress value=127.0.0.1 origin=default")
    );
    assert!(
        outcome
            .stdout
            .contains("key=network.port value=8787 origin=default")
    );
    assert!(!dir.path().join("satwebreceiver.json").exists());
}

#[test]
fn environment_override_is_reflected_in_the_effective_settings() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(dir.path(), &[("SATWEBRECEIVER_NETWORK_PORT", "9123")]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0));
    assert!(
        outcome
            .stdout
            .contains("key=network.port value=9123 origin=environment"),
        "{}",
        outcome.stdout
    );
}

#[test]
fn version_prints_name_and_the_four_part_version_with_revision() {
    let output = command().arg("--version").output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    let text = String::from_utf8(output.stdout).unwrap();
    let prefix = format!("SatWebReceiver {}.", env!("CARGO_PKG_VERSION"));
    let rest = text.trim().strip_prefix(&prefix).expect(&text);
    let (build, details) = rest.split_once(' ').expect(&text);
    assert!(build.parse::<u64>().is_ok(), "{text}");
    assert!(details.starts_with('(') && details.ends_with(')'), "{text}");
    assert!(
        details.contains("local") || details.contains("ci"),
        "{text}"
    );
}

#[test]
fn malformed_configuration_ends_with_the_config_exit_code_and_is_untouched() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("satwebreceiver.json");
    let content = b"{ \"network\": \n  {\"port\": }";
    fs::write(&file, content).unwrap();
    let output = command()
        .arg("--data-dir")
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(CONFIG_EXIT));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        stderr.contains("satwebreceiver.json") && stderr.contains("line 2"),
        "{stderr}"
    );
    assert_eq!(fs::read(&file).unwrap(), content);
    assert!(!dir.path().join("logs").exists());
}

#[test]
fn unknown_argument_ends_with_the_usage_exit_code() {
    let output = command().arg("--no-such-option").output().unwrap();
    assert_eq!(output.status.code(), Some(USAGE_EXIT));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("unknown argument") && stderr.contains("Usage:"));
}

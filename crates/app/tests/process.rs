// SPDX-License-Identifier: GPL-3.0-or-later

//! Process-level tests of the built `satwebreceiver` binary. Each test uses its own temporary
//! data directory and no fixed port.

mod common;

use std::fs;

use common::{READY_TIMEOUT, command, free_port, http_get, log_file, start};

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
    // The harness gives the application a free port through the environment; every other
    // setting stays at its default.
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
            .contains("key=network.allowUnauthenticatedRemote value=false origin=default"),
        "{}",
        outcome.stdout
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
fn a_malformed_configuration_is_preserved_and_the_station_starts_with_a_warning() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("satwebreceiver.json");
    let content = b"{ \"network\": \n  {\"port\": }";
    fs::write(&file, content).unwrap();
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0), "{}", outcome.stdout);
    assert!(
        outcome
            .stdout
            .contains("configuration recovered from an invalid file"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome.stdout.contains("line 2"),
        "the position is reported: {}",
        outcome.stdout
    );
    // The bad file is kept byte for byte; the defaults are in use and written as the main file.
    let preserved: Vec<_> = fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            p.file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("satwebreceiver.invalid-")
        })
        .collect();
    assert_eq!(preserved.len(), 1);
    assert_eq!(fs::read(&preserved[0]).unwrap(), content);
    let main: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(main["network"]["listenAddress"], "127.0.0.1");
    assert!(dir.path().join("satwebreceiver.recovery.json").exists());
    let log = fs::read_to_string(log_file(dir.path())).unwrap();
    assert!(
        log.contains("configuration recovery not acknowledged"),
        "{log}"
    );
}

#[test]
fn unknown_argument_ends_with_the_usage_exit_code() {
    let output = command().arg("--no-such-option").output().unwrap();
    assert_eq!(output.status.code(), Some(USAGE_EXIT));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("unknown argument") && stderr.contains("Usage:"));
}

#[test]
fn serves_the_api_on_the_configured_port_and_releases_it_on_stop() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);

    let info = http_get(app.port, "/api/v1/system/info").unwrap();
    assert_eq!(info.status, 200, "{}", info.head);
    let value: serde_json::Value = serde_json::from_str(&info.body).unwrap();
    assert_eq!(value["name"], "SatWebReceiver");
    assert_eq!(value["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(value["state"]["state"], "Running");
    assert_eq!(value["architecture"], std::env::consts::ARCH);
    assert!(value["uptimeSeconds"].is_u64());

    let unknown = http_get(app.port, "/api/v1/nothing").unwrap();
    assert_eq!(unknown.status, 404);
    let error: serde_json::Value = serde_json::from_str(&unknown.body).unwrap();
    assert_eq!(error["error"]["code"], "api.not_found");

    // The interface answers at the root: the page when the frontend was built, or the plain
    // explanation of a development build without it.
    let root = http_get(app.port, "/").unwrap();
    assert!(matches!(root.status, 200 | 503), "{}", root.head);

    let port = app.port;
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0), "{}", outcome.stdout);
    assert!(std::net::TcpStream::connect(("127.0.0.1", port)).is_err());
    let log = fs::read_to_string(log_file(dir.path())).unwrap();
    assert!(log.contains(r#""category":"Network""#), "{log}");
    assert!(log.contains(r#""message":"listening""#), "{log}");
    assert!(log.contains(r#""path":"/api/v1/nothing""#), "{log}");
}

#[test]
fn a_non_loopback_address_without_the_opt_in_ends_with_the_config_exit_code() {
    let dir = tempfile::tempdir().unwrap();
    let port = free_port().to_string();
    let output = command()
        .arg("--data-dir")
        .arg(dir.path())
        .env("SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS", "0.0.0.0")
        .env("SATWEBRECEIVER_NETWORK_PORT", &port)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(CONFIG_EXIT));
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("allowUnauthenticatedRemote"), "{stderr}");
    let log = fs::read_to_string(log_file(dir.path())).unwrap();
    assert!(log.contains(r#""category":"Security""#), "{log}");
    assert!(log.contains("listen address refused"), "{log}");
    assert!(std::net::TcpStream::connect(("127.0.0.1", port.parse().unwrap())).is_err());
}

#[test]
fn a_port_already_in_use_ends_with_the_startup_exit_code() {
    const STARTUP_EXIT: i32 = 4;
    let dir = tempfile::tempdir().unwrap();
    let holder = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = holder.local_addr().unwrap().port().to_string();
    let output = command()
        .arg("--data-dir")
        .arg(dir.path())
        .env("SATWEBRECEIVER_NETWORK_PORT", &port)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(STARTUP_EXIT));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("already in use"), "{stdout}");
    assert!(stdout.contains("service=swr-api"), "{stdout}");
}

#[test]
fn with_the_opt_in_the_state_is_a_warning_and_the_security_log_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(
        dir.path(),
        &[
            ("SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS", "0.0.0.0"),
            (
                "SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE",
                "true",
            ),
        ],
    );
    app.wait_for("[System] ready", READY_TIMEOUT);
    // A loopback client is inside the default allowed networks.
    let info = http_get(app.port, "/api/v1/system/info").unwrap();
    assert_eq!(info.status, 200, "{}", info.head);
    let value: serde_json::Value = serde_json::from_str(&info.body).unwrap();
    assert_eq!(value["state"]["state"], "Warning");
    assert_eq!(
        value["state"]["reason"]["code"],
        "network.unauthenticated_remote"
    );
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0), "{}", outcome.stdout);
    assert!(
        outcome.stdout.contains("[Security]")
            && outcome
                .stdout
                .contains("remote access without authentication"),
        "{}",
        outcome.stdout
    );
}

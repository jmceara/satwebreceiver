// SPDX-License-Identifier: GPL-3.0-or-later

//! Recovery after an unexpected shutdown (task 158), on the built binary: a process killed while
//! it runs (its database open, a product write and a configuration save left half done) is
//! detected at the next start, which verifies the configuration, the database and the files and
//! reports it through the API with the `Warning` state; a clean stop is never reported; a second
//! instance on the same data directory is refused.

#![allow(clippy::unwrap_used, clippy::panic)]

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::{READY_TIMEOUT, command, http_get, start};

const STARTUP_EXIT: i32 = 4;

fn get_json(port: u16, path: &str) -> serde_json::Value {
    let reply = http_get(port, path).unwrap();
    assert_eq!(reply.status, 200, "{}", reply.head);
    serde_json::from_str(&reply.body).unwrap()
}

/// The reports, once the recovery service has published them (shortly after `ready`).
fn reports_after_start(port: u16, expected: usize) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let value = get_json(port, "/api/v1/system/recovery");
        if value["reports"].as_array().unwrap().len() == expected || Instant::now() > deadline {
            return value;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_killed_process_is_detected_verified_and_reported_and_a_clean_stop_is_not() {
    let dir = tempfile::tempdir().unwrap();
    // A clean run: nothing to report.
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    assert_eq!(
        reports_after_start(app.port, 0)["reports"],
        serde_json::json!([])
    );
    assert_eq!(app.terminate().status.code(), Some(0));

    // A run killed while it works: the database is open, a product write and a configuration
    // save are left half done.
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    fs::create_dir_all(dir.path().join("tmp")).unwrap();
    fs::write(dir.path().join("tmp").join("7-1.part"), b"half a product").unwrap();
    fs::write(dir.path().join(".satwebreceiver.json.tmp-1-0"), b"{\"gen").unwrap();
    let killed = app.kill();
    assert_ne!(killed.status.code(), Some(0));

    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let value = reports_after_start(app.port, 1);
    let reports = value["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 1, "{value}");
    let report = &reports[0];
    let subjects: Vec<_> = report["checks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["subject"].as_str().unwrap(),
                c["outcome"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        subjects,
        [
            ("configuration", "passed"),
            ("database", "passed"),
            ("files", "recovered")
        ],
        "{report}"
    );
    assert_eq!(report["files"][0]["participant"], "products");
    assert_eq!(report["files"][0]["action"], "removed");
    assert_eq!(report["previousVersion"], env!("CARGO_PKG_VERSION"));
    assert_eq!(report["resume"]["decision"], "resumed");
    assert!(!dir.path().join("tmp").join("7-1.part").exists());
    assert!(!dir.path().join(".satwebreceiver.json.tmp-1-0").exists());
    let info = get_json(app.port, "/api/v1/system/info");
    assert_eq!(info["state"]["state"], "Warning", "{info}");
    assert_eq!(
        info["state"]["reason"]["code"],
        "system.unexpected_shutdown"
    );
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0));
    assert!(
        outcome
            .stdout
            .contains("the previous run ended unexpectedly"),
        "{}",
        outcome.stdout
    );

    // After a clean stop nothing new is detected; the report stays until it is acknowledged.
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    assert_eq!(
        reports_after_start(app.port, 1)["reports"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0));
    assert!(
        !outcome
            .stdout
            .contains("the previous run ended unexpectedly")
    );
}

#[test]
fn a_second_instance_on_the_same_data_directory_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let second = command()
        .arg("--data-dir")
        .arg(dir.path())
        .env(
            "SATWEBRECEIVER_NETWORK_PORT",
            common::free_port().to_string(),
        )
        .output()
        .unwrap();
    assert_eq!(second.status.code(), Some(STARTUP_EXIT));
    let error = String::from_utf8_lossy(&second.stderr);
    assert!(error.contains("another instance"), "{error}");
    // The running instance is untouched and stops cleanly; the next start is a clean one.
    assert_eq!(app.terminate().status.code(), Some(0));
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let outcome = app.terminate();
    assert!(
        !outcome
            .stdout
            .contains("the previous run ended unexpectedly")
    );
}

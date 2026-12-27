// SPDX-License-Identifier: GPL-3.0-or-later

//! Process-level tests of the built `satwebreceiver` binary. Each test uses its own temporary
//! data directory and no fixed port.

mod common;

use std::fs;

use common::{READY_TIMEOUT, command, http_get, log_file, start};

const USAGE_EXIT: i32 = 2;
const NEWER_DATA_EXIT: i32 = 6;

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
            .contains("key=network.listenAddress value=0.0.0.0 origin=default")
    );
    // The options of ADR-016 were removed by task 116.
    assert!(
        !outcome.stdout.contains("allowUnauthenticatedRemote"),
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
    assert_eq!(main["network"]["listenAddress"], "0.0.0.0");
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
fn a_port_already_in_use_ends_with_the_startup_exit_code() {
    const STARTUP_EXIT: i32 = 4;
    let dir = tempfile::tempdir().unwrap();
    let holder = std::net::TcpListener::bind(("0.0.0.0", 0)).unwrap();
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
fn a_non_loopback_address_without_an_administrator_is_served_as_configured() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(
        dir.path(),
        &[
            ("SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS", "0.0.0.0"),
            // Removed by task 116: ignored with a warning, it no longer opens anything.
            (
                "SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE",
                "true",
            ),
        ],
    );
    app.wait_for("[System] ready", READY_TIMEOUT);
    let info = http_get(app.port, "/api/v1/system/info").unwrap();
    assert_eq!(info.status, 200, "{}", info.head);
    let value: serde_json::Value = serde_json::from_str(&info.body).unwrap();
    assert_eq!(value["state"]["state"], "Running");
    let session = http_get(app.port, "/api/v1/auth/session").unwrap();
    let session: serde_json::Value = serde_json::from_str(&session.body).unwrap();
    assert_eq!(session["authenticationActive"], false);
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0), "{}", outcome.stdout);
    assert!(
        !outcome.stdout.contains("listening on loopback only"),
        "{}",
        outcome.stdout
    );
    assert!(
        outcome
            .stdout
            .contains("SATWEBRECEIVER_NETWORK_ALLOW_UNAUTHENTICATED_REMOTE ignored"),
        "{}",
        outcome.stdout
    );
    assert!(dir.path().join(swr_storage::db::CREDENTIAL_FILE).exists());
}

#[test]
fn create_admin_activates_authentication_and_the_password_stays_secret() {
    use std::io::Write as _;
    const PASSWORD: &str = "a process test password";
    let dir = tempfile::tempdir().unwrap();
    let mut child = command()
        .arg("create-admin")
        .arg("--user")
        .arg("admin")
        .arg("--data-dir")
        .arg(dir.path())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(format!("{PASSWORD}\n").as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(0), "{stdout}");
    assert!(stdout.contains("administrator `admin` created"), "{stdout}");

    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let session = http_get(app.port, "/api/v1/auth/session").unwrap();
    let session: serde_json::Value = serde_json::from_str(&session.body).unwrap();
    assert_eq!(session["authenticationActive"], true);
    assert_eq!(session["user"], serde_json::Value::Null);
    // Without a session the other resources answer 401; the system information stays public.
    let platform = http_get(app.port, "/api/v1/system/platform").unwrap();
    assert_eq!(platform.status, 401, "{}", platform.head);
    assert_eq!(
        http_get(app.port, "/api/v1/system/info").unwrap().status,
        200
    );
    let outcome = app.terminate();
    assert_eq!(outcome.status.code(), Some(0), "{}", outcome.stdout);

    let log = fs::read_to_string(log_file(dir.path())).unwrap();
    assert!(log.contains("administrator account created"), "{log}");
    for text in [&log, &outcome.stdout, &stdout] {
        assert!(!text.contains(PASSWORD));
    }
    let config = dir.path().join("satwebreceiver.json");
    if config.exists() {
        assert!(!fs::read_to_string(config).unwrap().contains(PASSWORD));
    }
    let store = fs::read(dir.path().join(swr_storage::db::CREDENTIAL_FILE)).unwrap();
    assert!(!String::from_utf8_lossy(&store).contains(PASSWORD));
}

/// Creates an administrator on the host, the way an operator does.
#[allow(clippy::unwrap_used)] // a helper of the tests below
fn create_keeper(data_dir: &std::path::Path) {
    use std::io::Write as _;
    let mut child = command()
        .args(["create-admin", "--user", "keeper", "--data-dir"])
        .arg(data_dir)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"a process test password\n")
        .unwrap();
    assert!(child.wait().unwrap().success());
}

/// The statuses of routes that must be closed while the accounts are not known: a reading, the
/// session, the first access page and the external API.
#[allow(clippy::unwrap_used)] // a helper of the tests below
fn statuses(port: u16) -> Vec<u16> {
    [
        "/api/v1/system/platform",
        "/api/v1/logs",
        "/api/v1/auth/session",
        "/api/v1/ui-preferences",
        "/api/v1/external/status",
        "/api/v1/nothing-here",
    ]
    .iter()
    .map(|path| http_get(port, path).unwrap().status)
    .collect()
}

/// A station whose accounts cannot be opened used to run without any sign-in (task 451).
#[test]
fn accounts_that_cannot_be_opened_keep_the_station_closed() {
    let dir = tempfile::tempdir().unwrap();
    // A folder in the place of the file: it fails to open on every system.
    fs::create_dir(dir.path().join(swr_storage::db::CREDENTIAL_FILE)).unwrap();
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let closed = statuses(app.port);
    let refusal = http_get(app.port, "/api/v1/auth/session").unwrap();
    let info = http_get(app.port, "/api/v1/system/info").unwrap();
    let page = http_get(app.port, "/").unwrap();
    let outcome = app.terminate();
    assert_eq!(closed, vec![503; 6], "{}", outcome.stdout);
    assert!(
        refusal.body.contains("api.accounts_unavailable"),
        "{}",
        refusal.body
    );
    assert_eq!((info.status, page.status), (200, 200));
    assert!(
        outcome.stdout.contains("the station answers nobody"),
        "{}",
        outcome.stdout
    );
    assert_eq!(outcome.status.code(), Some(0));
}

/// A damaged store is replaced by an empty one, which has no administrator either.
#[test]
fn damaged_accounts_keep_the_station_closed_until_an_administrator_is_created_on_it() {
    let dir = tempfile::tempdir().unwrap();
    create_keeper(dir.path());
    fs::write(
        dir.path().join(swr_storage::db::CREDENTIAL_FILE),
        vec![0x5a; 8192],
    )
    .unwrap();
    // A journal left beside it would give the old store back: the damage takes it too.
    for companion in ["-wal", "-shm"] {
        let name = format!("{}{companion}", swr_storage::db::CREDENTIAL_FILE);
        let _ = fs::remove_file(dir.path().join(name));
    }
    // The second start finds a healthy empty store: it must stay closed as well.
    for _ in 0..2 {
        let mut app = start(dir.path(), &[]);
        app.wait_for("[System] ready", READY_TIMEOUT);
        let closed = statuses(app.port);
        let outcome = app.terminate();
        assert_eq!(closed, vec![503; 6], "{}", outcome.stdout);
        assert!(
            !outcome.stdout.contains("one-time setup code"),
            "{}",
            outcome.stdout
        );
    }
    create_keeper(dir.path());
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let platform = http_get(app.port, "/api/v1/system/platform").unwrap();
    let session = http_get(app.port, "/api/v1/auth/session").unwrap();
    app.terminate();
    assert_eq!((platform.status, session.status), (401, 200));
}

#[allow(clippy::unwrap_used)] // a helper of the tests below
fn check(data_dir: &std::path::Path, port: &str) -> (Option<i32>, String) {
    let output = command()
        .arg("--check")
        .arg("--data-dir")
        .arg(data_dir)
        .env("SATWEBRECEIVER_NETWORK_LISTEN_ADDRESS", "127.0.0.1")
        .env("SATWEBRECEIVER_NETWORK_PORT", port)
        .output()
        .unwrap();
    (
        output.status.code(),
        String::from_utf8(output.stdout).unwrap(),
    )
}

#[test]
fn check_reports_a_clean_installation_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let (code, report) = check(&data, &common::free_port().to_string());
    assert_eq!(code, Some(0), "{report}");
    assert!(report.contains("the first start creates it"), "{report}");
    assert!(report.contains("0 problem(s)"), "{report}");
    assert!(!data.exists());
}

#[test]
fn check_names_an_invalid_configuration_and_leaves_the_file_alone() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("satwebreceiver.json");
    fs::write(&file, "{ not json").unwrap();
    let (code, report) = check(dir.path(), &common::free_port().to_string());
    assert_eq!(code, Some(3), "{report}");
    assert!(report.contains("PROBLEM"), "{report}");
    assert_eq!(fs::read_to_string(&file).unwrap(), "{ not json");
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn check_beside_a_running_station_recognizes_it() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = start(dir.path(), &[]);
    app.wait_for("[System] ready", READY_TIMEOUT);
    let (code, report) = check(dir.path(), &app.port.to_string());
    let still = http_get(app.port, "/api/v1/system/info").unwrap();
    let outcome = app.terminate();
    assert_eq!(code, Some(0), "{report}");
    assert!(report.contains("the station is running"), "{report}");
    assert_eq!(still.status, 200);
    assert_eq!(outcome.status.code(), Some(0));
}

/// Every file of a directory with its content: a refused start must leave them as they were. The
/// companions of SQLite are left out, because reading a store creates and removes them.
#[allow(clippy::unwrap_used)] // a helper of the tests below
fn contents(dir: &std::path::Path) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_file())
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, fs::read(&p).unwrap())
        })
        .filter(|(name, _)| !name.ends_with("-wal") && !name.ends_with("-shm"))
        .collect();
    files.sort();
    files
}

#[test]
fn settings_of_a_newer_version_are_refused_and_left_as_they_were() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(
        dir.path().join("satwebreceiver.json"),
        r#"{"schemaVersion": 9999, "future": 1}"#,
    )
    .unwrap();
    let before = contents(dir.path());
    let output = command()
        .arg("--data-dir")
        .arg(dir.path())
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(NEWER_DATA_EXIT), "{said}");
    assert!(said.contains("newer version"), "{said}");
    assert!(said.contains("9999"), "{said}");
    assert_eq!(contents(dir.path()), before);
}

/// Before this rule a station whose accounts came from a newer version started without any
/// sign-in, open to the network.
#[test]
fn a_database_of_a_newer_version_is_refused_and_left_as_it_was() {
    for file in ["metadata.sqlite", "auth.sqlite", "text-index.sqlite"] {
        let dir = tempfile::tempdir().unwrap();
        let mut app = start(dir.path(), &[]);
        app.wait_for("[System] ready", READY_TIMEOUT);
        app.terminate();
        let store = rusqlite::Connection::open(dir.path().join(file)).unwrap();
        store
            .execute(
                "INSERT INTO schema_migrations SELECT 9999, name, checksum, applied_at, app_version \
                 FROM schema_migrations LIMIT 1",
                [],
            )
            .unwrap();
        store.close().unwrap();
        let before = contents(dir.path());
        let output = command()
            .arg("--data-dir")
            .arg(dir.path())
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(NEWER_DATA_EXIT), "{said}");
        assert!(said.contains(file) && said.contains("9999"), "{said}");
        assert_eq!(contents(dir.path()), before, "{file}");
        let (code, report) = check(dir.path(), &common::free_port().to_string());
        assert_eq!(code, Some(4), "{report}");
        assert!(report.contains(file), "{report}");
    }
}

#[cfg(windows)]
#[test]
fn the_service_mode_started_by_hand_explains_itself() {
    let output = command().arg("--service").output().unwrap();
    assert_eq!(output.status.code(), Some(USAGE_EXIT));
    let error = String::from_utf8(output.stderr).unwrap();
    assert!(error.contains("service manager"), "{error}");
}

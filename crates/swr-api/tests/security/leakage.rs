// SPDX-License-Identifier: GPL-3.0-or-later

//! Secret leakage: known test secrets (the password of every account, the session identifiers,
//! a token written to the log under a secret-looking field name) are put through the sign-in,
//! the errors, the logs, their export and the diagnostic bundle, and every output is scanned for
//! them and for the password-hash prefix. The logger redacts by field name only: a secret written
//! into the free text of a message is not detected (`docs/security/security-tests.md#limits`).

use std::time::{Duration, Instant};

use axum::http::{Method, StatusCode};
use swr_api::{LOGS_BUNDLE_PATH, LOGS_EXPORT_PATH, LOGS_PATH};

use crate::common::{PASSWORD, Station, call, concrete, logging, parse};

const LOG_TOKEN: &str = "canary-log-token-77d1e0b2";
const LOG_PASSWORD_FIELD: &str = "canary-log-field-password-5c3a";
const WRONG_PASSWORD: &str = "canary-wrong-password-9be2";

/// The names and contents of the regular files of a ustar archive.
fn untar(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut files = Vec::new();
    let mut at = 0;
    while at + 512 <= bytes.len() && bytes[at] != 0 {
        let header = &bytes[at..at + 512];
        let name = String::from_utf8_lossy(&header[..100])
            .trim_end_matches('\0')
            .to_owned();
        let size = usize::from_str_radix(
            String::from_utf8_lossy(&header[124..135]).trim_matches(['\0', ' ']),
            8,
        )
        .unwrap();
        files.push((name, bytes[at + 512..at + 512 + size].to_vec()));
        at += 512 + size.div_ceil(512) * 512;
    }
    files
}

fn assert_clean(what: &str, content: &[u8], needles: &[String]) {
    for needle in needles {
        assert!(
            !content
                .windows(needle.len())
                .any(|w| w == needle.as_bytes()),
            "{what} contains a secret ({} characters)",
            needle.len()
        );
    }
    assert!(
        !content.windows(7).any(|w| w == b"$argon2"),
        "{what} contains a password hash"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn no_output_carries_a_known_secret() {
    let logs = logging();
    let s = Station::start().await;
    let tag = format!("leak-marker-{}", std::process::id());

    // Secrets in the places a developer may log them by mistake.
    swr_logging::system!(warn, api_token = LOG_TOKEN, "{tag} with a token field");
    swr_logging::system!(
        warn,
        password = LOG_PASSWORD_FIELD,
        "{tag} with a password field"
    );

    // Failed and successful sign-ins, a rejected body, a wrong password change, and errors.
    let mut outputs: Vec<(String, Vec<u8>)> = Vec::new();
    for (name, password) in [
        ("admin", WRONG_PASSWORD),
        ("nobody", WRONG_PASSWORD),
        ("admin", PASSWORD),
    ] {
        let reply = s.sign_in(name, password, None).await;
        outputs.push((format!("sign-in {name}"), reply.body));
    }
    let bad = call(
        &s.app,
        Method::POST,
        "/api/v1/auth/sign-in",
        Some(format!(
            "{{\"userName\":\"admin\",\"password\":\"{WRONG_PASSWORD}\",\"x\":1}}"
        )),
        None,
    )
    .await;
    assert!(bad.status.is_client_error());
    outputs.push(("rejected body".to_owned(), bad.body));
    let change = call(
        &s.app,
        Method::PUT,
        "/api/v1/auth/password",
        Some(format!(
            "{{\"currentPassword\":\"{WRONG_PASSWORD}\",\"newPassword\":\"canary-new-password-31ab\"}}"
        )),
        Some(&s.admin),
    )
    .await;
    assert!(change.status.is_client_error());
    outputs.push(("password change".to_owned(), change.body));

    // Every route as the administrator: no answer may hold a credential.
    for decl in swr_api::api_routes().table().entries() {
        if decl.path.contains("sign-out") || decl.path.contains("/sessions") {
            continue;
        }
        let method = Method::from_bytes(decl.method.as_bytes()).unwrap();
        let body = (method != Method::GET && method != Method::DELETE).then(|| "{}".to_owned());
        if decl.path.starts_with("/api/v1/auth/") && method != Method::GET {
            continue;
        }
        let reply = call(&s.app, method, &concrete(decl.path), body, Some(&s.admin)).await;
        // The log and the bundle are scanned below, with the entries written so far.
        if !decl.path.starts_with("/api/v1/logs") {
            outputs.push((format!("{} {}", decl.method, decl.path), reply.body));
        }
    }

    // Wait for the writer: the marker must be readable from the history.
    let started = Instant::now();
    loop {
        let reply = call(
            &s.app,
            Method::GET,
            &format!("{LOGS_PATH}?q={tag}"),
            None,
            Some(&s.admin),
        )
        .await;
        if parse(&reply)["total"].as_u64().unwrap_or(0) >= 2 {
            outputs.push(("log history".to_owned(), reply.body));
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "the log was not written"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for path in [
        LOGS_PATH,
        LOGS_EXPORT_PATH,
        &format!("{LOGS_EXPORT_PATH}?format=text"),
    ] {
        let reply = call(&s.app, Method::GET, path, None, Some(&s.admin)).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        outputs.push((path.to_owned(), reply.body));
    }
    let bundle = call(&s.app, Method::GET, LOGS_BUNDLE_PATH, None, Some(&s.admin)).await;
    assert_eq!(bundle.status, StatusCode::OK);
    for (name, content) in untar(&bundle.body) {
        outputs.push((format!("bundle/{name}"), content));
    }

    // The files on disk, as the writer left them.
    for entry in std::fs::read_dir(&logs.directory).unwrap().flatten() {
        if entry.path().is_file() {
            outputs.push((
                format!("log file {}", entry.file_name().to_string_lossy()),
                std::fs::read(entry.path()).unwrap(),
            ));
        }
    }

    let mut needles: Vec<String> = [
        PASSWORD,
        WRONG_PASSWORD,
        LOG_TOKEN,
        LOG_PASSWORD_FIELD,
        "canary-new-password-31ab",
    ]
    .map(str::to_owned)
    .to_vec();
    for cookie in [&s.viewer, &s.operator, &s.admin] {
        needles.push(cookie.split_once('=').unwrap().1.to_owned());
    }
    assert!(outputs.len() > 100);
    for (what, content) in &outputs {
        assert_clean(what, content, &needles);
    }
}

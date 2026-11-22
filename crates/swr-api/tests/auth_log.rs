// SPDX-License-Identifier: GPL-3.0-or-later

//! The security log of the authentication resources (task 116), read back from the files the
//! real log writer produces: sign-in success and failure, sign-out and password change are in
//! the `Security` category, and no password, session token or hash appears in any line; the
//! name of an unknown user is not logged. One test per binary, because it installs the global
//! log subscriber.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::too_many_lines)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::body::Body;
use axum::http::{Method, Request, header};
use serde_json::json;
use swr_api::{
    AUTH_PASSWORD_PATH, AUTH_SIGN_IN_PATH, AUTH_SIGN_OUT_PATH, AccessPolicy, ApiContext, Asset,
    AssetSource, SystemStatus, router,
};
use swr_auth::{Authenticator, HashParams, Password, Role};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_logging::LogSettings;
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

const PASSWORD: &str = "first secret password";
const NEW_PASSWORD: &str = "second secret password";
const UNKNOWN: &str = "intruder-name";

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn security_entries_carry_no_secret() {
    let logs = tempfile::tempdir().unwrap();
    let handle = swr_logging::init(LogSettings {
        level: swr_logging::__tracing::Level::DEBUG,
        console: false,
        directory: Some(logs.path().to_owned()),
        ..LogSettings::default()
    })
    .unwrap();

    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_credentials(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let fast = HashParams {
        memory_kib: 64,
        iterations: 1,
        parallelism: 1,
    };
    let auth = Authenticator::start(database.clone(), fast, &threads).unwrap();
    auth.create_user("admin", Role::Admin, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    let context = ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        Platform::from_description(
            PlatformDescription::from_identification(
                PlatformInfo::new(None, None, "x86_64", None),
                OsFamily::Linux,
            ),
            &ProfileOverrides::new(),
        ),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_auth(auth.clone());
    let app = router(context);
    let send = |method: Method, path: &str, body: serde_json::Value, cookie: Option<String>| {
        let mut request = Request::builder()
            .method(method)
            .uri(path)
            .header(header::HOST, "localhost:8790")
            .header(header::ORIGIN, "http://localhost:8790")
            .header(header::CONTENT_TYPE, "application/json");
        if let Some(cookie) = cookie {
            request = request.header(header::COOKIE, cookie);
        }
        app.clone()
            .oneshot(request.body(Body::from(body.to_string())).unwrap())
    };

    let failed = send(
        Method::POST,
        AUTH_SIGN_IN_PATH,
        json!({"userName": "admin", "password": "a wrong password"}),
        None,
    )
    .await
    .unwrap();
    assert_eq!(failed.status(), 401);
    let unknown = send(
        Method::POST,
        AUTH_SIGN_IN_PATH,
        json!({"userName": UNKNOWN, "password": PASSWORD}),
        None,
    )
    .await
    .unwrap();
    assert_eq!(unknown.status(), 401);
    let signed = send(
        Method::POST,
        AUTH_SIGN_IN_PATH,
        json!({"userName": "admin", "password": PASSWORD}),
        None,
    )
    .await
    .unwrap();
    assert_eq!(signed.status(), 200);
    let cookie = signed.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let token = cookie.trim_start_matches("swr_session=").to_owned();
    let changed = send(
        Method::PUT,
        AUTH_PASSWORD_PATH,
        json!({"currentPassword": PASSWORD, "newPassword": NEW_PASSWORD}),
        Some(cookie.clone()),
    )
    .await
    .unwrap();
    assert_eq!(changed.status(), 204);
    // The change renews the session: sign out with the new cookie.
    let renewed = changed.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned();
    let renewed_token = renewed.trim_start_matches("swr_session=").to_owned();
    let out = send(Method::POST, AUTH_SIGN_OUT_PATH, json!({}), Some(renewed))
        .await
        .unwrap();
    assert_eq!(out.status(), 204);

    assert!(auth.shutdown(Duration::from_secs(5)));
    assert!(database.shutdown(Duration::from_secs(5)));
    let _ = threads.shutdown(Duration::from_secs(5));
    assert!(handle.shutdown(Duration::from_secs(5)));

    let mut text = String::new();
    for entry in std::fs::read_dir(logs.path()).unwrap() {
        text.push_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap());
    }
    let security: Vec<&str> = text
        .lines()
        .filter(|line| line.contains("\"Security\""))
        .collect();
    for message in [
        "sign-in failed",
        "sign-in failed for an unknown user name",
        "sign-in succeeded",
        "password changed",
        "signed out",
    ] {
        assert!(
            security.iter().any(|line| line.contains(message)),
            "{message} missing in:\n{}",
            security.join("\n")
        );
    }
    for secret in [
        PASSWORD,
        NEW_PASSWORD,
        "a wrong password",
        token.as_str(),
        renewed_token.as_str(),
        "argon2",
    ] {
        assert!(!text.contains(secret), "{secret} found in the log");
    }
    assert!(
        !text.contains(UNKNOWN),
        "the name of an unknown user is not logged"
    );
}

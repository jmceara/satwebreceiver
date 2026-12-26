// SPDX-License-Identifier: GPL-3.0-or-later

//! The interface preferences of a user (task 407, ADR-044 decision 4), through the router: a signed
//! out visitor gets only the administrator defaults, a signed-in user reads and writes only their
//! own document, a write names its revision and a stale one is refused with the current document,
//! an invalid or oversized document is rejected, the administrator default comes from the
//! configuration and a removed user's document goes with the user.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AUTH_SIGN_IN_PATH, AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices,
    PREFERENCES_UI_PATH, SystemStatus, USERS_PATH, router,
};
use swr_auth::{Authenticator, HashParams, Password, Role};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

const PASSWORD: &str = "correct horse battery";
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

struct Fixture {
    app: Router,
    auth: Authenticator,
    credentials: Database,
    metadata: Database,
    threads: ThreadManager,
    _dir: tempfile::TempDir,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.auth.shutdown(Duration::from_secs(5));
        let _ = self.credentials.shutdown(Duration::from_secs(5));
        let _ = self.metadata.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

async fn fixture(settings: Settings) -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let options = || DatabaseOptions {
        read_connections: 1,
        ..DatabaseOptions::default()
    };
    let credentials = Database::open_credentials(
        &swr_config::Database::default(),
        dir.path(),
        options(),
        &threads,
        EventBus::new(),
    );
    let metadata = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        options(),
        &threads,
        EventBus::new(),
    );
    assert_eq!(metadata.state(), StandardState::Running);
    let auth = Authenticator::start(credentials.clone(), FAST, &threads).unwrap();
    auth.create_user("admin", Role::Admin, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    auth.create_user("ana", Role::Operator, Password::new(PASSWORD.into()))
        .await
        .unwrap();
    auth.refresh().await.unwrap();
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
    .with_config(ConfigServices::new(
        Arc::new(ConfigManager::new(settings, EventBus::new())),
        None,
    ))
    .with_auth(auth.clone())
    .with_ui_preferences(metadata.clone());
    Fixture {
        app: router(context),
        auth,
        credentials,
        metadata,
        threads,
        _dir: dir,
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Value,
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    cookie: Option<&str>,
    if_match: Option<&str>,
    body: Option<String>,
) -> Reply {
    let mut builder = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8790");
    if method != Method::GET {
        builder = builder.header(header::ORIGIN, "http://localhost:8790");
    }
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    if let Some(tag) = if_match {
        builder = builder.header(header::IF_MATCH, tag);
    }
    let request = match body {
        Some(text) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(text))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    };
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

async fn sign_in(f: &Fixture, name: &str) -> String {
    let reply = send(
        &f.app,
        Method::POST,
        AUTH_SIGN_IN_PATH,
        None,
        None,
        Some(json!({"userName": name, "password": PASSWORD}).to_string()),
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    reply.headers[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn read(f: &Fixture, cookie: Option<&str>) -> Reply {
    send(&f.app, Method::GET, PREFERENCES_UI_PATH, cookie, None, None).await
}

async fn write(f: &Fixture, cookie: &str, if_match: Option<&str>, document: &Value) -> Reply {
    send(
        &f.app,
        Method::PUT,
        PREFERENCES_UI_PATH,
        Some(cookie),
        if_match,
        Some(document.to_string()),
    )
    .await
}

#[tokio::test]
async fn a_signed_out_visitor_gets_only_the_administrator_defaults() {
    let mut settings = Settings::default();
    settings.interface.theme = "dark".into();
    settings.interface.menu_variant = "classic".into();
    let f = fixture(settings).await;
    let reply = read(&f, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.body["revision"], Value::Null);
    assert_eq!(reply.body["preferences"], Value::Null);
    assert_eq!(
        reply.body["defaults"],
        json!({
            "dashboardStyle": "widgets-story", "dashboardPreset": "owner", "theme": "dark",
            "density": "style", "menuVariant": "classic"
        })
    );
    // A signed-out write is refused.
    let refused = send(
        &f.app,
        Method::PUT,
        PREFERENCES_UI_PATH,
        None,
        Some("0"),
        Some(json!({"schemaVersion": 1}).to_string()),
    )
    .await;
    assert_eq!(refused.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn a_user_reads_and_writes_only_their_own_document_against_its_revision() {
    let f = fixture(Settings::default()).await;
    let admin = sign_in(&f, "admin").await;
    let ana = sign_in(&f, "ana").await;
    let first = read(&f, Some(&ana)).await;
    assert_eq!(first.body["revision"], 0);
    assert_eq!(first.body["preferences"], Value::Null);
    assert_eq!(first.headers[header::ETAG], "\"0\"");

    let document =
        json!({"schemaVersion": 1, "dashboardStyle": "mission-control", "theme": "dark"});
    let saved = write(&f, &ana, Some("\"0\""), &document).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    assert_eq!(saved.body["revision"], 1);
    assert_eq!(saved.headers[header::ETAG], "\"1\"");

    let again = read(&f, Some(&ana)).await;
    assert_eq!(again.body["revision"], 1);
    assert_eq!(again.body["preferences"], document);
    // The administrator has no document of their own: nothing of Ana's is visible.
    let other = read(&f, Some(&admin)).await;
    assert_eq!(other.body["revision"], 0);
    assert_eq!(other.body["preferences"], Value::Null);

    // A write that names no revision, or a malformed one, is refused.
    assert_eq!(
        write(&f, &ana, None, &document).await.status,
        StatusCode::PRECONDITION_REQUIRED
    );
    assert_eq!(
        write(&f, &ana, Some("abc"), &document).await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_stale_revision_is_a_conflict_that_carries_the_current_document() {
    let f = fixture(Settings::default()).await;
    let ana = sign_in(&f, "ana").await;
    let phone = json!({"schemaVersion": 1, "theme": "dark"});
    let pc = json!({"schemaVersion": 1, "density": "compact"});
    assert_eq!(
        write(&f, &ana, Some("0"), &phone).await.status,
        StatusCode::OK
    );
    let stale = write(&f, &ana, Some("0"), &pc).await;
    assert_eq!(stale.status, StatusCode::CONFLICT);
    assert_eq!(stale.body["error"]["code"], "preferences.stale_revision");
    assert!(
        stale.body["error"]["requestId"]
            .as_str()
            .is_some_and(|id| !id.is_empty())
    );
    assert_eq!(stale.body["revision"], 1);
    assert_eq!(stale.body["preferences"], phone);
    // Sending again from the current revision works.
    let saved = write(&f, &ana, Some("1"), &pc).await;
    assert_eq!(saved.body["revision"], 2);
}

#[tokio::test]
async fn an_invalid_or_oversized_document_is_rejected_with_one_field_for_each_problem() {
    let f = fixture(Settings::default()).await;
    let ana = sign_in(&f, "ana").await;
    let bad = json!({"schemaVersion": 1, "theme": "sepia", "color": "red", "menuVariant": 4});
    let reply = write(&f, &ana, Some("0"), &bad).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.body["error"]["code"], "preferences.invalid");
    let fields: Vec<&str> = reply.body["error"]["fields"]
        .as_array()
        .unwrap()
        .iter()
        .map(|field| field["field"].as_str().unwrap())
        .collect();
    assert_eq!(fields.len(), 3, "{fields:?}");
    for expected in ["$.theme", "$.color", "$.menuVariant"] {
        assert!(fields.contains(&expected), "{fields:?}");
    }
    // Above the general body limit the size error of the API answers; between 48 KiB and it, the
    // document is too large.
    let widgets: Vec<Value> = (0..48)
        .map(|i| {
            let options: serde_json::Map<String, Value> = (0..16)
                .map(|o| (format!("o{o}"), json!(vec!["x".repeat(60); 16])))
                .collect();
            json!({"id": format!("w{i}"), "type": "gauge", "version": 1, "options": options})
        })
        .collect();
    let big = json!({"schemaVersion": 1, "dashboards": {"widgets-story": {"pages": {"main":
        {"widgets": widgets, "grids": {}}}}}});
    let reply = write(&f, &ana, Some("0"), &big).await;
    assert!(
        matches!(
            reply.status,
            StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE
        ),
        "{:?}",
        reply.status
    );
    // Nothing was stored.
    assert_eq!(read(&f, Some(&ana)).await.body["revision"], 0);
}

#[tokio::test]
async fn a_document_of_a_newer_schema_is_not_returned_and_the_removed_user_leaves_no_row() {
    let f = fixture(Settings::default()).await;
    let admin = sign_in(&f, "admin").await;
    let ana = sign_in(&f, "ana").await;
    let users = f.auth.list_users().await.unwrap();
    let ana_user = users.iter().find(|u| u.name == "ana").unwrap();
    // A document a newer binary stored: written straight to the store.
    swr_storage::ui_preferences::put(
        &f.metadata,
        ana_user.id,
        ana_user.created_at,
        0,
        r#"{"schemaVersion":2,"theme":"dark"}"#.to_owned(),
        std::time::SystemTime::now(),
    )
    .await
    .unwrap();
    let newer = read(&f, Some(&ana)).await;
    assert_eq!(newer.body["revision"], 1);
    assert_eq!(newer.body["preferences"], Value::Null);
    // The user saves a choice from that revision; it replaces the unknown document.
    let saved = write(
        &f,
        &ana,
        Some("1"),
        &json!({"schemaVersion": 1, "theme": "light"}),
    )
    .await;
    assert_eq!(saved.body["revision"], 2);
    // Removing the user removes the row.
    let removed = send(
        &f.app,
        Method::DELETE,
        &format!("{USERS_PATH}/{}", ana_user.id),
        Some(&admin),
        None,
        None,
    )
    .await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{:?}", removed.body);
    let left = swr_storage::ui_preferences::get(&f.metadata, ana_user.id, ana_user.created_at)
        .await
        .unwrap();
    assert_eq!(left, None);
    let _ = &f.credentials;
}

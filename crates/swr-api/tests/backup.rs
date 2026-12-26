// SPDX-License-Identifier: GPL-3.0-or-later

//! The backup resources (task 030): list, create, download, verify, restore with confirmation,
//! delete, and the upload of a file to verify or restore, with its type and size checks.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![allow(clippy::too_many_lines)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, SystemStatus, router};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::backup::archive::{Limits, MAGIC};
use swr_storage::backup::{BackupOptions, Backups, MEDIA_TYPE};
use swr_storage::db::{Database, DatabaseOptions};
use tower::ServiceExt;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

struct Station {
    _dir: tempfile::TempDir,
    database: Database,
    manager: Arc<ConfigManager>,
    backups: Backups,
    app: Router,
    _threads: ThreadManager,
    /// The report of the last job `settled` returned: the next call waits for a different one.
    seen: Mutex<Value>,
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.backups.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
    }
}

fn base() -> ApiContext {
    let platform = Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "x86_64", None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    );
    ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform,
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
}

const LIMIT: u64 = 1 << 20;

/// The request as the browser of the station sends it: its host, and its origin when it writes.
fn local(mut request: Request<Body>) -> Request<Body> {
    let headers = request.headers_mut();
    headers.insert(header::HOST, "localhost:8787".parse().unwrap());
    headers.insert(header::ORIGIN, "http://localhost:8787".parse().unwrap());
    request
}

fn station() -> Station {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        &root,
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let mut settings = Settings::default();
    settings.general.data_dir.clone_from(&root);
    let manager = Arc::new(ConfigManager::new(settings, EventBus::new()));
    let backups = Backups::start(
        database.clone(),
        Arc::clone(&manager),
        BackupOptions {
            data_dir: root,
            app_version: "0.1.0".into(),
            limits: Limits {
                max_archive_bytes: LIMIT,
                ..Limits::default()
            },
            busy: Arc::new(|| false),
            events: EventBus::new(),
        },
        &threads,
    )
    .unwrap();
    let app = router(
        base()
            .with_config(ConfigServices::new(Arc::clone(&manager), None))
            .with_backups(backups.clone()),
    );
    Station {
        _dir: dir,
        database,
        manager,
        backups,
        app,
        _threads: threads,
        seen: Mutex::new(Value::Null),
    }
}

async fn read(response: axum::response::Response) -> Vec<u8> {
    axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

impl Station {
    async fn raw(&self, request: Request<Body>) -> axum::response::Response {
        self.app.clone().oneshot(local(request)).await.unwrap()
    }

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(path);
        let body = match body {
            Some(value) => {
                builder = builder.header(header::CONTENT_TYPE, "application/json");
                Body::from(serde_json::to_vec(&value).unwrap())
            }
            None => Body::empty(),
        };
        let response = self.raw(builder.body(body).unwrap()).await;
        let status = response.status();
        let bytes = read(response).await;
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    async fn upload(&self, path: &str, content_type: &str, bytes: Vec<u8>) -> (StatusCode, Value) {
        let request = Request::builder()
            .method(Method::POST)
            .uri(path)
            .header(header::CONTENT_TYPE, content_type)
            .body(Body::from(bytes))
            .unwrap();
        let response = self.raw(request).await;
        let status = response.status();
        let bytes = read(response).await;
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }

    /// Waits for the job asked for to end; the list with its report.
    async fn settled(&self) -> Value {
        let deadline = Instant::now() + Duration::from_secs(240);
        loop {
            let (status, body) = self.send(Method::GET, "/api/v1/backups", None).await;
            assert_eq!(status, StatusCode::OK);
            let state = &body["status"];
            // A new report: the one of the previous job stays in the status until the next ends.
            let new = *self.seen.lock().unwrap() != state["last"];
            if state["running"].is_null()
                && state["queued"].is_null()
                && !state["last"].is_null()
                && new
            {
                *self.seen.lock().unwrap() = state["last"].clone();
                // Asked again: the list of the answer above may be older than its report.
                return self.send(Method::GET, "/api/v1/backups", None).await.1;
            }
            assert!(Instant::now() < deadline, "the job did not end: {body}");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
}

#[tokio::test]
async fn without_the_backups_the_resources_are_not_implemented() {
    let app = router(base());
    let response = app
        .oneshot(local(
            Request::builder()
                .uri("/api/v1/backups")
                .body(Body::empty())
                .unwrap(),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test]
async fn a_backup_is_made_listed_downloaded_verified_restored_and_removed() {
    let station = station();
    let (status, body) = station.send(Method::GET, "/api/v1/backups", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["backups"], json!([]));
    assert_eq!(body["schedule"], json!({ "intervalHours": 24, "keep": 7 }));
    assert_eq!(body["limits"]["maxUploadBytes"], json!(LIMIT));

    let (status, body) = station.send(Method::POST, "/api/v1/backups", None).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    let body = station.settled().await;
    let last = &body["status"]["last"];
    assert_eq!(last["kind"], "create");
    assert_eq!(last["ok"], true, "{body}");
    let id = body["backups"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(body["backups"][0]["kind"], "manual");
    assert_eq!(last["created"]["id"], json!(id));

    let response = station
        .raw(
            Request::builder()
                .uri(format!("/api/v1/backups/{id}/download"))
                .body(Body::empty())
                .unwrap(),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], MEDIA_TYPE);
    assert_eq!(
        response.headers()[header::CONTENT_DISPOSITION],
        format!("attachment; filename=\"{id}.swrbak\"").as_str()
    );
    let archive = read(response).await;
    assert!(archive.starts_with(MAGIC));
    assert_eq!(
        archive.len() as u64,
        body["backups"][0]["size"].as_u64().unwrap()
    );

    let (status, _) = station
        .send(Method::POST, &format!("/api/v1/backups/{id}/verify"), None)
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let body = station.settled().await;
    let last = &body["status"]["last"];
    assert_eq!(last["kind"], "verify");
    assert_eq!(last["ok"], true);
    assert!(last["verified"]["databaseEngine"].is_string());
    assert_eq!(last["verified"]["configurationMigrated"], false);

    // A restore needs its confirmation.
    for request in [None, Some(json!({ "confirm": false }))] {
        let (status, body) = station
            .send(
                Method::POST,
                &format!("/api/v1/backups/{id}/restore"),
                request,
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        if !body.is_null() && body["error"]["code"] != "api.malformed_body" {
            assert_eq!(
                body["error"]["code"],
                "storage.backup_confirmation_required"
            );
        }
    }
    let (status, _) = station
        .send(
            Method::POST,
            &format!("/api/v1/backups/{id}/restore"),
            Some(json!({ "confirm": true })),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let body = station.settled().await;
    let last = &body["status"]["last"];
    assert_eq!(last["kind"], "restore");
    assert_eq!(last["ok"], true, "{body}");
    assert!(
        last["restored"]["safetyBackup"]
            .as_str()
            .unwrap()
            .ends_with("-safety")
    );
    assert_eq!(body["backups"].as_array().unwrap().len(), 2);

    let (status, _) = station
        .send(Method::DELETE, &format!("/api/v1/backups/{id}"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = station
        .send(Method::DELETE, &format!("/api/v1/backups/{id}"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "storage.backup_not_found");
    for bad in [
        "x",
        "..%2F..%2Fsecret",
        "backup-20261125T143000Z-manual",
        "%2e%2e%2f%2e%2e%2fsecret",
        "..%5C..%5Csecret",
        "backup-20261125T143000Z-manual%00.swrbak",
        "con",
        "NUL",
        "C%3A%2Fsecret",
    ] {
        let (status, _) = station
            .send(
                Method::GET,
                &format!("/api/v1/backups/{bad}/download"),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{bad}");
    }
}

#[tokio::test]
async fn an_upload_is_checked_for_type_and_size_and_then_verified_or_restored() {
    let station = station();
    station.send(Method::POST, "/api/v1/backups", None).await;
    let body = station.settled().await;
    let id = body["backups"][0]["id"].as_str().unwrap().to_owned();
    let archive = std::fs::read(station.backups.path_of(&id).unwrap()).unwrap();

    let (status, body) = station
        .upload(
            "/api/v1/backups/upload/verify",
            "text/plain",
            archive.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{body}");

    // Declared too large: refused before reading.
    let request = Request::builder()
        .method(Method::POST)
        .uri("/api/v1/backups/upload/verify")
        .header(header::CONTENT_TYPE, MEDIA_TYPE)
        .header(header::CONTENT_LENGTH, (LIMIT + 1).to_string())
        .body(Body::from(archive.clone()))
        .unwrap();
    assert_eq!(
        station.raw(request).await.status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    // Too large without a declared length: refused while receiving, and the slot is freed.
    let (status, _) = station
        .upload(
            "/api/v1/backups/upload/verify",
            "application/octet-stream",
            vec![0; usize::try_from(LIMIT).unwrap() + 1],
        )
        .await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE);

    // Not a backup: accepted for verification, refused by it.
    let (status, _) = station
        .upload(
            "/api/v1/backups/upload/verify",
            MEDIA_TYPE,
            b"PK\x03\x04".to_vec(),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let body = station.settled().await;
    let last = &body["status"]["last"];
    assert_eq!(last["source"], "upload");
    assert_eq!(last["ok"], false);
    assert_eq!(last["error"]["code"], "storage.backup_invalid");
    assert_eq!(last["error"]["detail"], "wrong_type");

    let (status, _) = station
        .upload("/api/v1/backups/upload/verify", MEDIA_TYPE, archive.clone())
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert_eq!(station.settled().await["status"]["last"]["ok"], true);

    let (status, body) = station
        .upload(
            "/api/v1/backups/upload/restore",
            MEDIA_TYPE,
            archive.clone(),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"]["code"],
        "storage.backup_confirmation_required"
    );

    // The station changes after the backup; the restore of the upload puts it back.
    let snapshot = station.manager.snapshot();
    let mut document = snapshot.settings().to_value().unwrap();
    document["storage"]["minFreeMib"] = json!(999);
    station
        .manager
        .apply_document(snapshot.revision(), &document)
        .unwrap();
    let (status, _) = station
        .upload(
            "/api/v1/backups/upload/restore?confirm=true",
            MEDIA_TYPE,
            archive,
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let body = station.settled().await;
    assert_eq!(body["status"]["last"]["ok"], true, "{body}");
    assert_eq!(
        station.manager.snapshot().settings().storage.min_free_mib,
        512
    );
}

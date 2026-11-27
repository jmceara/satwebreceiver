// SPDX-License-Identifier: GPL-3.0-or-later

//! The recovery reports (task 158): the list is empty after a clean start, a published report is
//! described with its checks, files, resumption and states (the sample the interface tests read),
//! the acknowledgement closes it in the database and returns the state to `Running`, and an
//! unknown report answers `system.recovery_report_not_found`.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::Value;
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, RECOVERY_PATH, RecoveryServices, SystemStatus,
    router,
};
use swr_core::recovery::{
    Check, CheckOutcome, CheckSubject, FileAction, HandledFile, IntendedState, PreviousRun,
    RecoveryReport, ResumeDecision, StateRestore,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::recovery::StoredReport;
use tower::ServiceExt;

/// 2026-11-13T12:00:00Z.
const DETECTED: u64 = 1_794_571_200;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

fn context(status: SystemStatus) -> ApiContext {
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
        status,
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
}

async fn send(app: &Router, method: Method, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn report() -> RecoveryReport {
    let mut report = RecoveryReport::new(
        UNIX_EPOCH + Duration::from_secs(DETECTED),
        PreviousRun {
            started_at: Some(UNIX_EPOCH + Duration::from_secs(DETECTED - 3600)),
            version: Some("0.4.0".to_owned()),
        },
    );
    report.checks = vec![
        Check {
            subject: CheckSubject::Configuration,
            outcome: CheckOutcome::Passed,
            detail: "valid".to_owned(),
        },
        Check {
            subject: CheckSubject::Database,
            outcome: CheckOutcome::Problems,
            detail: "integrity check found 2 problems".to_owned(),
        },
        Check {
            subject: CheckSubject::Files,
            outcome: CheckOutcome::Recovered,
            detail: "1 handled".to_owned(),
        },
    ];
    report.add_files(vec![HandledFile {
        participant: "products".to_owned(),
        path: "tmp".to_owned(),
        action: FileAction::Removed,
        detail: "3 partial product writes".to_owned(),
    }]);
    report.resume = ResumeDecision::CrashLoop {
        count: 4,
        window: Duration::from_mins(30),
    };
    report.states = vec![StateRestore {
        participant: "pipelines".to_owned(),
        subject: "goes-19-hrit".to_owned(),
        intended: IntendedState::Running,
        not_restored: Some("repeated unexpected shutdowns".to_owned()),
    }];
    report
}

#[tokio::test]
async fn without_a_report_the_list_is_empty_and_an_acknowledgement_is_not_found() {
    let status = SystemStatus::new(StandardState::Running, UNIX_EPOCH);
    let app = router(context(status.clone()).with_recovery(RecoveryServices::new(None)));
    let (code, body) = send(&app, Method::GET, RECOVERY_PATH).await;
    assert_eq!(code, StatusCode::OK);
    assert_eq!(body, serde_json::json!({"reports": []}));
    let (code, body) = send(&app, Method::POST, "/api/v1/system/recovery/1/acknowledge").await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "system.recovery_report_not_found");
    let (code, _) = send(&app, Method::POST, "/api/v1/system/recovery/x/acknowledge").await;
    assert_eq!(code, StatusCode::NOT_FOUND);
    // Without the service: an empty list, and the acknowledgement is not implemented.
    let bare = router(context(status));
    assert_eq!(
        send(&bare, Method::GET, RECOVERY_PATH).await.0,
        StatusCode::OK
    );
    let (code, body) = send(&bare, Method::POST, "/api/v1/system/recovery/1/acknowledge").await;
    assert_eq!(code, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_report_is_described_and_its_acknowledgement_returns_the_state_to_running() {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let stored = {
        let database = database.clone();
        tokio::task::spawn_blocking(move || {
            swr_storage::recovery::store_report_blocking(&database, &report()).unwrap()
        })
        .await
        .unwrap()
    };
    let status = SystemStatus::new(StandardState::Running, UNIX_EPOCH);
    let services = RecoveryServices::new(Some(database.clone()));
    services.publish(
        vec![StoredReport {
            id: stored,
            report: report(),
        }],
        &status,
        UNIX_EPOCH,
    );
    assert!(matches!(status.get().0, StandardState::Warning(_)));
    let app = router(context(status.clone()).with_recovery(services));
    let (code, body) = send(&app, Method::GET, RECOVERY_PATH).await;
    assert_eq!(code, StatusCode::OK);
    let report = &body["reports"][0];
    assert_eq!(report["id"], stored);
    assert_eq!(report["detectedAt"], "2026-11-13T12:00:00.000Z");
    assert_eq!(report["problems"], true);
    assert_eq!(report["resume"]["decision"], "crashLoop");
    assert_eq!(report["resume"]["crashWindowMinutes"], 30);
    assert_eq!(report["states"][0]["restored"], false);
    verify_sample("system-recovery.json", &body);

    let path = format!("/api/v1/system/recovery/{stored}/acknowledge");
    let (code, _) = send(&app, Method::POST, &path).await;
    assert_eq!(code, StatusCode::NO_CONTENT);
    assert_eq!(status.get().0, StandardState::Running);
    assert_eq!(
        send(&app, Method::GET, RECOVERY_PATH).await.1["reports"],
        serde_json::json!([])
    );
    assert_eq!(
        send(&app, Method::POST, &path).await.0,
        StatusCode::NOT_FOUND
    );
    let open = {
        let database = database.clone();
        tokio::task::spawn_blocking(move || {
            swr_storage::recovery::open_reports_blocking(&database).unwrap()
        })
        .await
        .unwrap()
    };
    assert!(open.is_empty());
    assert!(database.shutdown(Duration::from_secs(5)));
}

/// Compares a body with its sample in `tests/data/api` (read by the frontend tests); the
/// environment variable `SWR_UPDATE_SAMPLES` rewrites the sample first.
fn verify_sample(name: &str, actual: &Value) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/api")
        .join(name);
    if std::env::var_os("SWR_UPDATE_SAMPLES").is_some() {
        let mut text = serde_json::to_string_pretty(actual).unwrap();
        text.push('\n');
        std::fs::write(&path, text).unwrap();
    }
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!("sample {name} is missing ({e}); run with SWR_UPDATE_SAMPLES=1")
    });
    let expected: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(actual, &expected, "sample {name} is out of date");
}

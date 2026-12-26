// SPDX-License-Identifier: GPL-3.0-or-later

//! The storage status resource (task 087): the state with its reason, the data root, the free
//! space against the limit and the counters, read from memory; `api.not_implemented` without a
//! product store.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::Value;
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, STORAGE_STATUS_PATH, SystemStatus, router,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::{FreeSpace, ProductStore, StoreOptions, StoredProduct};
use tower::ServiceExt;

/// 2026-11-13T12:00:00Z.
const RECEIVED: u64 = 1_794_571_200;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

fn context() -> ApiContext {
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

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:8787")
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

fn product(name: &str) -> StoredProduct {
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "emwin-text".to_owned(),
        name: name.to_owned(),
        bytes: b"hello".to_vec(),
        record: "format=swr-product-record/1\n".to_owned(),
        received: UNIX_EPOCH + Duration::from_secs(RECEIVED),
        product_time: None,
        reception: None,
    }
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(240);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[tokio::test]
async fn without_a_product_store_the_resource_is_not_implemented() {
    let app = router(context());
    let (status, body) = get(&app, STORAGE_STATUS_PATH).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
}

#[tokio::test]
async fn the_status_shows_the_state_the_space_and_the_counters() {
    let dir = tempfile::tempdir().unwrap();
    let free = Arc::new(std::sync::Mutex::new(Some(10_000_u64)));
    let shared = Arc::clone(&free);
    let measure: FreeSpace = Arc::new(move |_: &Path| *shared.lock().unwrap());
    let options = StoreOptions {
        free_space: Some(measure),
        min_free_bytes: 1_000,
        space_check_interval: Duration::from_millis(10),
        ..StoreOptions::new(4)
    };
    let threads = ThreadManager::new();
    let store = ProductStore::start(dir.path(), options, &threads).unwrap();
    let app = router(context().with_storage(store.clone(), dir.path().to_path_buf()));
    wait("a measurement", || store.status().free_bytes.is_some());
    store.offer(product("a.txt")).unwrap();
    wait("stored", || store.status().written == 1);

    let (status, body) = get(&app, STORAGE_STATUS_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "Running");
    assert_eq!(body["reason"], Value::Null);
    assert_eq!(body["layoutVersion"], 1);
    // No absolute server path is sent (task 119).
    assert_eq!(body.get("dataRoot"), None);
    assert_eq!(body["productsDirectory"], "products");
    assert!(!body.to_string().contains(&dir.path().display().to_string()));
    assert_eq!(body["space"]["level"], "ok");
    assert_eq!(body["space"]["minFreeBytes"], 1_000);
    assert!(body["space"]["freeBytes"].as_u64().unwrap() <= 10_000);
    assert_eq!(body["counters"]["stored"], 1);
    assert_eq!(body["counters"]["storedBytes"], 5);
    assert_eq!(body["counters"]["notStored"], 0);
    assert_eq!(body["queue"]["capacity"], 4);
    assert!(body["lastStored"].as_str().unwrap().ends_with('Z'));

    // Below the minimum: the state is an error with its reason, and the counter counts.
    *free.lock().unwrap() = Some(100);
    wait("the error", || {
        store.status().space == swr_storage::SpaceLevel::Exhausted
    });
    store.offer(product("b.txt")).unwrap();
    wait("refused", || store.status().not_stored == 1);
    let (status, body) = get(&app, STORAGE_STATUS_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "Error");
    assert_eq!(body["reason"]["code"], "storage.insufficient_space");
    assert_eq!(body["space"]["level"], "exhausted");
    assert_eq!(body["counters"]["notStored"], 1);
    assert_eq!(body["counters"]["stored"], 1);
    assert!(store.shutdown(Duration::from_secs(10)));
}

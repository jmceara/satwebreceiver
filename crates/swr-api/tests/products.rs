// SPDX-License-Identifier: GPL-3.0-or-later

//! The product resources (task 088): the list with filters, sort and paging, the detail by
//! identifier, the state of the index and the re-indexing command, over a real product store,
//! database and image index. Inputs are validated with explicit limits and the standard error
//! format; no answer shows a path.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::Value;
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, PRODUCTS_PATH, PRODUCTS_REINDEX_CANCEL_PATH,
    PRODUCTS_REINDEX_PATH, PRODUCTS_STATUS_PATH, SystemStatus, router,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image::ImageIndex;
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::{ProductRemoved, ProductStore, StoreOptions, StoredProduct};
use tower::ServiceExt;

/// 2023-11-14T22:13:20Z.
const BASE: u64 = 1_700_000_000;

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

async fn send(app: &Router, method: Method, path: &str) -> (StatusCode, Value, String) {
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
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null), text)
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    let (status, body, _) = send(app, Method::GET, path).await;
    (status, body)
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 13];
    bytes.extend_from_slice(b"IHDR");
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.push(16);
    bytes.extend_from_slice(&[0; 20]);
    bytes
}

fn image(name: &str, minute: u64, satellite: &str, channel: &str, region: &str, status: &str) -> StoredProduct {
    let time = BASE + minute * 60;
    let stamp = swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(time));
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some(satellite.to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes: png(10, 20),
        record: format!(
            "format=swr-product-record/1\nstatus={status}\nimage.channel={channel}\n\
             image.region={region}\nimage.time_utc={stamp}\nimage.format=png\n"
        ),
        received: UNIX_EPOCH + Duration::from_secs(time + 5),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(time)),
        reception: Some("reception-1".to_owned()),
    }
}

struct Station {
    _dir: tempfile::TempDir,
    threads: ThreadManager,
    store: ProductStore,
    index: ImageIndex,
    database: Database,
    app: Router,
    _removed: EventBus<ProductRemoved>,
}

fn station() -> Station {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        dir.path(),
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    let root = dir.path().join("products");
    let store = ProductStore::start_at(
        root.clone(),
        StoreOptions {
            database: Some(database.clone()),
            ..StoreOptions::new(64)
        },
        &threads,
    )
    .unwrap();
    let removed = EventBus::new();
    let index = ImageIndex::start(
        database.clone(),
        Arc::new(move |_| root.clone()),
        &store.stored_events(),
        &removed,
        64,
        &threads,
    )
    .unwrap();
    let app = router(context().with_images(index.clone(), database.clone()));
    Station {
        _dir: dir,
        threads,
        store,
        index,
        database,
        app,
        _removed: removed,
    }
}

impl Station {
    fn offer(&self, product: StoredProduct) {
        let mut product = Some(product);
        wait("the store takes it", || match self.store.offer(product.take().unwrap()) {
            Ok(()) => true,
            Err(back) => {
                product = Some(back);
                false
            }
        });
    }

    fn fill(&self) {
        self.offer(image("a.png", 0, "goes-18", "C02", "Full Disk", "complete"));
        self.offer(image("b.png", 10, "goes-19", "C02", "Mesoscale 1", "incomplete"));
        self.offer(image("c.png", 20, "goes-19", "C13", "Full Disk", "complete"));
        self.offer(image("d.png", 30, "goes-19", "C13", "Full Disk", "complete"));
        wait("indexed", || self.index.status().indexed == 4);
    }

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn names(body: &Value) -> String {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            // The time identifies the product: minute 0, 10, 20, 30.
            let time = item["time"].as_str().unwrap();
            match &time[14..16] {
                "13" => 'a',
                "23" => 'b',
                "33" => 'c',
                "43" => 'd',
                other => panic!("unexpected minute {other}"),
            }
        })
        .collect()
}

#[tokio::test]
async fn without_the_image_index_the_resources_are_not_implemented() {
    let app = router(context());
    for path in [PRODUCTS_PATH, PRODUCTS_STATUS_PATH, PRODUCTS_REINDEX_PATH] {
        let (status, body) = get(&app, path).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{path}");
        assert_eq!(body["error"]["code"], "api.not_implemented");
    }
}

#[tokio::test]
async fn the_list_is_newest_first_filtered_sorted_and_paged_on_the_server() {
    let station = station();
    station.fill();
    let app = &station.app;
    let (status, body) = get(app, PRODUCTS_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(names(&body), "dcba");
    assert_eq!(body["total"], 4);
    assert_eq!((body["offset"].as_u64(), body["limit"].as_u64()), (Some(0), Some(50)));
    assert_eq!(body["nextCursor"], Value::Null);
    let first = &body["items"][0];
    assert_eq!(first["satellite"], "goes-19");
    assert_eq!(first["channel"], "C13");
    assert_eq!(first["region"], "Full Disk");
    assert_eq!(first["productType"], "image-abi");
    assert_eq!(first["format"], "png");
    assert_eq!(first["status"], "complete");
    assert_eq!(first["media"], "image");
    assert_eq!(first["time"], "2023-11-14T22:43:20.000Z");
    assert_eq!(first["timeFromReception"], false);
    assert_eq!((first["widthPx"].as_u64(), first["heightPx"].as_u64(), first["bitDepth"].as_u64()), (Some(10), Some(20), Some(16)));
    assert_eq!(first["reception"], "reception-1");
    assert!(first["sizeBytes"].as_u64().unwrap() > 0);

    for (query, expected) in [
        ("satellite=goes-18", "a"),
        ("channel=C13", "dc"),
        ("region=Full%20Disk", "dca"),
        ("region=Full+Disk&channel=C02", "a"),
        ("type=image-abi&format=png", "dcba"),
        ("status=incomplete", "b"),
        ("media=other", ""),
        ("from=2023-11-14T22:23:20Z", "dcb"),
        ("to=2023-11-14T22:33:20Z", "ba"),
        ("from=2023-11-14T22:23:20Z&to=2023-11-14T22:43:20Z", "cb"),
        ("order=asc", "abcd"),
        ("sort=channel&order=asc", "badc"),
        ("sort=satellite", "adcb"),
    ] {
        let (status, body) = get(app, &format!("{PRODUCTS_PATH}?{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body}");
        assert_eq!(names(&body), expected, "{query}");
    }

    // Paging: the cursor and the offset give the same pages; the total is over every page.
    let (_, page1) = get(app, &format!("{PRODUCTS_PATH}?limit=3")).await;
    assert_eq!(names(&page1), "dcb");
    assert_eq!(page1["total"], 4);
    let cursor = page1["nextCursor"].as_str().unwrap();
    let (_, page2) = get(app, &format!("{PRODUCTS_PATH}?limit=3&cursor={cursor}")).await;
    assert_eq!(names(&page2), "a");
    assert_eq!(page2["nextCursor"], Value::Null);
    let (_, by_offset) = get(app, &format!("{PRODUCTS_PATH}?limit=3&offset=3")).await;
    assert_eq!(names(&by_offset), "a");
    let (_, beyond) = get(app, &format!("{PRODUCTS_PATH}?offset=40")).await;
    assert_eq!((names(&beyond).as_str(), beyond["total"].as_u64()), ("", Some(4)));
    station.stop();
}

#[tokio::test]
async fn invalid_parameters_are_refused_in_the_standard_error_format() {
    let station = station();
    station.fill();
    let long = "x".repeat(129);
    let cases: Vec<(String, &str, &str)> = vec![
        ("limit=0".into(), "limit", "image.invalid_page"),
        ("limit=201".into(), "limit", "image.invalid_page"),
        ("limit=abc".into(), "limit", "image.invalid_page"),
        ("offset=-1".into(), "offset", "image.invalid_page"),
        ("offset=10000001".into(), "offset", "image.invalid_page"),
        ("cursor=7".into(), "cursor", "image.invalid_page"),
        ("offset=1&cursor=o2".into(), "cursor", "image.invalid_page"),
        ("status=done".into(), "status", "image.invalid_filter"),
        ("media=video".into(), "media", "image.invalid_filter"),
        ("channel=".into(), "channel", "image.invalid_filter"),
        (format!("region={long}"), "region", "image.invalid_filter"),
        ("satellite=a%00b".into(), "satellite", "image.invalid_filter"),
        ("from=yesterday".into(), "from", "image.invalid_time"),
        ("to=2023-11-14".into(), "to", "image.invalid_time"),
        (
            "from=2023-11-14T22:43:20Z&to=2023-11-14T22:13:20Z".into(),
            "to",
            "image.invalid_time",
        ),
        ("sort=path".into(), "sort", "image.invalid_sort"),
        ("order=up".into(), "order", "image.invalid_sort"),
        ("path=/etc".into(), "query", "image.unknown_parameter"),
        ("limit=1&limit=2".into(), "query", "image.repeated_parameter"),
        ("channel=%ZZ".into(), "query", "image.malformed_query"),
        ("channel=%FF".into(), "query", "image.malformed_query"),
    ];
    for (query, field, code) in cases {
        let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "image.invalid_query", "{query}");
        assert_eq!(body["error"]["class"], "invalid_input");
        assert_eq!(body["error"]["fields"][0]["field"], field, "{query}");
        assert_eq!(body["error"]["fields"][0]["code"], code, "{query}");
        assert!(body["error"]["requestId"].is_string());
    }
    // Several problems are all reported.
    let (_, body) = get(&station.app, &format!("{PRODUCTS_PATH}?limit=0&status=x")).await;
    assert_eq!(body["error"]["fields"].as_array().unwrap().len(), 2);
    station.stop();
}

#[tokio::test]
async fn a_product_is_read_by_its_identifier_and_no_answer_shows_a_path() {
    let station = station();
    station.fill();
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let id = list["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 32);
    let (status, detail, text) = send(&station.app, Method::GET, &format!("{PRODUCTS_PATH}/{id}")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(detail["id"], id.as_str());
    assert_eq!(detail["checksumAlgorithm"], "sha256");
    assert_eq!(detail["checksum"].as_str().unwrap().len(), 64);
    assert_eq!(detail["plugin"], "goes-hrit");
    assert_eq!(detail["time"], list["items"][0]["time"]);
    let (_, _, list_text) = send(&station.app, Method::GET, PRODUCTS_PATH).await;
    for text in [text, list_text] {
        assert!(!text.contains("d.png"), "a file name leaked: {text}");
        assert!(!text.contains("products/"), "a path leaked: {text}");
        assert!(!text.contains('\\'), "a path leaked: {text}");
    }
    for bad in ["not-an-id", &"A".repeat(32), &"0".repeat(31), "..%2F..%2Fetc", &"g".repeat(32)] {
        let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{bad}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(body["error"]["code"], "image.invalid_identifier");
    }
    let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{}", "0".repeat(32))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.product_not_found");
    station.stop();
}

#[tokio::test]
async fn the_status_and_the_re_indexing_command_report_their_state() {
    let station = station();
    station.fill();
    let (status, body) = get(&station.app, PRODUCTS_STATUS_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["products"], 4);
    assert_eq!(body["indexed"], 4);
    assert!(matches!(body["state"].as_str(), Some("Available" | "Running")), "{body}");

    // No re-indexing yet: idle, and nothing to cancel.
    let (status, body) = get(&station.app, PRODUCTS_REINDEX_PATH).await;
    assert_eq!((status, body["state"].as_str()), (StatusCode::OK, Some("idle")));
    let (status, body, _) = send(&station.app, Method::POST, PRODUCTS_REINDEX_CANCEL_PATH).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "image.reindex_not_running");

    let (status, body, _) = send(&station.app, Method::POST, PRODUCTS_REINDEX_PATH).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(matches!(body["state"].as_str(), Some("running" | "finished")));
    wait("the re-indexing ends", || {
        station
            .index
            .reindex_report()
            .is_some_and(|r| r.state.name() == "finished")
    });
    let (status, body) = get(&station.app, PRODUCTS_REINDEX_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "finished");
    assert_eq!(body["filesSeen"], 4);
    assert_eq!(body["unchanged"], 4);
    assert_eq!(body["indexed"], 0);
    assert_eq!(body["errors"], 0);
    assert!(body["startedAt"].is_string() && body["finishedAt"].is_string());
    // The list is the same after it.
    let (_, after) = get(&station.app, PRODUCTS_PATH).await;
    assert_eq!(names(&after), "dcba");
    station.stop();
}

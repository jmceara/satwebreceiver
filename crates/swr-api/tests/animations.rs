// SPDX-License-Identifier: GPL-3.0-or-later

//! The animation export resources (task 222) over a real product store, database and image index:
//! the capabilities, a GIF export as a job that ends in a derived product downloaded through the
//! export resources, the subset of the frames, every refusal with the member at fault, the reading
//! and the cancelling of a job, and the originals left as they were. No test needs `ffmpeg`.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::too_many_lines, clippy::similar_names)]

use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, Response, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, SystemStatus, router};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image::{ImageIndex, WorkerOptions};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::{Area, ProductRemoved, ProductStore, StoreOptions, StoredProduct};
use tower::ServiceExt;

/// 2023-11-14T22:13:20Z.
const BASE: u64 = 1_700_000_000;
const EXPORTS: &str = "/api/v1/animations/exports";
const CAPABILITIES: &str = "/api/v1/animations/capabilities";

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
    // Requests in quick succession from one test client: the rate limiter (task 121) is tested
    // in `rate_limit.rs`.
    ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform,
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_rate_limits(swr_api::RateLimits::disabled())
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(240);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

struct Station {
    dir: tempfile::TempDir,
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
    let (cache, derived) = (dir.path().join("cache"), dir.path().join("derived"));
    let index = ImageIndex::start(
        database.clone(),
        Arc::new(move |area| match area {
            Area::Cache => cache.clone(),
            Area::Derived => derived.clone(),
            Area::Products => root.clone(),
        }),
        &store.stored_events(),
        &removed,
        64,
        WorkerOptions::fixed(16),
        &threads,
    )
    .unwrap();
    let app = router(context().with_images(index.clone(), database.clone()));
    Station {
        dir,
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
        wait("the store takes it", || {
            match self.store.offer(product.take().unwrap()) {
                Ok(()) => true,
                Err(back) => {
                    product = Some(back);
                    false
                }
            }
        });
    }

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

/// An 8-bit image whose pixel at (x, y) is `(x * 7 + y * 13) % 256`.
fn real_image(name: &str, width: u32, height: u32, minute: u64) -> StoredProduct {
    let pixels: Vec<u8> = (0..height as usize)
        .flat_map(|y| {
            (0..width as usize).map(move |x| u8::try_from((x * 7 + y * 13) % 256).unwrap())
        })
        .collect();
    let stamp =
        swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(BASE + minute * 60));
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes: swr_image::rendition::encode::png(&pixels, width, height).unwrap(),
        record: format!(
            "format=swr-product-record/1\nstatus=complete\nimage.channel=C13\nimage.region=Full Disk\n\
             image.time_utc={stamp}\nimage.format=png\nimage.columns={width}\nimage.lines={height}\n"
        ),
        received: UNIX_EPOCH + Duration::from_secs(BASE + minute * 60 + 5),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(BASE + minute * 60)),
        reception: Some("reception-1".to_owned()),
    }
}

async fn raw(app: &Router, method: Method, path: &str, body: Option<&Value>) -> Response<Body> {
    let mut request = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787");
    let body = match body {
        Some(value) => {
            request = request.header(header::CONTENT_TYPE, "application/json");
            Body::from(value.to_string())
        }
        None => Body::empty(),
    };
    app.clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap()
}

async fn bytes_of(response: Response<Body>) -> Vec<u8> {
    axum::body::to_bytes(response.into_body(), 64 << 20)
        .await
        .unwrap()
        .to_vec()
}

async fn json_of(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<&Value>,
) -> (StatusCode, Value) {
    let response = raw(app, method, path, body).await;
    let status = response.status();
    let bytes = bytes_of(response).await;
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

fn frames(station: &Station, count: u64) {
    for n in 0..count {
        station.offer(real_image(&format!("f{n}.png"), 64, 48, n * 10));
    }
    wait("the frames are indexed", || {
        station.index.status().indexed >= count
    });
}

fn body_for(extra: &Value) -> Value {
    let mut body = json!({
        "series": {
            "satellite": "goes-19", "productType": "image-abi", "channel": "C13",
            "region": "Full Disk",
            "from": "2023-11-14T00:00:00Z", "to": "2023-11-15T00:00:00Z"
        },
        "fps": 5, "maxSide": 256, "format": "gif", "dwellLastMs": 300
    });
    for (key, value) in extra.as_object().unwrap() {
        body[key] = value.clone();
    }
    body
}

async fn done(station: &Station, id: &str) -> Value {
    let path = format!("{EXPORTS}/{id}");
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (status, job) = json_of(&station.app, Method::GET, &path, None).await;
        assert_eq!(status, StatusCode::OK);
        if matches!(job["state"].as_str(), Some("done" | "failed" | "cancelled")) {
            return job;
        }
        assert!(Instant::now() < deadline, "the job did not end: {job}");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn without_the_image_index_the_export_resources_are_not_implemented() {
    let app = router(context());
    for (method, path) in [
        (Method::GET, CAPABILITIES),
        (Method::GET, "/api/v1/animations/exports/1"),
        (Method::DELETE, "/api/v1/animations/exports/1"),
    ] {
        let (status, body) = json_of(&app, method, path, None).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{path}");
        assert_eq!(body["error"]["code"], "api.not_implemented");
    }
    let (status, _) = json_of(&app, Method::POST, EXPORTS, Some(&body_for(&json!({})))).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test]
async fn the_capabilities_say_gif_is_available_and_mp4_unsupported_with_its_reason() {
    let station = station();
    frames(&station, 2);
    let (status, body) = json_of(&station.app, Method::GET, CAPABILITIES, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["gif"], true);
    assert_eq!(body["mp4"]["state"], "unsupported");
    assert!(body["mp4"]["reason"].as_str().unwrap().contains("ffmpeg"));
    assert_eq!(body["mp4"]["encoder"], Value::Null);
    let limits = &body["limits"];
    assert_eq!(limits["fps"], json!({"min": 1, "max": 20}));
    assert_eq!(limits["maxSide"]["min"], 256);
    assert_eq!(limits["dwellLastMs"]["max"], 2000);
    assert_eq!(limits["maxFrames"], 96);
    assert_eq!(limits["maxExportBytes"], 200 * 1024 * 1024);
    // MP4 is refused, never simulated.
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        EXPORTS,
        Some(&body_for(&json!({"format": "mp4"}))),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(body["error"]["code"], "image.export_unsupported");
    station.stop();
}

#[tokio::test]
async fn a_gif_export_is_a_job_that_ends_in_a_derived_product_the_export_resources_download() {
    let station = station();
    frames(&station, 3);
    let (status, job) = json_of(
        &station.app,
        Method::POST,
        EXPORTS,
        Some(&body_for(&json!({}))),
    )
    .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    assert_eq!(job["format"], "gif");
    assert_eq!(job["framesTotal"], 3);
    assert!(matches!(
        job["state"].as_str(),
        Some("queued" | "running" | "done")
    ));
    let id = job["id"].as_str().unwrap().to_owned();
    let job = done(&station, &id).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(
        (job["framesDone"].as_u64(), job["framesSkipped"].as_u64()),
        (Some(3), Some(0))
    );
    assert_eq!(job["error"], Value::Null);
    let product_id = job["productId"].as_str().unwrap().to_owned();

    // The product is listed as an animation, and the export resource of the product downloads it.
    let (_, product) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{product_id}"),
        None,
    )
    .await;
    assert_eq!(product["productType"], "animation", "{product}");
    assert_eq!(product["format"], "gif");
    let response = raw(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{product_id}/download"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/gif");
    let bytes = bytes_of(response).await;
    assert_eq!(&bytes[..6], b"GIF89a");
    // The first frame lists it as a derived version and serves the same file.
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products?type=image-abi&sort=time&order=asc",
        None,
    )
    .await;
    let first = list["items"][0]["id"].as_str().unwrap().to_owned();
    let (_, versions) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{first}/exports"),
        None,
    )
    .await;
    let version = versions["derived"]
        .as_array()
        .unwrap()
        .iter()
        .find(|v| v["id"] == product_id)
        .unwrap_or_else(|| panic!("{versions}"));
    assert_eq!(version["kind"], "animation");
    let again = raw(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{first}/exports/{product_id}/download"),
        None,
    )
    .await;
    assert_eq!(again.status(), StatusCode::OK);
    assert_eq!(bytes_of(again).await, bytes);
    station.stop();
}

#[tokio::test]
async fn a_subset_of_the_frames_is_taken_in_the_order_of_the_series() {
    let station = station();
    frames(&station, 4);
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products?sort=time&order=asc",
        None,
    )
    .await;
    let ids: Vec<String> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    let asked = json!({"frameIds": [ids[3], ids[1], ids[0]]});
    let (status, job) = json_of(&station.app, Method::POST, EXPORTS, Some(&body_for(&asked))).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    assert_eq!(job["framesTotal"], 3);
    let job = done(&station, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    station.stop();
}

#[tokio::test]
async fn a_request_that_is_not_valid_is_refused_naming_the_member() {
    let station = station();
    frames(&station, 2);
    let cases = [
        (json!({"fps": 0}), "fps"),
        (json!({"fps": 21}), "fps"),
        (json!({"maxSide": 255}), "maxSide"),
        (json!({"maxSide": 4000}), "maxSide"),
        (json!({"dwellLastMs": 2001}), "dwellLastMs"),
        (json!({"format": "webm"}), "format"),
        (json!({"frameIds": ["a".repeat(32)]}), "frameIds"),
        (
            json!({"series": {"satellite": "goes-19", "productType": "image-abi", "from": "x", "to": "2023-11-15T00:00:00Z"}}),
            "series.from",
        ),
        (
            json!({"series": {"satellite": "goes-19", "productType": "image-abi", "from": "2023-11-15T00:00:00Z", "to": "2023-11-14T00:00:00Z"}}),
            "series.to",
        ),
        (
            json!({"series": {"satellite": "goes-19", "productType": "image-abi", "from": "2023-11-01T00:00:00Z", "to": "2023-11-15T00:00:00Z"}}),
            "series.to",
        ),
        (
            json!({"series": {"satellite": "", "productType": "image-abi", "from": "2023-11-14T00:00:00Z", "to": "2023-11-15T00:00:00Z"}}),
            "series.satellite",
        ),
        // One frame only (the channel has one) is not an animation.
        (
            json!({"series": {"satellite": "goes-19", "productType": "image-abi", "channel": "C99", "from": "2023-11-14T00:00:00Z", "to": "2023-11-15T00:00:00Z"}}),
            "series",
        ),
    ];
    for (change, field) in cases {
        let (status, body) = json_of(
            &station.app,
            Method::POST,
            EXPORTS,
            Some(&body_for(&change)),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{change}: {body}");
        assert_eq!(body["error"]["code"], "image.invalid_export", "{change}");
        assert_eq!(
            body["error"]["fields"][0]["field"], field,
            "{change}: {body}"
        );
    }
    // An unknown member and a body that is not an object are malformed.
    let mut unknown = body_for(&json!({}));
    unknown["path"] = json!("/etc/passwd");
    let (status, body) = json_of(&station.app, Method::POST, EXPORTS, Some(&unknown)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "api.malformed_body");
    let (status, _) = json_of(&station.app, Method::POST, EXPORTS, Some(&json!([1]))).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
async fn a_job_is_read_and_cancelled_by_its_identifier() {
    let station = station();
    frames(&station, 2);
    let (status, body) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/animations/exports/12345",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.export_not_found");
    for path in [
        "/api/v1/animations/exports/x",
        "/api/v1/animations/exports/-1",
    ] {
        let (status, _) = json_of(&station.app, Method::DELETE, path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
    }
    let (_, job) = json_of(
        &station.app,
        Method::POST,
        EXPORTS,
        Some(&body_for(&json!({}))),
    )
    .await;
    let id = job["id"].as_str().unwrap().to_owned();
    assert_eq!(done(&station, &id).await["state"], "done");
    // Cancelling a job that has ended leaves it as it is.
    let (status, body) = json_of(
        &station.app,
        Method::DELETE,
        &format!("{EXPORTS}/{id}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["outcome"], "finished");
    assert_eq!(body["job"]["state"], "done");
    station.stop();
}

#[tokio::test]
async fn the_export_changes_no_original() {
    let station = station();
    frames(&station, 3);
    let before: Vec<Vec<u8>> = walk(&station.dir.path().join("products"));
    let (_, job) = json_of(
        &station.app,
        Method::POST,
        EXPORTS,
        Some(&body_for(&json!({}))),
    )
    .await;
    assert_eq!(
        done(&station, job["id"].as_str().unwrap()).await["state"],
        "done"
    );
    assert_eq!(walk(&station.dir.path().join("products")), before);
    station.stop();
}

fn walk(dir: &std::path::Path) -> Vec<Vec<u8>> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        for entry in std::fs::read_dir(&path).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else {
                files.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    files.sort();
    files.into_iter().map(|(_, bytes)| bytes).collect()
}

// ---- comparison animations and contact sheets (task 250) -----------------------------------------

const COMPOSITIONS: &str = "/api/v1/animations/compositions";

/// A 160 x 120 image of `channel` at `minute`, big enough for the cells of a composition.
fn channel_image(name: &str, channel: &str, minute: u64, shift: usize) -> StoredProduct {
    let mut product = real_image(name, 160, 120, minute);
    product.record = product
        .record
        .replace("image.channel=C13", &format!("image.channel={channel}"));
    let pixels: Vec<u8> = (0..120usize)
        .flat_map(|y| {
            (0..160usize)
                .map(move |x| u8::try_from((x * 3 + y * 2 + shift * 70) % 200 + 20).unwrap())
        })
        .collect();
    product.bytes = swr_image::rendition::encode::png(&pixels, 160, 120).unwrap();
    product
}

fn lines_for(channels: &[&str]) -> Value {
    Value::Array(
        channels
            .iter()
            .map(|channel| {
                json!({"satellite": "goes-19", "productType": "image-abi",
                    "channel": channel, "region": "Full Disk"})
            })
            .collect(),
    )
}

fn range() -> Value {
    json!({"from": "2023-11-14T00:00:00Z", "to": "2023-11-15T00:00:00Z"})
}

fn two_lines(station: &Station) {
    let mut count = 0;
    for (shift, channel) in ["C13", "C02"].into_iter().enumerate() {
        for minute in [0, 10, 20] {
            station.offer(channel_image(
                &format!("{channel}-{minute}.png"),
                channel,
                minute,
                shift,
            ));
            count += 1;
        }
    }
    wait("the frames are indexed", || {
        station.index.status().indexed >= count
    });
}

#[tokio::test]
async fn the_capabilities_list_the_layouts_the_styles_and_the_limits_of_the_comparisons() {
    let station = station();
    frames(&station, 2);
    let (_, body) = json_of(&station.app, Method::GET, CAPABILITIES, None).await;
    let composition = &body["composition"];
    assert_eq!(
        composition["layouts"],
        json!([
            {"id": "side", "panels": 2},
            {"id": "grid2x2", "panels": 4},
            {"id": "grid3x3", "panels": 9}
        ])
    );
    assert_eq!(
        composition["transitionStyles"],
        json!(["crossfade", "wipe"])
    );
    assert_eq!(composition["sheetFormats"], json!(["png", "jpeg"]));
    assert_eq!(composition["maxPanels"], 9);
    assert_eq!(composition["holdMs"], json!({"min": 0, "max": 5000}));
    assert_eq!(
        composition["transitionMs"],
        json!({"min": 100, "max": 5000})
    );
    assert_eq!(composition["toleranceSeconds"], 60);
    assert_eq!(composition["maxOutputFrames"], 900);
    assert_eq!(composition["maxSide"]["min"], 256);
    station.stop();
}

#[tokio::test]
async fn a_two_panel_animation_a_transition_and_a_contact_sheet_are_made_and_downloaded() {
    let station = station();
    two_lines(&station);
    // Two panels side by side.
    let body = json!({"kind": "panels", "range": range(), "lines": lines_for(&["C13", "C02"]),
        "layout": "side", "fps": 5, "maxSide": 512, "format": "gif"});
    let (status, job) = json_of(&station.app, Method::POST, COMPOSITIONS, Some(&body)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    assert_eq!(job["framesTotal"], 3);
    let job = done(&station, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["framesSkipped"], 0);
    let panels_id = job["productId"].as_str().unwrap().to_owned();
    let response = raw(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{panels_id}/download"),
        None,
    )
    .await;
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/gif");
    assert_eq!(&bytes_of(response).await[..6], b"GIF89a");

    // A wipe between the two renditions.
    let body = json!({"kind": "transition", "range": range(), "lines": lines_for(&["C13", "C02"]),
        "transition": {"style": "wipe", "holdMs": 200, "transitionMs": 400}, "fps": 5, "maxSide": 512});
    let (status, job) = json_of(&station.app, Method::POST, COMPOSITIONS, Some(&body)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    assert_eq!(job["framesTotal"], 12);
    let job = done(&station, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    assert_eq!(job["framesDone"], 12);
    assert_ne!(job["productId"].as_str().unwrap(), panels_id);

    // A contact sheet of the renditions of the first scan.
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products?type=image-abi&sort=time&order=asc&limit=2",
        None,
    )
    .await;
    let ids: Vec<String> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(ids.len(), 2);
    let body = json!({"kind": "contactSheet", "productIds": ids, "labels": ["First", null],
        "maxSide": 512});
    let (status, job) = json_of(&station.app, Method::POST, COMPOSITIONS, Some(&body)).await;
    assert_eq!(status, StatusCode::ACCEPTED, "{job}");
    assert_eq!(job["format"], "png");
    let job = done(&station, job["id"].as_str().unwrap()).await;
    assert_eq!(job["state"], "done", "{job}");
    let sheet_id = job["productId"].as_str().unwrap().to_owned();
    let (_, product) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{sheet_id}"),
        None,
    )
    .await;
    assert_eq!(product["productType"], "contact-sheet", "{product}");
    let response = raw(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{sheet_id}/download"),
        None,
    )
    .await;
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
    // Listed in the gallery with a thumbnail like any image.
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let response = raw(
            &station.app,
            Method::GET,
            &format!("/api/v1/products/{sheet_id}/thumbnail"),
            None,
        )
        .await;
        if response.status() == StatusCode::OK {
            break;
        }
        assert!(Instant::now() < deadline, "no thumbnail");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    station.stop();
}

#[tokio::test]
async fn a_composition_that_is_not_valid_is_refused_naming_the_member() {
    let station = station();
    two_lines(&station);
    let panels = |extra: Value| {
        let mut body = json!({"kind": "panels", "range": range(),
            "lines": lines_for(&["C13", "C02"]), "layout": "side"});
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    };
    let transition = |extra: Value| {
        let mut body = json!({"kind": "transition", "range": range(),
            "lines": lines_for(&["C13", "C02"]), "fps": 5});
        for (key, value) in extra.as_object().unwrap() {
            body[key] = value.clone();
        }
        body
    };
    let two = vec!["a".repeat(32), "b".repeat(32)];
    let cases = [
        (panels(json!({"layout": "grid4x4"})), "layout"),
        (
            panels(
                json!({"layout": "grid2x2", "lines": lines_for(&["C13", "C02", "C03", "C04", "C05"])}),
            ),
            "lines",
        ),
        (panels(json!({"lines": lines_for(&["C13"])})), "lines"),
        (
            panels(json!({"lines": lines_for(&["C99", "C13"])})),
            "lines[0]",
        ),
        (panels(json!({"fps": 0})), "fps"),
        (panels(json!({"maxSide": 100})), "maxSide"),
        (panels(json!({"format": "png"})), "format"),
        (
            panels(json!({"range": {"from": "x", "to": "2023-11-15T00:00:00Z"}})),
            "range.from",
        ),
        (
            panels(
                json!({"range": {"from": "2023-11-01T00:00:00Z", "to": "2023-11-15T00:00:00Z"}}),
            ),
            "range.to",
        ),
        (
            panels(
                json!({"lines": [{"satellite": "", "productType": "image-abi"},
                {"satellite": "goes-19", "productType": "image-abi"}]}),
            ),
            "lines[0].satellite",
        ),
        (transition(json!({"lines": lines_for(&["C13"])})), "lines"),
        (
            transition(json!({"transition": {"style": "dissolve"}})),
            "transition.style",
        ),
        (
            transition(json!({"transition": {"holdMs": 9000}})),
            "holdMs",
        ),
        (
            transition(json!({"transition": {"transitionMs": 20}})),
            "transitionMs",
        ),
        (transition(json!({"format": "jpeg"})), "format"),
        (
            json!({"kind": "contactSheet", "productIds": ["a".repeat(32)]}),
            "productIds",
        ),
        (
            json!({"kind": "contactSheet", "productIds": two}),
            "productIds",
        ),
        (
            json!({"kind": "contactSheet", "productIds": ["zz", "yy"]}),
            "productIds",
        ),
        (
            json!({"kind": "contactSheet",
                "productIds": (0..10).map(|n| format!("{n:032x}")).collect::<Vec<_>>()}),
            "productIds",
        ),
    ];
    for (body, field) in cases {
        let (status, reply) = json_of(&station.app, Method::POST, COMPOSITIONS, Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}: {reply}");
        assert_eq!(reply["error"]["code"], "image.invalid_export", "{body}");
        assert_eq!(
            reply["error"]["fields"][0]["field"], field,
            "{body}: {reply}"
        );
    }
    // Pictures of different times are not renditions of one scan.
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products?type=image-abi&sort=time&order=asc",
        None,
    )
    .await;
    let items = list["items"].as_array().unwrap();
    let (first, last) = (items[0]["id"].clone(), items[items.len() - 1]["id"].clone());
    let (status, reply) = json_of(
        &station.app,
        Method::POST,
        COMPOSITIONS,
        Some(&json!({"kind": "contactSheet", "productIds": [first, last]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{reply}");
    assert!(
        reply["error"]["fields"][0]["message"]
            .as_str()
            .unwrap()
            .contains("one scan")
    );
    // An unknown kind, an unknown member and a body that is not an object are malformed.
    for body in [
        json!({"kind": "collage"}),
        json!({"kind": "panels", "range": range(), "lines": [], "layout": "side", "path": "/etc"}),
        json!([1]),
    ] {
        let (status, reply) = json_of(&station.app, Method::POST, COMPOSITIONS, Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(reply["error"]["code"], "api.malformed_body", "{body}");
    }
    // MP4 is unsupported without a program here too.
    let (status, reply) = json_of(
        &station.app,
        Method::POST,
        COMPOSITIONS,
        Some(&panels(json!({"format": "mp4"}))),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{reply}");
    assert_eq!(reply["error"]["code"], "image.export_unsupported");
    station.stop();
}

#[tokio::test]
async fn without_the_image_index_the_composition_resource_is_not_implemented() {
    let app = router(context());
    let (status, body) = json_of(
        &app,
        Method::POST,
        COMPOSITIONS,
        Some(&json!({"kind": "contactSheet", "productIds": []})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
}

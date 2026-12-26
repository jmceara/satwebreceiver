// SPDX-License-Identifier: GPL-3.0-or-later

//! The enhancement resources (task 096) over a real product store, database and image index: the
//! list of operations, the preview of a chain, the derived version stored with its chain, the list
//! and the picture of the versions, the download of a version through the export resource, and the
//! refusals. The original is compared byte for byte before and after.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::too_many_lines)]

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
const OPERATIONS: &str = "/api/v1/image-operations";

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
fn real_image(name: &str, width: u32, height: u32) -> StoredProduct {
    let pixels: Vec<u8> = (0..height as usize)
        .flat_map(|y| {
            (0..width as usize).map(move |x| u8::try_from((x * 7 + y * 13) % 256).unwrap())
        })
        .collect();
    let stamp = swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(BASE));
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
        received: UNIX_EPOCH + Duration::from_secs(BASE + 5),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(BASE)),
        reception: Some("reception-1".to_owned()),
    }
}

fn words() -> StoredProduct {
    StoredProduct {
        kind: "emwin-text".to_owned(),
        record: "format=swr-product-record/1\nstatus=complete\n".to_owned(),
        bytes: b"WEATHER".to_vec(),
        product_time: None,
        ..real_image("t.txt", 8, 8)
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

async fn only_id(station: &Station) -> String {
    let (_, list) = json_of(&station.app, Method::GET, "/api/v1/products", None).await;
    list["items"][0]["id"].as_str().unwrap().to_owned()
}

fn gray_of(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let image = swr_image::rendition::decode::decode(png.to_vec()).unwrap();
    (image.width, image.height, image.pixels)
}

#[tokio::test]
async fn without_the_image_index_the_enhancement_resources_are_not_implemented() {
    let app = router(context());
    let (status, body) = json_of(&app, Method::GET, OPERATIONS, None).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
}

#[tokio::test]
async fn the_operations_are_listed_with_the_descriptors_the_forms_are_built_from() {
    let station = station();
    let (status, body) = json_of(&station.app, Method::GET, OPERATIONS, None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = body["operations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "invert",
            "crop",
            "rotate",
            "flip",
            "levels",
            "brightness",
            "contrast",
            "gamma",
            "sharpen",
            "median",
            "gaussian",
            "bilateral",
            "equalize",
            "percentile_stretch",
            "clahe",
            "overlay",
            "stretch",
            "lut",
            "colormap",
            "gradient",
            "annotate"
        ]
    );
    assert_eq!(
        (body["maxSteps"].as_u64(), body["minPreviewSide"].as_u64()),
        (Some(16), Some(64))
    );
    let levels = &body["operations"][4];
    assert_eq!(levels["version"], 1);
    assert_eq!(levels["bitDepth"], "preserved");
    assert_eq!(levels["channels"], "gray");
    assert_eq!(
        levels["parameters"][1],
        json!({"name": "whitePoint", "type": "integer", "min": 0, "max": 10000, "default": 10000, "scale": 100, "unit": "%"})
    );
    let rotate = &body["operations"][2]["parameters"][0];
    assert_eq!(rotate["type"], "choice");
    assert_eq!(rotate["options"], json!(["90", "180", "270"]));
    let (status, _) = json_of(
        &station.app,
        Method::GET,
        &format!("{OPERATIONS}?x=1"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
async fn a_preview_is_a_picture_of_the_chain_that_stores_nothing() {
    let station = station();
    station.offer(real_image("a.png", 40, 30));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let path = format!("/api/v1/products/{id}/enhancements/preview");
    let response = raw(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "invert"}], "maxSide": 512})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers["x-image-variant"], "enhancement-preview");
    assert_eq!(headers["x-image-width"], "40");
    assert_eq!(headers["x-image-height"], "30");
    assert_eq!(headers["x-source-width"], "40");
    assert_eq!(headers["x-image-bit-depth"], "8");
    assert_eq!(headers["x-image-reduced"], "false");
    assert!(
        headers[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    let (width, height, pixels) = gray_of(&bytes_of(response).await);
    assert_eq!((width, height), (40, 30));
    assert_eq!(u64::from(pixels[3 * 40 + 5]), 255 - (5 * 7 + 3 * 13));
    // An image that fits the size is not reduced; nothing was stored.
    let response = raw(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "rotate"}], "maxSide": 64})),
    )
    .await;
    assert_eq!(response.headers()["x-image-reduced"], "false");
    let (status, versions) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}/enhancements"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(versions["items"], json!([]));
    assert_eq!(versions["maxVersions"], 100);
    station.stop();
}

#[tokio::test]
async fn clahe_previews_stores_and_leaves_the_original_untouched() {
    let station = station();
    station.offer(real_image("a.png", 64, 48));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let original = bytes_of(
        raw(
            &station.app,
            Method::GET,
            &format!("/api/v1/products/{id}/download"),
            None,
        )
        .await,
    )
    .await;
    let chain =
        json!([{"id": "clahe", "parameters": {"tilesX": 4, "tilesY": 3, "clipLimit": 400}}]);
    let preview = raw(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements/preview"),
        Some(&json!({"chain": chain, "maxSide": 512})),
    )
    .await;
    assert_eq!(preview.status(), StatusCode::OK);
    assert_eq!(preview.headers()["x-image-bit-depth"], "8");
    let (width, height, pixels) = gray_of(&bytes_of(preview).await);
    assert_eq!((width, height), (64, 48));
    assert_eq!(pixels.len(), 64 * 48);
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements"),
        Some(&json!({"chain": chain})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let shown = &saved["version"]["chain"][0];
    assert_eq!(
        (&shown["id"], &shown["version"]),
        (&json!("clahe"), &json!(1))
    );
    assert_eq!(
        shown["parameters"],
        json!({"tilesX": 4, "tilesY": 3, "clipLimit": 400})
    );
    let after = bytes_of(
        raw(
            &station.app,
            Method::GET,
            &format!("/api/v1/products/{id}/download"),
            None,
        )
        .await,
    )
    .await;
    assert_eq!(original, after, "the original is never changed");
    station.stop();
}

#[tokio::test]
async fn the_histogram_of_a_chain_is_served_and_the_lines_never_received_are_left_out() {
    let station = station();
    // Ten lines were never received (fill 0); the others hold counts 100 to 109.
    let (width, height) = (20_u32, 20_u32);
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| {
            (0..width).map(move |x| {
                if y < 10 {
                    0
                } else {
                    u8::try_from(100 + x % 10).unwrap()
                }
            })
        })
        .collect();
    let mut product = real_image("h.png", width, height);
    product.bytes = swr_image::rendition::encode::png(&pixels, width, height).unwrap();
    product.record = product
        .record
        .replace("status=complete", "status=incomplete")
        + "image.fill_value=0
image.segments=2
image.segments_received=1
image.missing_lines=0-9
image.missing_line_count=10
";
    station.offer(product);
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let path = format!("/api/v1/products/{id}/enhancements/histogram");
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [], "bins": 256})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["bitDepth"], 8);
    assert_eq!(
        (body["total"].as_u64(), body["excluded"].as_u64()),
        (Some(200), Some(200))
    );
    assert_eq!(body["bins"].as_array().unwrap().len(), 256);
    assert_eq!(body["bins"][0], 0);
    assert_eq!(body["bins"][105], 20);
    // The equalized result is spread over the whole scale and the fill is still left out.
    let (_, body) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "equalize"}], "bins": 2})),
    )
    .await;
    assert_eq!(body["bins"].as_array().unwrap().len(), 2);
    assert_eq!(body["excluded"], 200);
    assert!(body["bins"][1].as_u64().unwrap() > 0);
    // What is wrong is named.
    for (request, field) in [
        (json!({"chain": [], "bins": 0}), "bins"),
        (json!({"chain": [], "bins": 2000}), "bins"),
        (json!({"chain": [], "maxSide": 10}), "maxSide"),
    ] {
        let (status, body) = json_of(&station.app, Method::POST, &path, Some(&request)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{request}");
        assert_eq!(body["error"]["fields"][0]["field"], field);
    }
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "percentile_stretch", "parameters": {"low": 900, "high": 100}}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["fields"][0]["field"], "chain[0]");
    station.stop();
}

#[tokio::test]
async fn a_chain_that_is_not_valid_names_its_step_and_parameter() {
    let station = station();
    station.offer(real_image("a.png", 20, 20));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let preview = format!("/api/v1/products/{id}/enhancements/preview");
    let save = format!("/api/v1/products/{id}/enhancements");
    let cases = [
        (json!({"chain": {"id": "invert"}}), "chain"),
        (json!({"chain": [{"id": "nope"}]}), "chain[0].id"),
        (
            json!({"chain": [{"id": "invert"}, {"id": "invert", "version": 9}]}),
            "chain[1].version",
        ),
        (
            json!({"chain": [{"id": "levels", "parameters": {"blackPoint": 20000}}]}),
            "chain[0].parameters.blackPoint",
        ),
        (
            json!({"chain": [{"id": "levels", "parameters": {"gamma": 1}}]}),
            "chain[0].parameters.gamma",
        ),
        (
            json!({"chain": [{"id": "rotate", "parameters": {"angle": "45"}}]}),
            "chain[0].parameters.angle",
        ),
        (
            json!({"chain": [{"id": "levels", "parameters": {"blackPoint": 9000, "whitePoint": 1000}}]}),
            "chain[0]",
        ),
        (
            json!({"chain": [{"id": "crop", "parameters": {"left": 6000, "right": 4000}}]}),
            "chain[0]",
        ),
        (
            json!({"chain": [{"id": "clahe", "parameters": {"tilesX": 0}}]}),
            "chain[0].parameters.tilesX",
        ),
        (
            json!({"chain": [{"id": "clahe", "parameters": {"clipLimit": 50}}]}),
            "chain[0].parameters.clipLimit",
        ),
        (json!({"chain": [{"id": "invert", "extra": 1}]}), "chain"),
    ];
    for (body, field) in cases {
        for path in [&preview, &save] {
            let (status, error) = json_of(&station.app, Method::POST, path, Some(&body)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body} {path}");
            assert_eq!(error["error"]["code"], "image.invalid_chain");
            assert_eq!(error["error"]["fields"][0]["field"], field, "{body}");
        }
    }
    // Too many steps, an empty chain to store, an unknown member, a size out of range.
    let long = json!({"chain": vec![json!({"id": "invert"}); 17]});
    assert_eq!(
        json_of(&station.app, Method::POST, &save, Some(&long))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        json_of(
            &station.app,
            Method::POST,
            &save,
            Some(&json!({"chain": []}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        json_of(
            &station.app,
            Method::POST,
            &save,
            Some(&json!({"chain": [], "extra": 1}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    for side in [0, 63, 2049, 100_000] {
        let (status, error) = json_of(
            &station.app,
            Method::POST,
            &preview,
            Some(&json!({"chain": [], "maxSide": side})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{side}");
        assert_eq!(error["error"]["fields"][0]["code"], "image.invalid_size");
    }
    // A step that leaves no image, found only when it is applied.
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        &save,
        Some(&json!({"chain": [{"id": "crop", "parameters": {"left": 9999}}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["fields"][0]["field"], "chain[0]");
    // The body must be JSON.
    assert_ne!(
        raw(&station.app, Method::POST, &save, None).await.status(),
        StatusCode::CREATED
    );
    // Nothing was stored by any of them.
    let (_, versions) = json_of(&station.app, Method::GET, &save, None).await;
    assert_eq!(versions["items"], json!([]));
    station.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_stored_version_has_its_chain_a_picture_a_download_and_leaves_the_original_untouched() {
    let station = station();
    station.offer(real_image("a.png", 40, 30));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let (_, detail) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}"),
        None,
    )
    .await;
    let original = std::fs::read_dir(station.dir.path().join("products"))
        .unwrap()
        .count();
    let checksum_before = detail["checksum"].clone();
    let download = |app: &Router, path: String| {
        let app = app.clone();
        async move { bytes_of(raw(&app, Method::GET, &path, None).await).await }
    };
    let original_before = download(&station.app, format!("/api/v1/products/{id}/download")).await;

    let save = format!("/api/v1/products/{id}/enhancements");
    let chain = json!([{"id": "levels", "parameters": {"blackPoint": 1000, "whitePoint": 9000}}, {"id": "rotate", "parameters": {"angle": "90"}}]);
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &save,
        Some(&json!({"chain": chain})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    assert_eq!(saved["created"], true);
    let version = &saved["version"];
    assert_eq!(version["kind"], "enhanced");
    assert_eq!(
        (
            version["widthPx"].as_u64(),
            version["heightPx"].as_u64(),
            version["bitDepth"].as_u64()
        ),
        (Some(30), Some(40), Some(8))
    );
    assert_eq!(version["available"], true);
    assert_eq!(version["checksumAlgorithm"], "sha256");
    assert!(
        version["fileName"]
            .as_str()
            .unwrap()
            .ends_with("_derived-enhanced.png")
    );
    let (_, shown) = (0, version["chain"].clone());
    assert_eq!(shown[0]["id"], "levels");
    assert_eq!(shown[0]["version"], 1);
    assert_eq!(
        shown[0]["parameters"],
        json!({"blackPoint": 1000, "whitePoint": 9000})
    );
    assert_eq!(shown[1]["parameters"], json!({"angle": "90"}));
    let version_id = version["id"].as_str().unwrap().to_owned();

    // The same chain again is the same version: 200, not stored twice.
    let (status, again) = json_of(
        &station.app,
        Method::POST,
        &save,
        Some(&json!({"chain": chain})),
    )
    .await;
    assert_eq!(
        (status, again["created"].clone()),
        (StatusCode::OK, json!(false))
    );
    assert_eq!(again["version"]["id"], version_id.as_str());

    // Listed with its chain.
    let (_, list) = json_of(&station.app, Method::GET, &save, None).await;
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["items"][0]["chain"], version["chain"]);

    // The export resource lists and downloads it under its own name, as a derived version.
    let (_, exports) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}/exports"),
        None,
    )
    .await;
    let derived = exports["derived"].as_array().unwrap();
    assert!(
        derived
            .iter()
            .any(|d| d["id"] == version_id.as_str() && d["kind"] == "enhanced")
    );
    let file = download(
        &station.app,
        format!("/api/v1/products/{id}/exports/{version_id}/download"),
    )
    .await;
    assert_eq!(&file[..8], b"\x89PNG\r\n\x1a\n");
    assert_eq!(
        swr_storage::files::checksum_of(&file),
        version["checksum"].as_str().unwrap()
    );

    // The picture of the version.
    let response = raw(
        &station.app,
        Method::GET,
        &format!("{save}/{version_id}/image"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-image-variant"], "enhanced-version");
    assert_eq!(response.headers()["x-image-width"], "30");
    let (width, height, _) = gray_of(&bytes_of(response).await);
    assert_eq!((width, height), (30, 40));
    let small = raw(
        &station.app,
        Method::GET,
        &format!("{save}/{version_id}/image?maxSide=1024"),
        None,
    )
    .await;
    assert_eq!(small.status(), StatusCode::OK);

    // The original is the same bytes with the same checksum, and nothing new in the products area.
    assert_eq!(
        download(&station.app, format!("/api/v1/products/{id}/download")).await,
        original_before
    );
    let (_, detail) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}"),
        None,
    )
    .await;
    assert_eq!(detail["checksum"], checksum_before);
    assert_eq!(
        std::fs::read_dir(station.dir.path().join("products"))
            .unwrap()
            .count(),
        original
    );
    station.stop();
}

#[tokio::test]
async fn what_cannot_be_enhanced_or_shown_is_refused_with_a_code() {
    let station = station();
    station.offer(words());
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let body = json!({"chain": [{"id": "invert"}]});
    for path in [
        format!("/api/v1/products/{id}/enhancements/preview"),
        format!("/api/v1/products/{id}/enhancements"),
    ] {
        let (status, error) = json_of(&station.app, Method::POST, &path, Some(&body)).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(error["error"]["code"], "image.not_an_image");
    }
    // An unknown product, an invalid identifier, a version that is not the product's.
    let none = "0".repeat(32);
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{none}/enhancements"),
        Some(&body),
    )
    .await;
    assert_eq!(
        (status, error["error"]["code"].clone()),
        (StatusCode::NOT_FOUND, json!("image.product_not_found"))
    );
    let (status, _) = json_of(
        &station.app,
        Method::POST,
        "/api/v1/products/zz/enhancements",
        Some(&body),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, error) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}/enhancements/{none}/image"),
        None,
    )
    .await;
    assert_eq!(
        (status, error["error"]["code"].clone()),
        (StatusCode::NOT_FOUND, json!("image.version_not_found"))
    );
    let (status, _) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}/enhancements/display/image"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}/enhancements/{none}/image?maxSide=7"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
async fn a_stored_version_is_listed_in_the_gallery_and_downloaded_as_a_derived_file() {
    let station = station();
    station.offer(real_image("a.png", 40, 30));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements"),
        Some(&json!({"chain": [{"id": "invert"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let version = saved["version"]["id"].as_str().unwrap().to_owned();
    // The version is a product of the gallery with the attributes of its original.
    let (_, all) = json_of(&station.app, Method::GET, "/api/v1/products", None).await;
    assert_eq!(all["total"], 2);
    let (_, only) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products?type=enhanced",
        None,
    )
    .await;
    assert_eq!(only["total"], 1);
    let item = &only["items"][0];
    assert_eq!(item["id"], version.as_str());
    assert_eq!(item["derivedFrom"], id.as_str());
    assert_eq!(
        (item["channel"].clone(), item["satellite"].clone()),
        (json!("C13"), json!("goes-19"))
    );
    assert_eq!(
        (
            item["widthPx"].as_u64(),
            item["heightPx"].as_u64(),
            item["bitDepth"].as_u64()
        ),
        (Some(40), Some(30), Some(8))
    );
    let (_, original) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}"),
        None,
    )
    .await;
    assert!(original.get("derivedFrom").is_none());
    // The viewer reads it like any image, and its download is named as a derived file.
    let response = raw(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version}/image"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let response = raw(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version}/download"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let disposition = response.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        disposition.contains("derived-enhanced") && !disposition.contains("original"),
        "{disposition}"
    );
    assert_eq!(response.headers()["x-export-version"], "derived-enhanced");
    let (_, exports) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version}/exports"),
        None,
    )
    .await;
    assert!(
        exports["original"]["fileName"]
            .as_str()
            .unwrap()
            .contains("derived-enhanced")
    );
    // The enhancement metadata is its source headers.
    let (_, metadata) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version}/metadata"),
        None,
    )
    .await;
    assert!(metadata.to_string().contains("enhance.parent"));
    station.stop();
}

#[tokio::test]
async fn the_legend_of_a_colour_map_chain_is_served_and_a_grayscale_chain_has_none() {
    let station = station();
    station.offer(real_image("legend.png", 120, 100));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let path = format!("/api/v1/products/{id}/enhancements/legend");
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "colormap", "parameters": {"preset": "viridis"}}, {"id": "annotate"}], "maxTicks": 5})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["colour"], true);
    // No image data function: the colours stand for counts, 0 to 255.
    assert_eq!(body["legend"]["unit"], "");
    assert_eq!(body["legend"]["kelvin"], false);
    assert!(body["legend"]["stops"].as_array().unwrap().len() >= 2);
    assert_eq!(body["legend"]["stops"][0]["color"], "#440154");
    let ticks = body["legend"]["ticks"].as_array().unwrap();
    assert!(!ticks.is_empty() && ticks.len() <= 5);
    assert_eq!(body["facts"]["satellite"], "goes-19");
    assert_eq!(body["facts"]["channel"], "C13");
    assert!(body["facts"]["time"].as_str().unwrap().ends_with(" UTC"));
    // A grayscale chain has no legend.
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "invert"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["colour"], false);
    assert!(body["legend"].is_null());
    // What is wrong is named.
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [], "maxTicks": 40})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["fields"][0]["field"], "maxTicks");
    let (status, _) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "nope"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
async fn a_chain_with_annotate_is_stored_with_the_band_below_the_image() {
    let station = station();
    station.offer(real_image("band.png", 200, 100));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let path = format!("/api/v1/products/{id}/enhancements");
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "colormap"}, {"id": "annotate", "parameters": {"language": "pt-BR"}}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["version"]["widthPx"], 200);
    assert!(body["version"]["heightPx"].as_u64().unwrap() > 100);
    // Annotate takes the legend only from a colour step: on a bare image it is the caption alone.
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        &path,
        Some(&json!({"chain": [{"id": "annotate", "parameters": {"position": "right"}}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert!(body["version"]["widthPx"].as_u64().unwrap() > 200);
    assert_eq!(body["version"]["heightPx"], 100);
    station.stop();
}

async fn ids_of(station: &Station) -> Vec<String> {
    let (_, list) = json_of(&station.app, Method::GET, "/api/v1/products", None).await;
    list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn the_processing_history_is_read_applied_again_and_deleted_without_touching_the_originals() {
    let station = station();
    station.offer(real_image("a.png", 40, 30));
    station.offer(real_image("b.png", 40, 30));
    wait("indexed", || station.index.status().indexed == 2);
    let ids = ids_of(&station).await;
    assert_eq!(ids.len(), 2);
    let (first, second) = (&ids[0], &ids[1]);
    let chain = json!([{"id": "levels", "parameters": {"blackPoint": 1000, "whitePoint": 9000}}, {"id": "flip"}]);
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{first}/enhancements"),
        Some(&json!({"chain": chain})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let version = saved["version"]["id"].as_str().unwrap().to_owned();

    // The history of the original: the version with its chain, versions, parent and date.
    let (status, history) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{first}/processing"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let items = history["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{history}");
    assert_eq!(items[0]["id"], version);
    assert_eq!(items[0]["kind"], "chain");
    assert_eq!(items[0]["chain"][0]["id"], "levels");
    assert_eq!(items[0]["chain"][0]["version"], 1);
    assert_eq!(items[0]["chain"][0]["parameters"]["whitePoint"], 9000);
    assert_eq!(items[0]["parents"][0]["id"], first.as_str());
    assert_eq!(items[0]["parents"][0]["available"], true);
    assert_eq!(items[0]["reapplicable"], true);
    assert!(items[0]["createdAt"].is_string() && items[0]["softwareVersion"].is_string());
    let (_, none) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{second}/processing"),
        None,
    )
    .await;
    assert!(none["items"].as_array().unwrap().is_empty());

    // The chain of one version; it is not a version of the other original.
    let (status, one) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{first}/processing/{version}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(one["chain"], items[0]["chain"]);
    let (status, refused) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{second}/processing/{version}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{refused}");
    assert_eq!(refused["error"]["code"], "image.version_not_found");

    // Applied again to the other original: a new version, then the same one.
    let again = format!("/api/v1/products/{second}/processing/{version}/reapply");
    let (status, applied) = json_of(&station.app, Method::POST, &again, None).await;
    assert_eq!(status, StatusCode::CREATED, "{applied}");
    assert_ne!(applied["version"]["id"], version.as_str());
    assert_eq!(applied["version"]["chain"], saved["version"]["chain"]);
    let (status, _) = json_of(&station.app, Method::POST, &again, None).await;
    assert_eq!(status, StatusCode::OK);
    let unknown = format!(
        "/api/v1/products/{second}/processing/{}/reapply",
        "0".repeat(32)
    );
    let (status, refused) = json_of(&station.app, Method::POST, &unknown, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{refused}");

    // Deleting: an original is refused, a derived version goes with its file and rows.
    let before = bytes_of(
        raw(
            &station.app,
            Method::GET,
            &format!("/api/v1/products/{first}/download"),
            None,
        )
        .await,
    )
    .await;
    let (status, refused) = json_of(
        &station.app,
        Method::DELETE,
        &format!("/api/v1/products/{first}/enhancements/{second}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{refused}");
    assert_eq!(refused["error"]["code"], "image.not_a_derived_version");
    let delete = format!("/api/v1/products/{first}/enhancements/{version}");
    let response = raw(&station.app, Method::DELETE, &delete, None).await;
    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    let (status, _) = json_of(&station.app, Method::DELETE, &delete, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (_, history) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{first}/processing"),
        None,
    )
    .await;
    assert!(history["items"].as_array().unwrap().is_empty());
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{first}/enhancements"),
        None,
    )
    .await;
    assert!(list["items"].as_array().unwrap().is_empty());
    // The version made on the other original and both originals are untouched.
    let (_, other) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{second}/processing"),
        None,
    )
    .await;
    assert_eq!(other["items"].as_array().unwrap().len(), 1);
    let after = bytes_of(
        raw(
            &station.app,
            Method::GET,
            &format!("/api/v1/products/{first}/download"),
            None,
        )
        .await,
    )
    .await;
    assert_eq!(before, after);
    station.stop();
}

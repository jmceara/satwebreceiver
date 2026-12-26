// SPDX-License-Identifier: GPL-3.0-or-later

//! The tables of the colour operations (task 103) over a real product store and image index: the
//! built-in catalog with its credits, the library of imported tables (import, refusals, listing,
//! removal), and the colour operations through the preview of a product with a real image data
//! function.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::format_push_string)]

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
const TABLES: &str = "/api/v1/image-tables";
/// The image data function of channel 13 of GOES-19 as received (recording of task 200).
const CH13_FUNCTION: &str = include_str!("../../swr-image/tests/data/data-functions/ch13.txt");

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
    let app = router(
        context()
            .with_storage(store.clone(), dir.path().to_path_buf())
            .with_images(index.clone(), database.clone()),
    );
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

/// An 8-bit image whose pixel at (x, y) is `(x * 7 + y * 13) % 256`, with the image data function
/// of channel 13 in its record when `function` is given.
fn real_image(name: &str, function: Option<&str>) -> StoredProduct {
    let (width, height) = (40_u32, 30_u32);
    let pixels: Vec<u8> = (0..height as usize)
        .flat_map(|y| {
            (0..width as usize).map(move |x| u8::try_from((x * 7 + y * 13) % 256).unwrap())
        })
        .collect();
    let stamp = swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(BASE));
    let mut record = format!(
        "format=swr-product-record/1\nstatus=complete\nimage.channel=C13\nimage.region=Full Disk\n\
         image.time_utc={stamp}\nimage.format=png\nimage.columns={width}\nimage.lines={height}\n"
    );
    if let Some(function) = function {
        let escaped = function.replace('\\', "\\\\").replace('\n', "\\x0A");
        record.push_str(&format!("lrit.data_function={escaped}\n"));
    }
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes: swr_image::rendition::encode::png(&pixels, width, height).unwrap(),
        record,
        received: UNIX_EPOCH + Duration::from_secs(BASE + 5),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(BASE)),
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

async fn only_id(station: &Station) -> String {
    let (_, list) = json_of(&station.app, Method::GET, "/api/v1/products", None).await;
    list["items"][0]["id"].as_str().unwrap().to_owned()
}

fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0_u32, |acc, (i, b)| acc | (u32::from(*b) << (16 - 8 * i)));
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(char::from(TABLE[((n >> (18 - 6 * k)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

#[tokio::test]
async fn without_the_storage_the_tables_are_not_implemented() {
    let app = router(context());
    let (status, body) = json_of(&app, Method::GET, TABLES, None).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
}

#[tokio::test]
async fn the_operations_include_the_colour_operations_with_their_text_parameters() {
    let station = station();
    let (status, body) = json_of(&station.app, Method::GET, "/api/v1/image-operations", None).await;
    assert_eq!(status, StatusCode::OK);
    let ops = body["operations"].as_array().unwrap();
    let ids: Vec<&str> = ops.iter().map(|o| o["id"].as_str().unwrap()).collect();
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
    let gradient = &ops[19];
    assert_eq!(gradient["channels"], "grayToColor");
    assert_eq!(gradient["parameters"][0]["name"], "preset");
    assert_eq!(gradient["parameters"][0]["type"], "choice");
    assert_eq!(gradient["parameters"][0]["options"][0], "custom");
    assert_eq!(gradient["parameters"][0]["default"], "goestools-ir");
    assert_eq!(
        gradient["parameters"][1],
        json!({"name": "custom", "type": "text", "maxLength": 8192, "unit": ""})
    );
    assert_eq!(ops[14]["channels"], "gray");
    station.stop();
}

#[tokio::test]
async fn the_catalog_lists_every_builtin_table_with_its_origin_and_license() {
    let station = station();
    let (status, body) = json_of(&station.app, Method::GET, TABLES, None).await;
    assert_eq!(status, StatusCode::OK);
    let builtin = body["builtin"].as_array().unwrap();
    assert_eq!(builtin.len(), 28);
    for entry in builtin {
        for field in ["source", "author", "license", "note"] {
            assert!(
                !entry["credit"][field].as_str().unwrap().is_empty(),
                "{} {field}",
                entry["id"]
            );
        }
    }
    let goestools = builtin.iter().find(|e| e["id"] == "goestools-ir").unwrap();
    assert_eq!(goestools["kind"], "gradient");
    assert_eq!(goestools["unit"], "K");
    assert_eq!(goestools["range"], json!({"min": 178.0, "max": 333.0}));
    assert!(
        goestools["credit"]["license"]
            .as_str()
            .unwrap()
            .contains("BSD-2-Clause")
    );
    let satdump = builtin.iter().find(|e| e["id"] == "satdump-ir").unwrap();
    assert_eq!(satdump["credit"]["license"], "GPL-3.0");
    assert_eq!(
        builtin
            .iter()
            .find(|e| e["id"] == "satdump-ir-transparent")
            .unwrap()["transparent"],
        true
    );
    assert_eq!(body["imported"], json!([]));
    assert_eq!(body["limits"]["maxBytes"], 65_536);
    assert_eq!(body["limits"]["maxImported"], 64);
    let (status, _) = json_of(&station.app, Method::GET, &format!("{TABLES}?x=1"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
async fn a_table_is_imported_listed_and_removed_and_nothing_else_is_written() {
    let station = station();
    let imported = json!({
        "kind": "gradient", "name": "My IR 13", "format": "text",
        "data": "stop 333 #000000\nstop 178 #ffffff\n",
    });
    let (status, body) = json_of(&station.app, Method::POST, TABLES, Some(&imported)).await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let item = &body["items"][0];
    assert_eq!(item["id"], "my-ir-13");
    assert_eq!(item["unit"], "K");
    assert_eq!(item["range"], json!({"min": 178.0, "max": 333.0}));
    assert_eq!(item["entries"], 2);
    assert!(
        item["definition"]
            .as_str()
            .unwrap()
            .contains("stop 178 #ffffff")
    );
    // The table is a small JSON file of the library folder, named after its identifier.
    let folder = station.dir.path().join("image-tables");
    let names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(names, ["my-ir-13.json"]);
    // The same name again is refused, and the first table is untouched.
    let (status, again) = json_of(&station.app, Method::POST, TABLES, Some(&imported)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(again["error"]["code"], "image.table_exists");
    let (_, listed) = json_of(&station.app, Method::GET, TABLES, None).await;
    assert_eq!(listed["imported"].as_array().unwrap().len(), 1);
    assert_eq!(listed["imported"][0]["definition"], item["definition"]);
    // Removing it, and only it.
    let (status, _) = json_of(
        &station.app,
        Method::DELETE,
        &format!("{TABLES}/my-ir-13"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = json_of(
        &station.app,
        Method::DELETE,
        &format!("{TABLES}/my-ir-13"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.table_not_found");
    let (status, _) = json_of(
        &station.app,
        Method::DELETE,
        &format!("{TABLES}/goestools-ir"),
        None,
    )
    .await;
    assert_eq!(
        status,
        StatusCode::NOT_FOUND,
        "a built-in table is not removable"
    );
    station.stop();
}

#[tokio::test]
async fn a_goestools_file_gives_one_table_per_block_and_a_png_strip_is_read() {
    let station = station();
    let conf = "[handler.gradient.ch13]\npoints = [ { units = 333, color = \"#000000\" }, { units = 178, color = \"#ffffff\" } ]\n[handler.gradient.ch07]\npoints = [ { units = 400, color = \"#000000\" }, { units = 190, color = \"#ffffff\" } ]\n";
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        TABLES,
        Some(&json!({"kind": "gradient", "name": "Station", "format": "goestools", "data": conf})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    let ids: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["station-ch13", "station-ch07"]);
    // A 1 x 3 RGB strip as a colour map, sent as base64.
    let strip = swr_image::enhance::png::encode(
        &swr_image_proc::Image::new_color(1, 3, 3, vec![255, 0, 0, 0, 255, 0, 0, 0, 255]).unwrap(),
        None,
    );
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        TABLES,
        Some(&json!({
            "kind": "colormap", "name": "strip", "format": "png-strip",
            "dataBase64": base64(&strip)
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{body}");
    assert_eq!(body["items"][0]["entries"], 3);
    assert_eq!(
        body["items"][0]["definition"].as_str().unwrap().trim(),
        "#ff0000 #00ff00 #0000ff"
    );
    station.stop();
}

#[tokio::test]
async fn what_is_not_a_valid_table_is_refused_and_leaves_nothing_behind() {
    let station = station();
    let cases = [
        (
            json!({"kind": "gradient", "name": "x", "format": "text", "data": "stop 1 #000000"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "gradient", "name": "x", "format": "text", "data": "stop 1 red\nstop 2 #fff"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "wheel", "name": "x", "format": "text", "data": "0 1"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "lut", "name": "x", "format": "zip", "data": "0 1"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "lut", "name": "../evil", "format": "text", "data": "0 65535"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "lut", "name": "", "format": "text", "data": "0 65535"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "lut", "name": "x", "format": "text"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "lut", "name": "x", "format": "text", "data": "0 1", "dataBase64": "AAE="}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "lut", "name": "x", "format": "png-strip", "dataBase64": "bm90IGEgcG5n"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "lut", "name": "x", "format": "png-strip", "dataBase64": "!!!!"}),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({"kind": "lut", "name": "x", "format": "text", "data": "0 1 2".repeat(30_000)}),
            StatusCode::PAYLOAD_TOO_LARGE,
        ),
        (
            json!({"kind": "lut", "name": "x", "format": "text", "data": "0 1", "surprise": 1}),
            StatusCode::BAD_REQUEST,
        ),
    ];
    for (body, expected) in &cases {
        let (status, error) = json_of(&station.app, Method::POST, TABLES, Some(body)).await;
        assert_eq!(status, *expected, "{body}: {error}");
    }
    // Within the body limit of the router but over the text a step can carry: refused, as a limit.
    let big: String = "0 ".repeat(5_000);
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        TABLES,
        Some(&json!({"kind": "lut", "name": "big", "format": "text", "data": big})),
    )
    .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS, "{error}");
    assert!(
        !station.dir.path().join("image-tables").exists()
            || std::fs::read_dir(station.dir.path().join("image-tables"))
                .unwrap()
                .count()
                == 0
    );
    station.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_gradient_colours_an_image_with_a_data_function_and_is_refused_without_one() {
    let station = station();
    station.offer(real_image("a.png", Some(CH13_FUNCTION)));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let preview = format!("/api/v1/products/{id}/enhancements/preview");
    let response = raw(
        &station.app,
        Method::POST,
        &preview,
        Some(&json!({"chain": [{"id": "gradient", "parameters": {"preset": "goestools-ir"}}], "maxSide": 512})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-image-channels"], "3");
    assert_eq!(response.headers()["x-image-width"], "40");
    let png = bytes_of(response).await;
    // An 8-bit RGB PNG (colour type 2), not the grayscale of the other previews.
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!((png[24], png[25]), (8, 2));
    // A colour map needs no data function and gives colour too.
    let response = raw(
        &station.app,
        Method::POST,
        &preview,
        Some(&json!({"chain": [{"id": "colormap", "parameters": {"preset": "viridis"}}]})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-image-channels"], "3");
    // A lookup table is still grayscale.
    let response = raw(
        &station.app,
        Method::POST,
        &preview,
        Some(&json!({"chain": [{"id": "lut", "parameters": {"preset": "s-curve"}}]})),
    )
    .await;
    assert_eq!(response.headers()["x-image-channels"], "1");
    // After a step that changes the counts the gradient has no physical value to read.
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        &preview,
        Some(&json!({"chain": [{"id": "invert"}, {"id": "gradient"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(error["error"]["fields"][0]["field"], "chain[1]");
    // A chain whose result is colour is stored as a version like any other (task 251): the answer
    // says it has 3 channels, and the list does too.
    let save = format!("/api/v1/products/{id}/enhancements");
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &save,
        Some(&json!({"chain": [{"id": "gradient"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    assert_eq!(saved["created"], true);
    assert_eq!(saved["version"]["channels"], 3);
    assert_eq!(saved["version"]["bitDepth"], 8);
    assert_eq!(saved["version"]["kind"], "enhanced");
    assert_eq!(
        (
            saved["version"]["widthPx"].as_u64(),
            saved["version"]["heightPx"].as_u64()
        ),
        (Some(40), Some(30))
    );
    let version = saved["version"]["id"].as_str().unwrap().to_owned();
    let (_, versions) = json_of(&station.app, Method::GET, &save, None).await;
    assert_eq!(versions["items"].as_array().unwrap().len(), 1);
    assert_eq!(versions["items"][0]["channels"], 3);
    assert_eq!(versions["items"][0]["id"], version.as_str());
    // The same chain again is the same version.
    let (status, again) = json_of(
        &station.app,
        Method::POST,
        &save,
        Some(&json!({"chain": [{"id": "gradient"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(
        (
            again["created"].clone(),
            again["version"]["channels"].clone()
        ),
        (json!(false), json!(3))
    );
    // A grayscale chain says it has one channel.
    let (status, gray) = json_of(
        &station.app,
        Method::POST,
        &save,
        Some(&json!({"chain": [{"id": "invert"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{gray}");
    assert_eq!(gray["version"]["channels"], 1);
    // The picture of the colour version is its RGB PNG.
    let response = raw(
        &station.app,
        Method::GET,
        &format!("{save}/{version}/image"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-image-channels"], "3");
    let png = bytes_of(response).await;
    assert_eq!((png[24], png[25]), (8, 2));
    // The version is a product: its pixel is the colour, there is no count and no calibration.
    let pixel = format!("/api/v1/products/{version}/pixel");
    let (status, body) =
        json_of(&station.app, Method::GET, &format!("{pixel}?x=3&y=4"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["channels"], 3);
    assert_eq!(body["color"].as_array().unwrap().len(), 3);
    assert!(
        body["color"]
            .as_array()
            .unwrap()
            .iter()
            .all(|v| v.as_u64().is_some_and(|n| n <= 255))
    );
    assert!(body.get("count").is_none(), "{body}");
    assert_eq!(
        (
            body["x"].as_u64(),
            body["y"].as_u64(),
            body["received"].clone()
        ),
        (Some(3), Some(4), json!(true))
    );
    let (status, body) = json_of(
        &station.app,
        Method::GET,
        &format!("{pixel}?x=40&y=0"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "image.pixel_out_of_range");
    let (status, product) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version}"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{product}");
    assert_eq!(
        product["calibration"],
        Value::Null,
        "a colour is not a measurement"
    );
    assert_eq!(product["bitDepth"], 8);
    // A table that cannot be read names its step before any image is touched.
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        &preview,
        Some(&json!({"chain": [{"id": "gradient", "parameters": {"preset": "custom", "custom": "stop 1 #000"}}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(error["error"]["fields"][0]["field"], "chain[0]");
    // A step after a colour step is refused.
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        &preview,
        Some(&json!({"chain": [{"id": "colormap"}, {"id": "invert"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(error["error"]["fields"][0]["field"], "chain[1]");
    station.stop();
}

#[tokio::test]
async fn a_gradient_on_an_image_with_no_data_function_says_it_has_no_physical_value() {
    let station = station();
    station.offer(real_image("a.png", None));
    wait("indexed", || station.index.status().indexed == 1);
    let id = only_id(&station).await;
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements/preview"),
        Some(&json!({"chain": [{"id": "gradient"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    let message = error["error"]["fields"][0]["message"].as_str().unwrap();
    assert!(message.contains("physical values"), "{message}");
    station.stop();
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The map layers of the viewer (task 246) over a real product store, database and image index: the
//! lines of an original with a native navigation, the layers and the graticule step asked for, an
//! image with no navigation, a derived version (inherited from its source since task 292, or refused
//! when its pixels moved), and every refusal with its stable code.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used, dead_code)]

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
#[allow(dead_code)]
const CATALOG: &str = "/api/v1/image-composites";
#[allow(dead_code)]
const RESOLVE: &str = "/api/v1/composites/resolve";
#[allow(dead_code)]
const PREVIEW: &str = "/api/v1/composites/preview";
#[allow(dead_code)]
const COMPOSITES: &str = "/api/v1/composites";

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

/// A source of a scan: its channel, region and status, the seconds after the base time, the plane its
/// pixels come from and its size.
#[derive(Clone, Copy)]
struct Spec {
    channel: &'static str,
    region: &'static str,
    status: &'static str,
    seconds: u64,
    k: usize,
    width: u32,
    height: u32,
}

impl Spec {
    const fn new(channel: &'static str, k: usize) -> Self {
        Self {
            channel,
            region: "FD",
            status: "complete",
            seconds: 0,
            k,
            width: 40,
            height: 30,
        }
    }

    fn product(&self) -> StoredProduct {
        let k = self.k;
        let pixels: Vec<u8> = (0..self.height as usize)
            .flat_map(|y| {
                (0..self.width as usize)
                    .map(move |x| u8::try_from((x * 7 + y * 13 + k * 61) % 256).unwrap())
            })
            .collect();
        let stamp = swr_storage::layout::utc_timestamp(
            UNIX_EPOCH + Duration::from_secs(BASE + self.seconds),
        );
        StoredProduct {
            plugin: "goes-hrit".to_owned(),
            satellite: Some("goes-19".to_owned()),
            kind: "image-abi".to_owned(),
            name: format!(
                "c{}-{}-{}-{}.png",
                self.channel, self.region, self.seconds, self.status
            ),
            bytes: swr_image::rendition::encode::png(&pixels, self.width, self.height).unwrap(),
            record: format!(
                "format=swr-product-record/1\nstatus={}\nimage.satellite=GOES-19\nimage.channel={}\n\
                 image.region={}\nimage.time_utc={stamp}\nimage.format=png\nimage.columns={}\n\
                 image.lines={}\nlrit.data_function={}\n",
                self.status,
                self.channel,
                self.region,
                self.width,
                self.height,
                include_str!("../../swr-image/tests/data/data-functions/ch13.txt")
                    .replace('\\', "\\\\")
                    .replace('\n', "\\x0A")
            ),
            received: UNIX_EPOCH + Duration::from_secs(BASE + self.seconds + 5),
            product_time: Some(UNIX_EPOCH + Duration::from_secs(BASE + self.seconds)),
            reception: Some("reception-1".to_owned()),
        }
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

/// Offers the sources and returns their identifiers in the order of `specs`.
async fn index_all(station: &Station, specs: &[Spec]) -> Vec<String> {
    let before = station.index.status().indexed;
    for spec in specs {
        station.offer(spec.product());
    }
    wait("the products are indexed", || {
        station.index.status().indexed == before + specs.len() as u64
    });
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products?limit=200&type=image-abi",
        None,
    )
    .await;
    specs
        .iter()
        .map(|spec| {
            list["items"]
                .as_array()
                .unwrap()
                .iter()
                .find(|item| {
                    item["channel"] == spec.channel
                        && item["region"] == spec.region
                        && item["status"] == spec.status
                        && item["time"].as_str().unwrap()
                            == swr_api::format_time(
                                UNIX_EPOCH + Duration::from_secs(BASE + spec.seconds),
                            )
                        && item["widthPx"] == spec.width
                })
                .unwrap_or_else(|| panic!("{} {} not listed", spec.channel, spec.region))["id"]
                .as_str()
                .unwrap()
                .to_owned()
        })
        .collect()
}

const NAVIGATION: &str = "lrit.segment.start_column=0\nlrit.segment.start_line=0\n\
    lrit.navigation.projection=geos(-75.0)\nlrit.navigation.column_scaling=218453\n\
    lrit.navigation.line_scaling=218453\nlrit.navigation.column_offset=30\n\
    lrit.navigation.line_offset=30\n";

/// A 60-pixel full disk, with or without its navigation record.
fn disk(navigated: bool) -> StoredProduct {
    let mut spec = Spec::new("13", 0);
    spec.width = 60;
    spec.height = 60;
    let mut product = spec.product();
    if navigated {
        product.record.push_str(NAVIGATION);
    }
    product
}

async fn only_product(station: &Station, product: StoredProduct) -> String {
    station.offer(product);
    wait("indexed", || station.index.status().indexed == 1);
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products?limit=10&type=image-abi",
        None,
    )
    .await;
    list["items"][0]["id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn the_layers_of_an_original_are_vectors_in_its_own_pixels() {
    let station = station();
    let id = only_product(&station, disk(true)).await;
    let path = format!("/api/v1/products/{id}/overlay");
    // The borders by default.
    let (status, body) = json_of(&station.app, Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["georeferenced"], true);
    assert_eq!(
        (body["widthPx"].as_u64(), body["heightPx"].as_u64()),
        (Some(60), Some(60))
    );
    assert_eq!(body["gridStepDegrees"], 10);
    assert!(body["credit"].as_str().unwrap().contains("Natural Earth"));
    let layers = body["layers"].as_array().unwrap();
    assert_eq!(layers.len(), 1);
    assert_eq!(layers[0]["id"], "borders");
    let lines = layers[0]["lines"].as_array().unwrap();
    assert!(!lines.is_empty());
    for line in lines {
        let flat = line.as_array().unwrap();
        assert!(flat.len() >= 4 && flat.len() % 2 == 0);
        // Every coordinate is within the image and a margin.
        assert!(
            flat.iter()
                .all(|v| (-17.0..=77.0).contains(&v.as_f64().unwrap())),
            "{flat:?}"
        );
    }
    // The three layers, in the order asked, with the step asked.
    let (status, body) = json_of(
        &station.app,
        Method::GET,
        &format!("{path}?layers=grid,borders,states&gridStep=15"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let ids: Vec<&str> = body["layers"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["grid", "borders", "states"]);
    assert_eq!(body["gridStepDegrees"], 15);
    assert!(!body["layers"][0]["lines"].as_array().unwrap().is_empty());
    // A finer graticule has more lines.
    let (_, fine) = json_of(
        &station.app,
        Method::GET,
        &format!("{path}?layers=grid&gridStep=5"),
        None,
    )
    .await;
    assert!(
        fine["layers"][0]["lines"].as_array().unwrap().len()
            > body["layers"][0]["lines"].as_array().unwrap().len()
    );
    // Nothing is stored and nothing changes: the image is still the original.
    assert_eq!(station.index.status().indexed, 1);
    station.stop();
}

#[tokio::test]
async fn an_image_without_navigation_and_a_moved_derived_version_say_why_nothing_is_drawn() {
    let station = station();
    let id = only_product(&station, disk(false)).await;
    let path = format!("/api/v1/products/{id}/overlay");
    let (status, body) = json_of(&station.app, Method::GET, &path, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["georeferenced"], false);
    assert!(body["reason"].as_str().unwrap().contains("navigation"));
    assert_eq!(body["layers"], json!([]));
    assert!(body.get("widthPx").is_none());
    station.stop();

    let station = crate::station();
    let id = only_product(&station, disk(true)).await;
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements"),
        Some(&json!({"chain": [{"id": "invert"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let version = saved["version"]["id"].as_str().unwrap();
    // A version whose pixels did not move inherits the layers of its source (task 292), named.
    let (status, body) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version}/overlay"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["georeferenced"], true, "{body}");
    assert_eq!(body["navigationFrom"]["id"], id.as_str());
    assert_eq!(body["navigationFrom"]["channel"], "13");
    let (_, original) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}/overlay"),
        None,
    )
    .await;
    assert_eq!(body["layers"], original["layers"]);
    assert!(original.get("navigationFrom").is_none());
    // A flipped version moved its pixels: it says so.
    let (status, flipped) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements"),
        Some(&json!({"chain": [{"id": "flip"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{flipped}");
    let flipped = flipped["version"]["id"].as_str().unwrap();
    let (status, body) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{flipped}/overlay"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["georeferenced"], false);
    assert!(
        body["reason"]
            .as_str()
            .unwrap()
            .contains("moved its pixels"),
        "{body}"
    );
    let (_, metadata) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{flipped}/metadata"),
        None,
    )
    .await;
    assert!(
        metadata["inherited"]["navigationReason"]
            .as_str()
            .unwrap()
            .contains("moved")
    );
    assert!(metadata["inherited"].get("valuesFrom").is_none());
    station.stop();
}

/// The metadata of a derived version names the sources it inherits from (task 292), and the pixel
/// of the version carries the count of the source pixel and the location in the inherited
/// navigation; an original has neither.
#[tokio::test]
async fn a_derived_version_reads_the_value_and_the_location_of_its_source() {
    let station = station();
    let id = only_product(&station, disk(true)).await;
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements"),
        Some(&json!({"chain": [{"id": "invert"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    let version = saved["version"]["id"].as_str().unwrap();
    let (status, metadata) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version}/metadata"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{metadata}");
    let inherited = &metadata["inherited"];
    assert_eq!(inherited["navigationFrom"]["id"], id.as_str());
    assert_eq!(inherited["navigationFrom"]["role"], "");
    assert_eq!(inherited["valuesFrom"]["id"], id.as_str());
    assert_eq!(inherited["valuesFrom"]["channel"], "13");
    assert_eq!(
        inherited["valuesFrom"]["calibration"]["quantity"],
        "brightness_temperature"
    );
    assert_eq!(inherited["valuesFrom"]["calibration"]["unit"], "K");
    assert!(inherited.get("navigationReason").is_none() && inherited.get("valuesReason").is_none());
    let (_, own) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}/metadata"),
        None,
    )
    .await;
    assert!(own.get("inherited").is_none());

    let (status, pixel) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version}/pixel?x=12&y=20"),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{pixel}");
    let source = &pixel["source"];
    assert_eq!(source["id"], id.as_str());
    assert_eq!(source["channel"], "13");
    assert_eq!(
        (source["x"].as_u64(), source["y"].as_u64()),
        (Some(12), Some(20))
    );
    assert_eq!(source["count"], (12 * 7 + 20 * 13) % 256);
    assert_eq!(source["received"], true);
    // The version is the inverse of its source: its own count is the complement.
    assert_eq!(pixel["count"], 255 - (12 * 7 + 20 * 13) % 256);
    let (_, original) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{id}/pixel?x=12&y=20"),
        None,
    )
    .await;
    assert_eq!(pixel["location"], original["location"]);
    assert_eq!(pixel["location"]["onDisk"], true);
    assert!(original.get("source").is_none());
    station.stop();
}

#[tokio::test]
async fn what_is_wrong_in_the_query_is_named_and_an_unknown_product_is_not_found() {
    let station = station();
    let id = only_product(&station, disk(true)).await;
    let path = format!("/api/v1/products/{id}/overlay");
    for (query, field, code) in [
        ("layers=rivers", "layers", "image.invalid_layers"),
        ("gridStep=0", "gridStep", "image.invalid_grid_step"),
        ("gridStep=31", "gridStep", "image.invalid_grid_step"),
        ("gridStep=ten", "gridStep", "image.invalid_grid_step"),
        ("opacity=1", "query", "image.unknown_parameter"),
        (
            "layers=grid&layers=borders",
            "query",
            "image.repeated_parameter",
        ),
    ] {
        let (status, body) =
            json_of(&station.app, Method::GET, &format!("{path}?{query}"), None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {body}");
        assert_eq!(body["error"]["fields"][0]["field"], field, "{query}");
        assert_eq!(body["error"]["fields"][0]["code"], code, "{query}");
    }
    let (status, _) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}/overlay", "0".repeat(32)),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    station.stop();
}

#[tokio::test]
async fn the_overlay_step_is_listed_and_burned_into_a_stored_version() {
    let station = station();
    let id = only_product(&station, disk(true)).await;
    let (_, operations) =
        json_of(&station.app, Method::GET, "/api/v1/image-operations", None).await;
    let overlay = operations["operations"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["id"] == "overlay")
        .unwrap();
    // Since task 249 the overlay can follow a colour step.
    assert_eq!(overlay["channels"], "any");
    let names: Vec<&str> = overlay["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "borders", "states", "grid", "gridStep", "colour", "width", "opacity"
        ]
    );
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements"),
        Some(&json!({"chain": [{"id": "overlay", "parameters": {"grid": true}}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    assert_eq!(saved["version"]["channels"], 1);
    // A crop before it moves the pixels: refused naming the step.
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{id}/enhancements/preview"),
        Some(&json!({"chain": [{"id": "crop", "parameters": {"left": 1000}}, {"id": "overlay"}], "maxSide": 64})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["fields"][0]["field"], "chain[1]");
    assert!(
        body["error"]["fields"][0]["message"]
            .as_str()
            .unwrap()
            .contains("navigation")
    );
    station.stop();
}

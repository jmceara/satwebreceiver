// SPDX-License-Identifier: GPL-3.0-or-later

//! The composite resources (task 247) over a real product store, database and image index: the
//! catalog of modes, examples and limits, the resolution of a recipe against a scan, the preview and
//! the storing of a composite with all its parents, and every refusal with its stable code. The
//! originals are compared byte for byte.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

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
const CATALOG: &str = "/api/v1/image-composites";
const RESOLVE: &str = "/api/v1/composites/resolve";
const PREVIEW: &str = "/api/v1/composites/preview";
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

fn scan() -> [Spec; 3] {
    [Spec::new("2", 1), Spec::new("13", 0), Spec::new("15", 2)]
}

async fn example_recipe(station: &Station, id: &str) -> Value {
    let (_, catalog) = json_of(&station.app, Method::GET, CATALOG, None).await;
    catalog["examples"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["id"] == id)
        .unwrap_or_else(|| panic!("no example {id}"))["recipe"]
        .clone()
}

/// The `sources` of a request for the slots a resolution found.
fn sources_from(resolved: &Value) -> Value {
    let mut map = serde_json::Map::new();
    for slot in resolved["slots"].as_array().unwrap() {
        assert_eq!(slot["status"], "found", "{slot}");
        map.insert(
            slot["slot"].as_str().unwrap().to_owned(),
            slot["product"]["id"].clone(),
        );
    }
    Value::Object(map)
}

#[tokio::test]
async fn the_catalog_lists_the_modes_the_labelled_examples_and_the_limits() {
    let station = station();
    let (status, body) = json_of(&station.app, Method::GET, CATALOG, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["schema"], 1);
    assert_eq!(body["toleranceSeconds"], 60);
    assert_eq!(body["modes"], json!(["blend", "layer", "dayNight"]));
    let examples = body["examples"].as_array().unwrap();
    let ids: Vec<&str> = examples.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "fc-ir-cold-tops-blend",
            "fc-ir-cold-tops-layer",
            "fc-day-ir-night"
        ]
    );
    for example in examples {
        assert_eq!(example["example"], true);
        assert!(
            example["note"]
                .as_str()
                .unwrap()
                .starts_with("Visual enhancement, not a calibrated product.")
        );
        assert!(!example["credit"].as_str().unwrap().is_empty());
        assert!(example["requires"].as_array().unwrap().len() >= 2);
    }
    assert_eq!(body["limits"]["maxOpacity"], 10_000);
    assert_eq!(body["limits"]["minElevationTenths"], -180);
    assert_eq!(body["limits"]["maxElevationTenths"], 900);
    assert_eq!(body["limits"]["minPreviewSide"], 64);
    // No parameter is accepted.
    let (status, _) = json_of(&station.app, Method::GET, &format!("{CATALOG}?x=1"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_composite_is_resolved_previewed_and_stored_with_every_parent() {
    let station = station();
    let ids = index_all(&station, &scan()).await;
    let mut before: Vec<Vec<u8>> = Vec::new();
    for id in &ids {
        let path = format!("/api/v1/products/{id}/download");
        before.push(bytes_of(raw(&station.app, Method::GET, &path, None).await).await);
    }

    // The slots of an example are found in the scan of an anchor.
    let (status, resolved) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipeId": "fc-ir-cold-tops-blend", "anchor": ids[0]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resolved}");
    assert_eq!(resolved["complete"], true);
    assert_eq!(resolved["anchor"], ids[0]);
    let slots = resolved["slots"].as_array().unwrap();
    assert!(
        slots
            .iter()
            .any(|s| s["slot"] == "top" && s["part"] == "top" && s["channel"] == "15")
    );
    assert!(
        slots
            .iter()
            .any(|s| s["part"] == "base" && s["role"].is_string())
    );
    let sources = sources_from(&resolved);
    let recipe = resolved["recipe"].clone();
    assert_eq!(recipe["mode"], json!({"type": "blend", "opacity": 5500}));

    // The preview is a picture of the composite.
    let response = raw(
        &station.app,
        Method::POST,
        PREVIEW,
        Some(&json!({"recipe": recipe, "sources": sources, "maxSide": 64})),
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers["x-image-variant"], "composite-preview");
    assert_eq!(headers["x-image-channels"], "3");
    assert!(!bytes_of(response).await.is_empty());

    // The save stores a version with every parent; 201, then 200 for the same one.
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        COMPOSITES,
        Some(&json!({"recipe": recipe, "sources": sources})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    assert_eq!(saved["kind"], "composite");
    assert_eq!(saved["created"], true);
    let version = &saved["version"];
    assert_eq!(version["derivation"], "composite");
    assert_eq!(version["kind"], "enhanced");
    assert_eq!(
        (version["bitDepth"].as_u64(), version["channels"].as_u64()),
        (Some(8), Some(3))
    );
    let parents = version["parents"].as_array().unwrap();
    assert_eq!(parents.len(), slots.len());
    assert!(
        parents
            .iter()
            .all(|p| p["slot"].is_string() && p["role"].is_null() && p["available"] == true)
    );
    assert!(
        parents
            .iter()
            .any(|p| p["slot"] == "top" && p["id"] == ids[2])
    );
    assert_eq!(
        version["recipe"], resolved["recipe"],
        "the recipe is read back from the metadata"
    );
    assert!(version["recipeDigest"].is_string());
    let version_id = version["id"].as_str().unwrap().to_owned();

    let (status, again) = json_of(
        &station.app,
        Method::POST,
        COMPOSITES,
        Some(&json!({"recipe": resolved["recipe"], "sources": sources})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{again}");
    assert_eq!(again["created"], false);
    assert_eq!(again["version"]["id"], version_id);

    // The version is listed among the enhancements of each source, the top one included.
    for id in &ids {
        let path = format!("/api/v1/products/{id}/enhancements");
        let (_, list) = json_of(&station.app, Method::GET, &path, None).await;
        let found = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["id"] == version_id);
        let found = found.unwrap_or_else(|| panic!("{id} does not list the composite"));
        assert_eq!(found["derivation"], "composite");
        assert!(
            found["parents"]
                .as_array()
                .unwrap()
                .iter()
                .all(|p| p["slot"].is_string())
        );
    }

    // The detail of the version in the viewer lists every parent by slot.
    let (_, detail) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version_id}"),
        None,
    )
    .await;
    let all = detail["derivedFromAll"]
        .as_array()
        .unwrap_or_else(|| panic!("no derivedFromAll: {detail}"));
    assert_eq!(all.len(), slots.len());
    assert!(
        all.iter()
            .all(|p| p["slot"].is_string() && p["role"].is_null())
    );
    assert!(all.iter().any(|p| p["slot"] == "top" && p["id"] == ids[2]));

    // The originals are untouched.
    for (n, id) in ids.iter().enumerate() {
        let path = format!("/api/v1/products/{id}/download");
        let after = bytes_of(raw(&station.app, Method::GET, &path, None).await).await;
        assert_eq!(after, before[n]);
    }
    station.stop();
}

#[tokio::test]
async fn a_missing_source_is_named_and_the_others_are_still_found() {
    let station = station();
    let ids = index_all(&station, &scan()[..2]).await;
    let (status, resolved) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipeId": "fc-ir-cold-tops-blend", "anchor": ids[0]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(resolved["complete"], false);
    let all = resolved["slots"].as_array().unwrap();
    let top = all.iter().find(|s| s["slot"] == "top").unwrap();
    assert_eq!(top["status"], "missing");
    assert_eq!(top["reason"]["code"], "source_missing");
    assert!(
        all.iter()
            .filter(|s| s["part"] == "base")
            .all(|s| s["status"] == "found")
    );
    station.stop();
}

#[tokio::test]
async fn sources_that_do_not_belong_to_one_scan_are_refused_naming_the_slot() {
    let station = station();
    let mut specs = scan();
    specs[2].seconds = 120;
    let ids = index_all(&station, &specs).await;
    let recipe = example_recipe(&station, "fc-ir-cold-tops-blend").await;
    let (_, resolved) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipe": recipe, "anchor": ids[0]})),
    )
    .await;
    // The infrared two minutes later is not in the scan of the anchor.
    assert_eq!(resolved["complete"], false);
    // Asking for it all the same is refused with the slot and the reason.
    let mut sources = serde_json::Map::new();
    for slot in resolved["slots"].as_array().unwrap() {
        let id = match slot["channel"].as_str().unwrap() {
            "2" => &ids[0],
            "13" => &ids[1],
            _ => &ids[2],
        };
        sources.insert(slot["slot"].as_str().unwrap().to_owned(), json!(id));
    }
    let (status, body) = json_of(
        &station.app,
        Method::POST,
        PREVIEW,
        Some(&json!({"recipe": recipe, "sources": sources})),
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    assert_eq!(body["error"]["code"], "image.composition_mismatch");
    assert_eq!(body["error"]["fields"][0]["field"], "sources.top");
    assert_eq!(body["error"]["fields"][0]["code"], "time_apart");
    station.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn what_is_wrong_in_a_request_is_named_with_a_stable_code() {
    let station = station();
    let ids = index_all(&station, &scan()).await;
    let recipe = example_recipe(&station, "fc-ir-cold-tops-blend").await;
    let (_, resolved) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipe": recipe, "anchor": ids[0]})),
    )
    .await;
    let sources = sources_from(&resolved);

    let post = |path: &'static str, body: Value| {
        let app = station.app.clone();
        async move { json_of(&app, Method::POST, path, Some(&body)).await }
    };
    let first = |body: &Value| {
        (
            body["error"]["code"].clone(),
            body["error"]["fields"][0]["field"].clone(),
            body["error"]["fields"][0]["code"].clone(),
        )
    };

    // An invalid recipe names the member.
    let mut bad = recipe.clone();
    bad["mode"] = json!({"type": "blend", "opacity": 20_000});
    let (status, body) = post(PREVIEW, json!({"recipe": bad, "sources": sources})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        first(&body),
        (
            json!("image.invalid_recipe"),
            json!("mode.opacity"),
            json!("parameter")
        )
    );
    let mut bad = recipe.clone();
    bad["top"]["chain"] = json!([{"id": "invert"}]);
    let (_, body) = post(COMPOSITES, json!({"recipe": bad, "sources": sources})).await;
    assert_eq!(
        first(&body),
        (
            json!("image.invalid_recipe"),
            json!("top.chain"),
            json!("not_colour")
        )
    );

    // A slot that the recipe does not have, and one that is missing.
    let mut extra = sources.clone();
    extra["nope"] = json!(ids[0]);
    let (status, body) = post(PREVIEW, json!({"recipe": recipe, "sources": extra})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        first(&body),
        (
            json!("image.composition_mismatch"),
            json!("sources.nope"),
            json!("source_unknown")
        )
    );
    let mut short = sources.clone();
    short.as_object_mut().unwrap().remove("top");
    let (status, body) = post(PREVIEW, json!({"recipe": recipe, "sources": short})).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        first(&body),
        (
            json!("image.composition_mismatch"),
            json!("sources.top"),
            json!("source_missing")
        )
    );

    // A product that does not exist, and an identifier that is not one.
    let mut gone = sources.clone();
    gone["top"] = json!("0".repeat(32));
    let (status, body) = post(PREVIEW, json!({"recipe": recipe, "sources": gone})).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(first(&body).1, json!("sources.top"));
    let mut wrong = sources.clone();
    wrong["top"] = json!("not-an-id");
    let (status, _) = post(PREVIEW, json!({"recipe": recipe, "sources": wrong})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // A size outside the range, unknown members, a recipe both given and named.
    let (status, body) = post(
        PREVIEW,
        json!({"recipe": recipe, "sources": sources, "maxSide": 10}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["fields"][0]["field"], "maxSide");
    let (status, _) = post(
        PREVIEW,
        json!({"recipe": recipe, "sources": sources, "extra": 1}),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let both = json!({"recipe": recipe, "recipeId": "fc-day-ir-night", "anchor": ids[0]});
    let (status, body) = post(RESOLVE, both).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(first(&body).1, json!("$"));
    let (status, body) = post(
        RESOLVE,
        json!({"recipeId": "no-such-recipe", "anchor": ids[0]}),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.recipe_not_found");

    // A layer on alpha whose top is an opaque gradient names the step.
    let mut opaque = recipe.clone();
    opaque["mode"] = json!({"type": "layer", "key": {"type": "alpha"}});
    let (status, body) = post(PREVIEW, json!({"recipe": opaque, "sources": sources})).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(
        first(&body),
        (
            json!("image.invalid_recipe"),
            json!("mode.key"),
            json!("step")
        )
    );

    // A day/night merge of images without navigation is refused as unavailable, not as a server fault.
    let (_, night) = post(
        RESOLVE,
        json!({"recipeId": "fc-day-ir-night", "anchor": ids[0]}),
    )
    .await;
    let night_sources = sources_from(&night);
    let (status, body) = post(
        PREVIEW,
        json!({"recipe": night["recipe"], "sources": night_sources}),
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    assert_eq!(body["error"]["code"], "image.enhancement_unavailable");
    station.stop();
}

#[tokio::test]
async fn without_the_image_index_the_composite_resources_are_not_implemented() {
    let app = router(context());
    let (status, body) = json_of(&app, Method::GET, CATALOG, None).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{body}");
}

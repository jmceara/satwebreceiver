// SPDX-License-Identifier: GPL-3.0-or-later

//! The RGB composition resources (task 104) over a real product store, database and image index:
//! the catalog of roles, examples and limits, the other images of a scan, the resolution of a
//! recipe, the preview and the storing of a composition with all its parents, the library of saved
//! recipes, and every refusal with its stable code. The originals are compared byte for byte.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::too_many_lines, clippy::cast_possible_truncation)]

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
const CATALOG: &str = "/api/v1/image-compositions";
const RESOLVE: &str = "/api/v1/compositions/resolve";
const PREVIEW: &str = "/api/v1/compositions/preview";
const COMPOSITIONS: &str = "/api/v1/compositions";
const RECIPES: &str = "/api/v1/composition-recipes";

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
                 image.lines={}\n",
                self.status, self.channel, self.region, self.width, self.height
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

/// An edit of the standard recipe, the member it makes invalid and the code of the refusal.
type Case = (Box<dyn Fn(&mut Value)>, &'static str, &'static str);

fn scan() -> [Spec; 3] {
    [Spec::new("13", 0), Spec::new("2", 1), Spec::new("7", 2)]
}

/// Red 13 inverted, green 2, blue 7, a mild brightening at the end.
fn standard() -> Value {
    json!({"schema": 1, "name": "Test composition", "description": "for the tests",
        "roles": {
            "red": {"channel": "13", "chain": [{"id": "invert"}]},
            "green": {"channel": "2"},
            "blue": {"channel": "7"}},
        "finish": [{"id": "gamma", "parameters": {"gamma": 120}}]})
}

fn sources(ids: &[String]) -> Value {
    json!({"red": ids[0], "green": ids[1], "blue": ids[2]})
}

/// The file called `name` under `directory`.
fn find_file(directory: &std::path::Path, name: &str) -> std::path::PathBuf {
    find_file_in(directory, name).unwrap_or_else(|| panic!("{name} not found"))
}

fn find_file_in(directory: &std::path::Path, name: &str) -> Option<std::path::PathBuf> {
    for entry in std::fs::read_dir(directory).ok()? {
        let path = entry.ok()?.path();
        if path.is_dir() {
            if let Some(found) = find_file_in(&path, name) {
                return Some(found);
            }
        } else if path.file_name().is_some_and(|n| n == name) {
            return Some(path);
        }
    }
    None
}

fn rgb_of(png: &[u8]) -> (u32, u32, Vec<u8>) {
    let samples = swr_image::rendition::decode::decode_samples_any(png.to_vec()).unwrap();
    assert_eq!(samples.channels, 3);
    (
        samples.width,
        samples.height,
        samples
            .samples
            .iter()
            .map(|&s| u8::try_from(s).unwrap())
            .collect(),
    )
}

fn fields_of(error: &Value) -> (String, String, String) {
    let field = &error["error"]["fields"][0];
    (
        error["error"]["code"].as_str().unwrap().to_owned(),
        field["field"].as_str().unwrap().to_owned(),
        field["code"].as_str().unwrap().to_owned(),
    )
}

#[tokio::test]
async fn without_the_image_index_the_composition_resources_are_not_implemented() {
    let app = router(context());
    let id = "0".repeat(32);
    let body = json!({"recipe": standard(), "sources": {"red": id, "green": id, "blue": id}});
    for (method, path, body) in [
        (Method::GET, CATALOG.to_owned(), None),
        (
            Method::GET,
            format!("/api/v1/products/{id}/scan-siblings"),
            None,
        ),
        (
            Method::POST,
            RESOLVE.to_owned(),
            Some(json!({"recipe": standard(), "anchor": id})),
        ),
        (Method::POST, PREVIEW.to_owned(), Some(body.clone())),
        (Method::POST, COMPOSITIONS.to_owned(), Some(body)),
        (Method::GET, RECIPES.to_owned(), None),
        (
            Method::PUT,
            format!("{RECIPES}/mine"),
            Some(json!({"recipe": standard()})),
        ),
        (Method::DELETE, format!("{RECIPES}/mine"), None),
    ] {
        let (status, error) = json_of(&app, method.clone(), &path, body.as_ref()).await;
        assert_eq!(status, StatusCode::NOT_IMPLEMENTED, "{method} {path}");
        assert_eq!(error["error"]["code"], "api.not_implemented");
    }
}

#[tokio::test]
async fn the_catalog_lists_the_roles_the_tolerance_the_examples_and_the_limits() {
    let station = station();
    let (status, body) = json_of(&station.app, Method::GET, CATALOG, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["roles"], json!(["red", "green", "blue"]));
    assert_eq!(
        (body["schema"].as_u64(), body["toleranceSeconds"].as_u64()),
        (Some(1), Some(60))
    );
    assert_eq!(body["recipes"], json!([]));
    // The built-in recipes are labelled as examples, not as calibrated products.
    let examples = body["examples"].as_array().unwrap();
    let ids: Vec<&str> = examples.iter().map(|e| e["id"].as_str().unwrap()).collect();
    assert_eq!(
        ids,
        [
            "ir-plain-7-13-15",
            "ir-plain-7-8-9",
            "visible-infrared-2-13",
            "meteor-lrpt-2-2-1",
            "false-colour-fc",
            "false-colour-fc-sat20",
            "false-colour-usradioguy",
            "false-colour-usradioguy-night",
            "false-colour-usradioguy-natural",
            "false-colour-himawari9",
            "false-colour-himawari9-night",
            "usrg-geocolor",
            "usrg-geofusion",
            "usrg-geocolor-himawari9",
            "usrg-geofusion-himawari9",
            "split-window-difference",
            "day-cloud-convection",
            "day-rocket-plume",
            "nighttime-microphysics"
        ]
    );
    for example in examples {
        assert_eq!(example["example"], true);
        assert!(
            example["note"]
                .as_str()
                .unwrap()
                .starts_with("Example, not a calibrated product.")
        );
        assert_eq!(example["recipe"]["schema"], 1);
        assert!(example["requires"].as_array().unwrap().len() >= 2);
    }
    assert_eq!(
        body["limits"],
        json!({
            "maxRecipes": 64, "maxRecipeBytes": 65_536, "maxIdChars": 48, "maxNameChars": 60,
            "maxDescriptionChars": 200, "maxChannelChars": 16, "maxSteps": 16,
            "minPreviewSide": 64, "maxPreviewSide": 2_048, "maxVersions": 100
        })
    );
    let (status, error) = json_of(&station.app, Method::GET, &format!("{CATALOG}?x=1"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(error["error"]["code"], "image.invalid_query");
    station.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn saved_recipes_are_validated_stored_listed_replaced_and_removed() {
    let station = station();
    let put = |id: &str| format!("{RECIPES}/{id}");
    let (status, created) = json_of(
        &station.app,
        Method::PUT,
        &put("my-recipe"),
        Some(&json!({"recipe": standard()})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{created}");
    assert_eq!(created["created"], true);
    let saved = &created["recipe"];
    assert_eq!(
        (
            saved["id"].as_str(),
            saved["name"].as_str(),
            saved["example"].as_bool()
        ),
        (Some("my-recipe"), Some("Test composition"), Some(false))
    );
    assert_eq!(saved["description"], "for the tests");
    // Stored in canonical form: every parameter written out.
    assert_eq!(
        saved["recipe"]["roles"]["red"]["chain"][0],
        json!({"id": "invert", "version": 1, "parameters": {}})
    );
    let on_disk = station
        .dir
        .path()
        .join("image-recipes")
        .join("my-recipe.json");
    assert!(on_disk.is_file());

    // The catalog and the list carry it; one can be read by its identifier.
    let (_, catalog) = json_of(&station.app, Method::GET, CATALOG, None).await;
    assert_eq!(catalog["recipes"][0]["id"], "my-recipe");
    let (status, list) = json_of(&station.app, Method::GET, RECIPES, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list["items"].as_array().unwrap().len(), 1);
    assert_eq!(list["examples"].as_array().unwrap().len(), 19);
    assert_eq!(list["maxRecipes"], 64);
    let (status, one) = json_of(&station.app, Method::GET, &put("my-recipe"), None).await;
    assert_eq!(
        (status, one["recipe"].clone()),
        (StatusCode::OK, saved["recipe"].clone())
    );
    let (status, example) =
        json_of(&station.app, Method::GET, &put("ir-plain-7-13-15"), None).await;
    assert_eq!(
        (status, example["example"].clone()),
        (StatusCode::OK, json!(true))
    );

    // An identifier that is taken is refused, replaced only when the request says so.
    let (status, error) = json_of(
        &station.app,
        Method::PUT,
        &put("my-recipe"),
        Some(&json!({"recipe": standard()})),
    )
    .await;
    assert_eq!(
        (status, error["error"]["code"].clone()),
        (StatusCode::CONFLICT, json!("image.recipe_exists"))
    );
    let mut other = standard();
    other["name"] = json!("Renamed");
    let (status, replaced) = json_of(
        &station.app,
        Method::PUT,
        &put("my-recipe"),
        Some(&json!({"recipe": other, "replace": true})),
    )
    .await;
    assert_eq!(
        (
            status,
            replaced["created"].clone(),
            replaced["recipe"]["name"].clone()
        ),
        (StatusCode::OK, json!(false), json!("Renamed"))
    );
    assert_eq!(replaced["recipe"]["createdAt"], saved["createdAt"]);
    // A built-in example's identifier is taken for good.
    let (status, error) = json_of(
        &station.app,
        Method::PUT,
        &put("ir-plain-7-13-15"),
        Some(&json!({"recipe": standard(), "replace": true})),
    )
    .await;
    assert_eq!(
        (status, error["error"]["code"].clone()),
        (StatusCode::CONFLICT, json!("image.recipe_exists"))
    );

    // A recipe that is not valid names the member (a path into the recipe); nothing is written.
    let mut bad = standard();
    bad["roles"]["green"]["channel"] = json!("1 3");
    let (status, error) = json_of(
        &station.app,
        Method::PUT,
        &put("bad"),
        Some(&json!({"recipe": bad})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        fields_of(&error),
        (
            "image.invalid_recipe".into(),
            "roles.green.channel".into(),
            "channel".into()
        )
    );
    for id in ["Bad", "a%20b", "a--b", "-a", "..", &"a".repeat(49)] {
        let (status, error) = json_of(
            &station.app,
            Method::PUT,
            &put(id),
            Some(&json!({"recipe": standard()})),
        )
        .await;
        assert!(
            status == StatusCode::BAD_REQUEST || status == StatusCode::NOT_FOUND,
            "{id}: {status}"
        );
        if status == StatusCode::BAD_REQUEST {
            assert_eq!(fields_of(&error).1, "id", "{id}");
        }
    }
    let (status, _) = json_of(
        &station.app,
        Method::PUT,
        &put("extra"),
        Some(&json!({"recipe": standard(), "x": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(
        !station
            .dir
            .path()
            .join("image-recipes")
            .join("bad.json")
            .exists()
    );
    assert_eq!(
        std::fs::read_dir(station.dir.path().join("image-recipes"))
            .unwrap()
            .count(),
        1
    );

    // Removal: a saved recipe goes, a built-in example and an unknown identifier are not found.
    let (status, _) = json_of(&station.app, Method::DELETE, &put("my-recipe"), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(!on_disk.exists());
    for id in [
        "my-recipe",
        "ir-plain-7-13-15",
        "never-saved",
        "Not%20Valid",
    ] {
        let (status, error) = json_of(&station.app, Method::DELETE, &put(id), None).await;
        assert_eq!(
            (status, error["error"]["code"].clone()),
            (StatusCode::NOT_FOUND, json!("image.recipe_not_found")),
            "{id}"
        );
    }
    let (status, error) = json_of(&station.app, Method::GET, &put("my-recipe"), None).await;
    assert_eq!(
        (status, error["error"]["code"].clone()),
        (StatusCode::NOT_FOUND, json!("image.recipe_not_found"))
    );

    // The library is bounded.
    for n in 0..64 {
        let (status, _) = json_of(
            &station.app,
            Method::PUT,
            &put(&format!("r{n}")),
            Some(&json!({"recipe": standard()})),
        )
        .await;
        assert_eq!(status, StatusCode::CREATED, "{n}");
    }
    let (status, error) = json_of(
        &station.app,
        Method::PUT,
        &put("one-more"),
        Some(&json!({"recipe": standard()})),
    )
    .await;
    assert_eq!(
        (status, error["error"]["code"].clone()),
        (
            StatusCode::TOO_MANY_REQUESTS,
            json!("image.recipe_library_full")
        )
    );
    let (status, _) = json_of(
        &station.app,
        Method::PUT,
        &put("r5"),
        Some(&json!({"recipe": standard(), "replace": true})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = json_of(&station.app, Method::GET, &format!("{RECIPES}?x=1"), None).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn the_images_of_a_scan_are_found_and_a_recipe_is_resolved_against_them() {
    let station = station();
    let specs = [
        Spec::new("13", 0),
        Spec {
            seconds: 30,
            ..Spec::new("13", 3)
        },
        Spec::new("2", 1),
        Spec::new("7", 2),
        Spec {
            status: "incomplete",
            ..Spec::new("15", 4)
        },
        Spec {
            region: "M1",
            ..Spec::new("9", 5)
        },
        Spec {
            seconds: 600,
            ..Spec::new("9", 7)
        },
    ];
    let ids = index_all(&station, &specs).await;

    let (status, siblings) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}/scan-siblings", ids[0]),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{siblings}");
    assert_eq!(siblings["toleranceSeconds"], 60);
    assert_eq!(siblings["anchor"]["id"], ids[0].as_str());
    let items = siblings["items"].as_array().unwrap();
    let channels: Vec<&str> = items
        .iter()
        .map(|i| i["channel"].as_str().unwrap())
        .collect();
    assert_eq!(
        channels,
        ["2", "7", "13", "15"],
        "one per channel, in channel order"
    );
    let thirteen = &items[2];
    assert_eq!(
        (
            thirteen["id"].as_str(),
            thirteen["anchor"].clone(),
            thirteen["offsetMs"].clone(),
            thirteen["usable"].clone()
        ),
        (Some(ids[0].as_str()), json!(true), json!(0), json!(true))
    );
    assert_eq!(thirteen["reason"], Value::Null);
    assert_eq!(
        (thirteen["widthPx"].as_u64(), thirteen["bitDepth"].as_u64()),
        (Some(40), Some(8))
    );
    let fifteen = &items[3];
    assert_eq!(fifteen["usable"], false);
    // Its record says nothing of its missing parts: not usable (ADR-037).
    assert_eq!(fifteen["coverageKnown"], false);
    assert_eq!(thirteen["coverageKnown"], false);
    assert_eq!(fifteen["reason"]["code"], "source_incomplete");
    assert!(!fifteen["reason"]["message"].as_str().unwrap().is_empty());
    // From the second file of channel 13 the offsets are relative to it.
    let (_, from_other) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}/scan-siblings", ids[1]),
        None,
    )
    .await;
    let two = from_other["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["channel"] == "2")
        .unwrap();
    assert_eq!(two["offsetMs"], -30_000);
    let (status, _) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}/scan-siblings?x=1", ids[0]),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, error) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}/scan-siblings", "0".repeat(32)),
        None,
    )
    .await;
    assert_eq!(
        (status, error["error"]["code"].clone()),
        (StatusCode::NOT_FOUND, json!("image.product_not_found"))
    );
    let (status, _) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products/zz/scan-siblings",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    // The standard recipe finds its three files in the scan of the anchor.
    let (status, resolved) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipe": standard(), "anchor": ids[0]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{resolved}");
    assert_eq!(resolved["complete"], true);
    assert_eq!(resolved["toleranceSeconds"], 60);
    let roles = resolved["roles"].as_array().unwrap();
    let found: Vec<(&str, &str, &str, &str)> = roles
        .iter()
        .map(|r| {
            (
                r["role"].as_str().unwrap(),
                r["channel"].as_str().unwrap(),
                r["status"].as_str().unwrap(),
                r["product"]["id"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("red", "13", "found", ids[0].as_str()),
            ("green", "2", "found", ids[2].as_str()),
            ("blue", "7", "found", ids[3].as_str())
        ]
    );
    assert_eq!(roles[0]["product"]["offsetMs"], 0);
    assert_eq!(resolved["recipe"]["roles"]["red"]["chain"][0]["version"], 1);

    // A channel that was not received and a channel that is incomplete.
    let mut wants = standard();
    wants["roles"]["green"]["channel"] = json!("9");
    wants["roles"]["blue"]["channel"] = json!("15");
    let (_, resolved) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipe": wants, "anchor": ids[0]})),
    )
    .await;
    assert_eq!(resolved["complete"], false);
    let roles = resolved["roles"].as_array().unwrap();
    assert_eq!(roles[0]["status"], "found");
    assert_eq!(
        (
            roles[1]["status"].clone(),
            roles[1]["reason"]["code"].clone()
        ),
        (json!("missing"), json!("source_missing"))
    );
    assert_eq!(
        (
            roles[2]["status"].clone(),
            roles[2]["reason"]["code"].clone()
        ),
        (json!("refused"), json!("source_incomplete"))
    );
    assert!(roles[1].get("product").is_none());

    // By the identifier of a built-in example: it needs channels 7, 13 and 15, and 15 is incomplete.
    let (status, example) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipeId": "ir-plain-7-13-15", "anchor": ids[0]})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{example}");
    let statuses: Vec<&str> = example["roles"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["status"].as_str().unwrap())
        .collect();
    assert_eq!(statuses, ["found", "found", "refused"]);
    // By the identifier of a saved recipe.
    let (status, _) = json_of(
        &station.app,
        Method::PUT,
        &format!("{RECIPES}/mine"),
        Some(&json!({"recipe": standard()})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipeId": "mine", "anchor": ids[0]})),
    )
    .await;
    assert_eq!(
        (status, saved["complete"].clone()),
        (StatusCode::OK, json!(true))
    );

    // The refusals: neither or both of recipe and recipeId, an unknown or malformed recipeId, a
    // recipe that is not valid, an unknown anchor, an unknown member.
    for body in [
        json!({"anchor": ids[0]}),
        json!({"recipe": standard(), "recipeId": "mine", "anchor": ids[0]}),
    ] {
        let (status, error) = json_of(&station.app, Method::POST, RESOLVE, Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert_eq!(
            fields_of(&error),
            ("image.invalid_recipe".into(), "$".into(), "missing".into())
        );
    }
    for id in ["never-saved", "Not Valid", ".."] {
        let (status, error) = json_of(
            &station.app,
            Method::POST,
            RESOLVE,
            Some(&json!({"recipeId": id, "anchor": ids[0]})),
        )
        .await;
        assert_eq!(
            (status, error["error"]["code"].clone()),
            (StatusCode::NOT_FOUND, json!("image.recipe_not_found")),
            "{id}"
        );
    }
    let mut bad = standard();
    bad["finish"] = json!([{"id": "colormap"}]);
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipe": bad, "anchor": ids[0]})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        fields_of(&error),
        (
            "image.invalid_recipe".into(),
            "finish[0]".into(),
            "colour_operation".into()
        )
    );
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipe": standard(), "anchor": "0".repeat(32)})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        fields_of(&error),
        (
            "image.product_not_found".into(),
            "anchor".into(),
            "image.product_not_found".into()
        )
    );
    let (status, _) = json_of(
        &station.app,
        Method::POST,
        RESOLVE,
        Some(&json!({"recipe": standard(), "anchor": ids[0], "x": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
async fn a_preview_is_an_rgb_picture_of_the_composition_that_stores_nothing() {
    let station = station();
    let specs = [
        Spec {
            width: 400,
            height: 300,
            ..Spec::new("13", 0)
        },
        Spec {
            width: 400,
            height: 300,
            ..Spec::new("2", 1)
        },
        Spec {
            width: 200,
            height: 150,
            ..Spec::new("7", 2)
        },
    ];
    let ids = index_all(&station, &specs).await;
    let body = json!({"recipe": standard(), "sources": sources(&ids), "maxSide": 100});
    let response = raw(&station.app, Method::POST, PREVIEW, Some(&body)).await;
    assert_eq!(response.status(), StatusCode::OK);
    let headers = response.headers().clone();
    assert_eq!(headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(headers["x-image-variant"], "composition-preview");
    assert_eq!(headers["x-image-channels"], "3");
    assert_eq!(headers["x-image-bit-depth"], "8");
    assert_eq!(
        (
            headers["x-image-width"].to_str().unwrap(),
            headers["x-image-height"].to_str().unwrap()
        ),
        ("100", "75")
    );
    assert_eq!(
        (
            headers["x-source-width"].to_str().unwrap(),
            headers["x-source-height"].to_str().unwrap()
        ),
        ("400", "300")
    );
    assert_eq!(headers["x-image-reduced"], "true");
    assert!(
        headers[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("no-store")
    );
    let (width, height, _) = rgb_of(&bytes_of(response).await);
    assert_eq!((width, height), (100, 75));
    // The size of the preview is the size of the version, scaled: the default side shows the whole.
    let whole = raw(
        &station.app,
        Method::POST,
        PREVIEW,
        Some(&json!({"recipe": standard(), "sources": sources(&ids)})),
    )
    .await;
    assert_eq!(whole.headers()["x-image-width"], "400");
    assert_eq!(whole.headers()["x-image-reduced"], "false");
    // Nothing was stored.
    let (_, versions) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}/enhancements", ids[0]),
        None,
    )
    .await;
    assert_eq!(versions["items"], json!([]));
    assert!(!station.dir.path().join("derived").exists());

    // The refusals of the request itself.
    for side in [0, 63, 2049] {
        let (status, error) = json_of(
            &station.app,
            Method::POST,
            PREVIEW,
            Some(&json!({"recipe": standard(), "sources": sources(&ids), "maxSide": side})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{side}");
        assert_eq!(error["error"]["fields"][0]["code"], "image.invalid_size");
    }
    let (status, _) = json_of(
        &station.app,
        Method::POST,
        PREVIEW,
        Some(&json!({"recipe": standard(), "sources": {"red": ids[0], "green": ids[1]}})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = json_of(
        &station.app,
        Method::POST,
        PREVIEW,
        Some(&json!({"recipe": standard(), "sources": sources(&ids), "x": 1})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let mut unknown = sources(&ids);
    unknown["green"] = json!("0".repeat(32));
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        PREVIEW,
        Some(&json!({"recipe": standard(), "sources": unknown})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        fields_of(&error),
        (
            "image.product_not_found".into(),
            "sources.green".into(),
            "image.product_not_found".into()
        )
    );
    let mut malformed = sources(&ids);
    malformed["blue"] = json!("not-an-id");
    let (status, error) = json_of(
        &station.app,
        Method::POST,
        PREVIEW,
        Some(&json!({"recipe": standard(), "sources": malformed})),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(fields_of(&error).1, "sources.blue");
    station.stop();
}

#[tokio::test]
async fn an_invalid_recipe_is_refused_with_the_member_at_fault_by_every_resource() {
    let station = station();
    let ids = index_all(&station, &scan()).await;
    let cases: [Case; 8] = [
        (Box::new(|r| r["schema"] = json!(2)), "schema", "schema"),
        (Box::new(|r| r["name"] = json!("")), "name", "name"),
        (
            Box::new(|r| r["roles"]["green"]["channel"] = json!("a b")),
            "roles.green.channel",
            "channel",
        ),
        (
            Box::new(|r| r["roles"]["red"]["chain"] = json!([{"id": "rotate"}])),
            "roles.red.chain[0]",
            "geometry_in_role_chain",
        ),
        (
            Box::new(|r| r["roles"]["blue"]["chain"] = json!([{"id": "gradient"}])),
            "roles.blue.chain[0]",
            "colour_operation",
        ),
        (
            Box::new(|r| {
                r["finish"] =
                    json!([{"id": "invert"}, {"id": "gamma", "parameters": {"gamma": 5}}]);
            }),
            "finish[1].parameters.gamma",
            "parameter",
        ),
        (
            Box::new(|r| r["finish"] = json!([{"id": "blur"}])),
            "finish[0].id",
            "unknown_operation",
        ),
        (
            Box::new(|r| r["extra"] = json!(1)),
            "extra",
            "unknown_member",
        ),
    ];
    for (edit, field, code) in &cases {
        let mut recipe = standard();
        edit(&mut recipe);
        for (path, body) in [
            (PREVIEW, json!({"recipe": recipe, "sources": sources(&ids)})),
            (
                COMPOSITIONS,
                json!({"recipe": recipe, "sources": sources(&ids)}),
            ),
            (RESOLVE, json!({"recipe": recipe, "anchor": ids[0]})),
        ] {
            let (status, error) = json_of(&station.app, Method::POST, path, Some(&body)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path} {field}");
            assert_eq!(
                fields_of(&error),
                (
                    "image.invalid_recipe".to_owned(),
                    (*field).to_owned(),
                    (*code).to_owned()
                ),
                "{path}"
            );
        }
    }
    // A step the recipe allows but the image cannot take (found only when it is applied).
    let mut thin = standard();
    thin["roles"]["green"]["chain"] =
        json!([{"id": "levels", "parameters": {"blackPoint": 10, "whitePoint": 15}}]);
    for path in [PREVIEW, COMPOSITIONS] {
        let (status, error) = json_of(
            &station.app,
            Method::POST,
            path,
            Some(&json!({"recipe": thin, "sources": sources(&ids)})),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert_eq!(
            fields_of(&error),
            (
                "image.invalid_recipe".into(),
                "roles.green.chain[0]".into(),
                "step".into()
            )
        );
    }
    station.stop();
}

/// The chain applied after the combination (task 273): the map overlay and the legend band only,
/// refused with its step as `post[N]`; an overlay needs the navigation the test images do not have;
/// an empty chain is no chain (the same version as without it).
#[tokio::test]
async fn the_chain_after_the_combination_is_checked_by_the_preview_and_the_save() {
    let station = station();
    let ids = index_all(&station, &scan()).await;
    for path in [PREVIEW, COMPOSITIONS] {
        let body =
            json!({"recipe": standard(), "sources": sources(&ids), "post": [{"id": "invert"}]});
        let (status, error) = json_of(&station.app, Method::POST, path, Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert_eq!(
            fields_of(&error),
            (
                "image.invalid_chain".into(),
                "post[0].id".into(),
                "image.invalid_chain".into()
            ),
            "{path}"
        );
        let body = json!({"recipe": standard(), "sources": sources(&ids),
            "post": [{"id": "overlay", "parameters": {"grid": true, "gridStep": 99}}]});
        let (status, error) = json_of(&station.app, Method::POST, path, Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert_eq!(fields_of(&error).1, "post[0].parameters.gridStep", "{path}");
        let body =
            json!({"recipe": standard(), "sources": sources(&ids), "post": [{"id": "overlay"}]});
        let (status, error) = json_of(&station.app, Method::POST, path, Some(&body)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert_eq!(
            fields_of(&error),
            (
                "image.invalid_chain".into(),
                "post[0]".into(),
                "image.invalid_chain".into()
            ),
            "{path}: the test images have no navigation"
        );
    }
    let (status, first) = json_of(
        &station.app,
        Method::POST,
        COMPOSITIONS,
        Some(&json!({"recipe": standard(), "sources": sources(&ids), "post": []})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, again) = json_of(
        &station.app,
        Method::POST,
        COMPOSITIONS,
        Some(&json!({"recipe": standard(), "sources": sources(&ids)})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["version"]["id"], again["version"]["id"]);
    station.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn sources_that_do_not_belong_together_are_refused_by_the_preview_and_the_save() {
    let station = station();
    let good = index_all(&station, &scan()).await;
    let far = index_all(
        &station,
        &[Spec {
            seconds: 61,
            ..Spec::new("7", 13)
        }],
    )
    .await;
    let region = index_all(
        &station,
        &[Spec {
            region: "M1",
            ..Spec::new("2", 11)
        }],
    )
    .await;
    let incomplete = index_all(
        &station,
        &[Spec {
            status: "incomplete",
            ..Spec::new("2", 14)
        }],
    )
    .await;
    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{}/enhancements", good[1]),
        Some(&json!({"chain": [{"id": "invert"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let derived = saved["version"]["id"].as_str().unwrap().to_owned();

    let cases: [([&str; 3], &str, &str); 5] = [
        ([&good[0], &good[1], &far[0]], "sources.blue", "time_apart"),
        (
            [&good[0], &region[0], &good[2]],
            "sources.green",
            "region_different",
        ),
        (
            [&good[0], &incomplete[0], &good[2]],
            "sources.green",
            "source_incomplete",
        ),
        (
            [&good[0], &derived, &good[2]],
            "sources.green",
            "source_derived",
        ),
        (
            [&good[1], &good[0], &good[2]],
            "sources.red",
            "channel_wrong",
        ),
    ];
    let before =
        std::fs::read_dir(station.dir.path().join("derived")).map_or(0, std::iter::Iterator::count);
    for (ids, field, code) in &cases {
        let body = json!({"recipe": standard(), "sources": {"red": ids[0], "green": ids[1], "blue": ids[2]}});
        for path in [PREVIEW, COMPOSITIONS] {
            let (status, error) = json_of(&station.app, Method::POST, path, Some(&body)).await;
            assert_eq!(status, StatusCode::CONFLICT, "{path} {code}");
            assert_eq!(
                fields_of(&error),
                (
                    "image.composition_mismatch".to_owned(),
                    (*field).to_owned(),
                    (*code).to_owned()
                ),
                "{path}"
            );
            assert!(
                !error["error"]["fields"][0]["message"]
                    .as_str()
                    .unwrap()
                    .is_empty()
            );
        }
    }
    assert_eq!(
        std::fs::read_dir(station.dir.path().join("derived")).map_or(0, std::iter::Iterator::count),
        before
    );
    station.stop();
}

#[tokio::test]
#[allow(clippy::too_many_lines)]
async fn a_composition_is_stored_with_all_its_parents_and_listed_under_each_of_them() {
    let station = station();
    let ids = index_all(&station, &scan()).await;
    let original_path = |id: &str| format!("/api/v1/products/{id}/download");
    let mut before = Vec::new();
    for id in &ids {
        before.push(bytes_of(raw(&station.app, Method::GET, &original_path(id), None).await).await);
    }

    let body = json!({"recipe": standard(), "sources": sources(&ids)});
    let (status, saved) = json_of(&station.app, Method::POST, COMPOSITIONS, Some(&body)).await;
    assert_eq!(status, StatusCode::CREATED, "{saved}");
    assert_eq!(
        (saved["kind"].as_str(), saved["created"].as_bool()),
        (Some("composition"), Some(true))
    );
    assert_eq!(
        (
            saved["gridWidthPx"].as_u64(),
            saved["gridHeightPx"].as_u64()
        ),
        (Some(40), Some(30))
    );
    let version = &saved["version"];
    let version_id = version["id"].as_str().unwrap().to_owned();
    assert_eq!(version["kind"], "enhanced", "the product type is unchanged");
    assert_eq!(version["derivation"], "composition");
    assert_eq!(
        (
            version["channels"].as_u64(),
            version["bitDepth"].as_u64(),
            version["widthPx"].as_u64(),
            version["heightPx"].as_u64()
        ),
        (Some(3), Some(8), Some(40), Some(30))
    );
    assert_eq!(version["chain"], Value::Null);
    assert_eq!(version["available"], true);
    assert_eq!(version["recipe"], saved["version"]["recipe"]);
    assert_eq!(version["recipe"]["name"], "Test composition");
    assert_eq!(version["recipeDigest"].as_str().unwrap().len(), 8);
    assert_ne!(
        version["recipeDigest"], version["digest"],
        "the file digest covers the sources too"
    );
    let parents = version["parents"].as_array().unwrap();
    assert_eq!(
        parents
            .iter()
            .map(|p| (
                p["role"].as_str().unwrap(),
                p["id"].as_str().unwrap(),
                p["channel"].as_str().unwrap(),
                p["available"].as_bool().unwrap()
            ))
            .collect::<Vec<_>>(),
        [
            ("red", ids[0].as_str(), "13", true),
            ("green", ids[1].as_str(), "2", true),
            ("blue", ids[2].as_str(), "7", true)
        ]
    );
    assert!(
        parents
            .iter()
            .all(|p| p["checksum"].as_str().unwrap().len() == 64)
    );
    assert!(
        version["fileName"]
            .as_str()
            .unwrap()
            .ends_with("_derived-enhanced.png")
    );

    // Saving it again is the same version (200, nothing written twice); a renamed recipe too.
    let (status, again) = json_of(&station.app, Method::POST, COMPOSITIONS, Some(&body)).await;
    assert_eq!(
        (
            status,
            again["created"].clone(),
            again["version"]["id"].clone()
        ),
        (StatusCode::OK, json!(false), json!(version_id))
    );
    let mut renamed = standard();
    renamed["name"] = json!("Another name");
    let (status, third) = json_of(
        &station.app,
        Method::POST,
        COMPOSITIONS,
        Some(&json!({"recipe": renamed, "sources": sources(&ids)})),
    )
    .await;
    assert_eq!(
        (status, third["version"]["id"].clone()),
        (StatusCode::OK, json!(version_id))
    );

    // Every source lists it among its enhancements, with the parents and the recipe, no chain.
    for id in &ids {
        let (status, list) = json_of(
            &station.app,
            Method::GET,
            &format!("/api/v1/products/{id}/enhancements"),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let items = list["items"].as_array().unwrap();
        assert_eq!(items.len(), 1, "{id}");
        assert_eq!(items[0]["id"], version_id.as_str());
        assert_eq!(items[0]["derivation"], "composition");
        assert_eq!(items[0]["chain"], Value::Null);
        assert_eq!(items[0]["parents"].as_array().unwrap().len(), 3);
        assert_eq!(items[0]["recipe"], version["recipe"]);
        // The picture of the version is served under every source.
        let picture = raw(
            &station.app,
            Method::GET,
            &format!("/api/v1/products/{id}/enhancements/{version_id}/image"),
            None,
        )
        .await;
        assert_eq!(picture.status(), StatusCode::OK, "{id}");
        assert_eq!(picture.headers()["x-image-channels"], "3");
        let (width, height, pixels) = rgb_of(&bytes_of(picture).await);
        assert_eq!((width, height), (40, 30));
        // red is channel 13 inverted, green channel 2, blue channel 7, all brightened by the gamma.
        let at = (3 * 40 + 5) * 3;
        let gamma = |v: u32| (255.0 * (f64::from(v) / 255.0).powf(1.0 / 1.2)).round() as i64;
        let raw_value = |k: usize| u32::try_from((5 * 7 + 3 * 13 + k * 61) % 256).unwrap();
        for (channel, source) in [
            (0, 255 - raw_value(0)),
            (1, raw_value(1)),
            (2, raw_value(2)),
        ] {
            assert!(
                (i64::from(pixels[at + channel]) - gamma(source)).abs() <= 1,
                "{id} {channel}"
            );
        }
    }

    // The detail of the version: the red source is the primary parent, every parent is named.
    let (_, detail) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version_id}"),
        None,
    )
    .await;
    assert_eq!(detail["derivedFrom"], ids[0].as_str());
    assert_eq!(
        detail["derivedFromAll"],
        json!([{"role": "red", "id": ids[0]}, {"role": "green", "id": ids[1]}, {"role": "blue", "id": ids[2]}])
    );
    assert_eq!(
        (detail["productType"].as_str(), detail["bitDepth"].as_u64()),
        (Some("enhanced"), Some(8))
    );
    assert!(detail["channel"].is_null() || detail.get("channel").is_none());
    // An original has neither.
    let (_, original) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}", ids[1]),
        None,
    )
    .await;
    assert!(original.get("derivedFrom").is_none() && original.get("derivedFromAll").is_none());
    // The version is a product of the gallery and reads like any image, in colour.
    let (_, gallery) = json_of(
        &station.app,
        Method::GET,
        "/api/v1/products?type=enhanced",
        None,
    )
    .await;
    assert_eq!(gallery["total"], 1);
    assert_eq!(gallery["items"][0]["derivedFrom"], ids[0].as_str());
    let response = raw(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version_id}/image"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    // Its history and its source headers say how it was made.
    let (_, metadata) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{version_id}/metadata"),
        None,
    )
    .await;
    let text = metadata.to_string();
    for needle in [
        "enhance.kind",
        "enhance.parent.green",
        "enhance.parent_checksum.blue",
        "enhance.recipe.name",
    ] {
        assert!(text.contains(needle), "{needle}");
    }
    // The history of every parent and of the version says a composition was made.
    for id in ids.iter().chain([&version_id]) {
        let mut made = false;
        for _ in 0..600 {
            let (_, history) = json_of(
                &station.app,
                Method::GET,
                &format!("/api/v1/products/{id}/history"),
                None,
            )
            .await;
            made = history["items"].as_array().unwrap().iter().any(|entry| {
                entry["type"] == "derived_created" && entry["detail"]["kind"] == "composition"
            });
            if made {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        assert!(made, "no history entry for {id}");
    }

    // The originals are the same bytes, and a chain version listed beside keeps its shape.
    for (n, id) in ids.iter().enumerate() {
        assert_eq!(
            bytes_of(raw(&station.app, Method::GET, &original_path(id), None).await).await,
            before[n]
        );
    }
    let (status, chain) = json_of(
        &station.app,
        Method::POST,
        &format!("/api/v1/products/{}/enhancements", ids[1]),
        Some(&json!({"chain": [{"id": "invert"}]})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    assert_eq!(chain["version"]["derivation"], "chain");
    assert!(chain["version"].get("parents").is_none() && chain["version"].get("recipe").is_none());
    assert_eq!(chain["version"]["kind"], "enhanced");
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}/enhancements", ids[1]),
        None,
    )
    .await;
    let derivations: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["derivation"].as_str().unwrap())
        .collect();
    assert_eq!(derivations.len(), 2);
    assert!(derivations.contains(&"chain") && derivations.contains(&"composition"));
    station.stop();
}

#[tokio::test]
#[allow(clippy::permissions_set_readonly_false)]
async fn a_file_that_changed_is_refused_and_a_parent_that_leaves_the_index_leaves_the_version_whole()
 {
    let station = station();
    let ids = index_all(&station, &scan()).await;
    // The file of the green source is not the one the index describes any more: refused, not used.
    let green = find_file(&station.dir.path().join("products"), "c2-FD-0-complete.png");
    let kept = std::fs::read(&green).unwrap();
    let mut permissions = std::fs::metadata(&green).unwrap().permissions();
    permissions.set_readonly(false);
    std::fs::set_permissions(&green, permissions).unwrap();
    let changed = Spec {
        k: 9,
        ..Spec::new("2", 9)
    }
    .product()
    .bytes;
    std::fs::write(&green, changed).unwrap();
    let body = json!({"recipe": standard(), "sources": sources(&ids)});
    let (status, error) = json_of(&station.app, Method::POST, COMPOSITIONS, Some(&body)).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(
        fields_of(&error),
        (
            "image.composition_mismatch".into(),
            "sources.green".into(),
            "source_changed".into()
        )
    );
    assert!(
        !station.dir.path().join("derived").exists(),
        "nothing was stored"
    );
    std::fs::write(&green, kept).unwrap();

    let (status, saved) = json_of(
        &station.app,
        Method::POST,
        COMPOSITIONS,
        Some(&json!({"recipe": standard(), "sources": sources(&ids)})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let version_id = saved["version"]["id"].as_str().unwrap().to_owned();
    // A source that leaves the index: the version stays whole and says which parent is gone.
    swr_storage::index::remove_blocking(&station.database, &ids[2]).unwrap();
    let (_, list) = json_of(
        &station.app,
        Method::GET,
        &format!("/api/v1/products/{}/enhancements", ids[0]),
        None,
    )
    .await;
    let parents = list["items"][0]["parents"].as_array().unwrap();
    assert_eq!(parents[2]["id"], ids[2].as_str());
    assert_eq!(parents[2]["available"], false);
    assert_eq!(parents[0]["available"], true);
    assert_eq!(list["items"][0]["available"], true);
    assert_eq!(list["items"][0]["recipe"]["name"], "Test composition");
    let picture = raw(
        &station.app,
        Method::GET,
        &format!(
            "/api/v1/products/{}/enhancements/{version_id}/image",
            ids[0]
        ),
        None,
    )
    .await;
    assert_eq!(picture.status(), StatusCode::OK);
    station.stop();
}

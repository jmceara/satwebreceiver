// SPDX-License-Identifier: GPL-3.0-or-later

//! The automatic enhanced products resources (task 249) over a real configuration manager, product
//! store, database, image index and runner: the state with the default rules, the master switch, a
//! rule saved, refused (an unknown operation, an unknown recipe, a shape the configuration refuses),
//! removed and reset; the preview of a rule on the most recent product it selects; the back-fill
//! counted, run to its end and refused; the listing of the outputs with their rule.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::too_many_lines)]

use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, Response, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, SystemStatus, router};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image::rules::Rule;
use swr_image::{AutoProducts, ImageIndex, ProductSettings, WorkerOptions};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::{Area, ProductRemoved, ProductStore, StoreOptions, StoredProduct};
use tower::ServiceExt;

/// 2023-11-14T22:13:20Z.
const BASE: u64 = 1_700_000_000;
const STATE: &str = "/api/v1/images/enhanced-products";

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
    runner: AutoProducts,
    manager: Arc<ConfigManager>,
    app: Router,
    _removed: EventBus<ProductRemoved>,
}

/// The settings of the runner as the composition root reads them.
fn settings_of(manager: &ConfigManager) -> ProductSettings {
    let snapshot = manager.snapshot();
    let images = &snapshot.settings().images;
    ProductSettings {
        enabled: images.enhanced_products,
        rules: images
            .enhancement_rules
            .iter()
            .filter_map(|(id, rule)| Rule::from_value(id, &rule.to_value()).ok())
            .collect(),
    }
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
    let manager = Arc::new(ConfigManager::new(Settings::default(), EventBus::new()));
    let source = Arc::clone(&manager);
    let runner =
        AutoProducts::start(&index, Arc::new(move || settings_of(&source)), &threads).unwrap();
    let app = router(
        context()
            .with_config(ConfigServices::new(Arc::clone(&manager), None))
            .with_storage(store.clone(), dir.path().to_path_buf())
            .with_images(index.clone(), database.clone())
            .with_enhanced_products(runner.clone()),
    );
    Station {
        _dir: dir,
        threads,
        store,
        index,
        database,
        runner,
        manager,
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

    /// How many originals are indexed.
    fn originals(&self) -> usize {
        let far = UNIX_EPOCH + Duration::from_secs(BASE + 86_400);
        self.index
            .originals_in_range(UNIX_EPOCH, far, None, 200)
            .map_or(0, |page| page.len())
    }

    async fn send(&self, method: Method, uri: &str, body: Option<Value>) -> Response<Body> {
        let mut request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::HOST, "localhost:8787")
            .header(header::ORIGIN, "http://localhost:8787");
        let body = match body {
            Some(value) => {
                request = request.header(header::CONTENT_TYPE, "application/json");
                Body::from(value.to_string())
            }
            None => Body::empty(),
        };
        self.app
            .clone()
            .oneshot(request.body(body).unwrap())
            .await
            .unwrap()
    }

    async fn json(&self, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let response = self.send(method, uri, body).await;
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024)
            .await
            .unwrap();
        let value = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes).unwrap_or(Value::Null)
        };
        (status, value)
    }

    fn stop(self) {
        assert!(self.runner.shutdown());
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

/// An 8-bit 40 x 30 original of channel `channel`, `seconds` after the base time.
fn original(channel: &str, seconds: u64) -> StoredProduct {
    let k = channel.len();
    let pixels: Vec<u8> = (0..30_usize)
        .flat_map(|y| {
            (0..40_usize).map(move |x| u8::try_from((x * 7 + y * 13 + k * 61) % 256).unwrap())
        })
        .collect();
    let stamp =
        swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(BASE + seconds));
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: format!("c{channel}-{seconds}.png"),
        bytes: swr_image::rendition::encode::png(&pixels, 40, 30).unwrap(),
        record: format!(
            "format=swr-product-record/1\nstatus=complete\nimage.satellite=GOES-19\nimage.channel={channel}\n\
             image.region=FD\nimage.time_utc={stamp}\nimage.format=png\n"
        ),
        received: UNIX_EPOCH + Duration::from_secs(BASE + seconds + 30),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(BASE + seconds)),
        reception: Some("goes19-hrit".to_owned()),
    }
}

fn invert_rule() -> Value {
    json!({"name": "Inverted 13", "enabled": true, "kind": "enhanced", "channels": ["13"],
        "recipe": {"type": "chain", "steps": [{"id": "invert"}]}})
}

fn time(seconds: i64) -> String {
    let at = if seconds >= 0 {
        UNIX_EPOCH + Duration::from_secs(BASE + seconds.unsigned_abs())
    } else {
        UNIX_EPOCH + Duration::from_secs(BASE - seconds.unsigned_abs())
    };
    swr_storage::layout::utc_timestamp(at)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_state_lists_the_default_rules_and_the_master_switch_changes() {
    let station = station();
    let (status, body) = station.json(Method::GET, STATE, None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], false);
    assert_eq!(body["running"], true);
    let rules = body["rules"].as_array().unwrap();
    assert_eq!(rules.len(), 24);
    let fc = rules.iter().find(|r| r["id"] == "fc").unwrap();
    assert_eq!(fc["problem"], Value::Null);
    assert_eq!(fc["needs"], json!(["2", "13"]));
    assert_eq!(fc["status"]["done"], 0);
    assert!(
        rules.iter().all(|r| r["problem"].is_null()),
        "every default rule can run"
    );
    assert!(
        body["compositions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["id"] == "false-colour-fc")
    );
    assert!(!body["composites"].as_array().unwrap().is_empty());
    assert_eq!(body["counters"]["done"], 0);
    assert_eq!(body["maxRules"], 32);

    let (status, body) = station
        .json(
            Method::PUT,
            &format!("{STATE}/enabled"),
            Some(json!({"enabled": true})),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["enabled"], true);
    assert!(
        station
            .manager
            .snapshot()
            .settings()
            .images
            .enhanced_products
    );
    station.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rule_is_saved_refused_removed_and_reset() {
    let station = station();
    let (status, body) = station
        .json(
            Method::PUT,
            &format!("{STATE}/rules/inverted"),
            Some(invert_rule()),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["id"], "inverted");
    assert_eq!(body["name"], "Inverted 13");
    assert!(
        station
            .manager
            .snapshot()
            .settings()
            .images
            .enhancement_rules
            .contains_key("inverted")
    );

    // Refused by the Image Manager, with the member at fault.
    let mut unknown = invert_rule();
    unknown["recipe"]["steps"] = json!([{"id": "no-such-operation"}]);
    let (status, body) = station
        .json(Method::PUT, &format!("{STATE}/rules/bad"), Some(unknown))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert_eq!(body["error"]["code"], "image.invalid_rule");
    assert_eq!(body["error"]["fields"][0]["field"], "recipe.steps");
    let missing = json!({"name": "X", "kind": "false-colour",
        "recipe": {"type": "composition", "example": "no-such-recipe"}});
    let (status, body) = station
        .json(Method::PUT, &format!("{STATE}/rules/bad"), Some(missing))
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["fields"][0]["message"], "unknown recipe");
    // Refused by the configuration: a region with a blank.
    let mut shape = invert_rule();
    shape["regions"] = json!(["F D"]);
    let (status, _) = station
        .json(Method::PUT, &format!("{STATE}/rules/bad"), Some(shape))
        .await;
    assert!(status.is_client_error(), "{status}");
    assert!(
        !station
            .manager
            .snapshot()
            .settings()
            .images
            .enhancement_rules
            .contains_key("bad")
    );

    let (status, _) = station
        .json(Method::DELETE, &format!("{STATE}/rules/inverted"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = station
        .json(Method::DELETE, &format!("{STATE}/rules/inverted"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.rule_not_found");
    let (status, _) = station
        .json(Method::DELETE, &format!("{STATE}/rules/fc"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(
        station
            .manager
            .snapshot()
            .settings()
            .images
            .enhancement_rules
            .len(),
        23
    );
    let (status, body) = station
        .json(Method::POST, &format!("{STATE}/reset"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["rules"].as_array().unwrap().len(), 24);
    station.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_missing_built_in_rules_are_added_without_touching_the_owners_rules() {
    let station = station();
    let rules_now = |station: &Station| {
        station
            .manager
            .snapshot()
            .settings()
            .images
            .enhancement_rules
            .clone()
    };
    // Nothing is missing: nothing is written and the revision stays.
    let revision = station.manager.snapshot().revision();
    let (status, body) = station
        .json(Method::POST, &format!("{STATE}/add-missing"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added"].as_array().unwrap().len(), 0);
    assert_eq!(body["state"]["missingBuiltIn"].as_array().unwrap().len(), 0);
    assert_eq!(station.manager.snapshot().revision(), revision);

    // An old station: two built-ins deleted (one of them edited before), one edited, one of its own.
    let mut edited = serde_json::to_value(rules_now(&station)["ch13-enhanced"].to_value()).unwrap();
    edited["name"] = json!("My channel 13");
    edited["enabled"] = json!(false);
    let (status, _) = station
        .json(
            Method::PUT,
            &format!("{STATE}/rules/ch13-enhanced"),
            Some(edited.clone()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = station
        .json(
            Method::PUT,
            &format!("{STATE}/rules/inverted"),
            Some(invert_rule()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let defaults = swr_config::default_rules();
    for id in ["fc", "ch02-usradioguy"] {
        let (status, _) = station
            .json(Method::DELETE, &format!("{STATE}/rules/{id}"), None)
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT);
    }
    let (_, state) = station.json(Method::GET, STATE, None).await;
    let listed: Vec<&str> = state["missingBuiltIn"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(listed, ["ch02-usradioguy", "fc"]);
    let master = station
        .manager
        .snapshot()
        .settings()
        .images
        .enhanced_products;
    let before = rules_now(&station);

    let (status, body) = station
        .json(Method::POST, &format!("{STATE}/add-missing"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let added: Vec<&str> = body["added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["id"].as_str().unwrap())
        .collect();
    assert_eq!(added, ["ch02-usradioguy", "fc"]);
    assert_eq!(body["state"]["missingBuiltIn"].as_array().unwrap().len(), 0);
    let after = rules_now(&station);
    // The built-ins come back with their own settings and default enabled.
    for id in added {
        assert_eq!(after[id], defaults[id], "{id}");
    }
    // What the owner has is untouched.
    assert_eq!(after.len(), before.len() + 2);
    for (id, rule) in &before {
        assert_eq!(&after[id], rule, "{id}");
    }
    assert_eq!(after["ch13-enhanced"].name, "My channel 13");
    assert!(!after["ch13-enhanced"].enabled);
    assert!(after.contains_key("inverted"));
    assert_eq!(
        station
            .manager
            .snapshot()
            .settings()
            .images
            .enhanced_products,
        master
    );
    // A second call finds nothing to add.
    let (_, body) = station
        .json(Method::POST, &format!("{STATE}/add-missing"), None)
        .await;
    assert_eq!(body["added"].as_array().unwrap().len(), 0);
    station.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_missing_gives_the_animation_to_added_rules_and_to_unedited_old_ones_only_when_asked() {
    let station = station();
    let rules_now = |station: &Station| {
        station
            .manager
            .snapshot()
            .settings()
            .images
            .enhancement_rules
            .clone()
    };
    // An old station: every built-in saved without the animation (as before task 400).
    for (id, rule) in swr_config::default_rules() {
        let mut value = rule.to_value();
        let map = value.as_object_mut().unwrap();
        map.remove("animationFrames");
        map.remove("animationFrameMs");
        let (status, _) = station
            .json(Method::PUT, &format!("{STATE}/rules/{id}"), Some(value))
            .await;
        assert_eq!(status, StatusCode::OK, "{id}");
    }
    // The owner edited channel 13 (renamed) and switched the animation of channel 14 on with 6 frames.
    let mut edited = rules_now(&station)["ch13-enhanced"].to_value();
    edited["name"] = json!("My channel 13");
    station
        .json(
            Method::PUT,
            &format!("{STATE}/rules/ch13-enhanced"),
            Some(edited),
        )
        .await;
    let mut own = rules_now(&station)["ch14-enhanced"].to_value();
    own["animationFrames"] = json!(6);
    station
        .json(
            Method::PUT,
            &format!("{STATE}/rules/ch14-enhanced"),
            Some(own),
        )
        .await;
    // One built-in deleted: it comes back with the animation whatever the choice.
    let (status, _) = station
        .json(Method::DELETE, &format!("{STATE}/rules/fc"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (_, state) = station.json(Method::GET, STATE, None).await;
    assert_eq!(state["animationUpgradable"].as_array().unwrap().len(), 21);

    // Without the choice: only the missing rule is added, with the animation; the others are untouched.
    let before = rules_now(&station);
    let (status, body) = station
        .json(Method::POST, &format!("{STATE}/add-missing"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added"].as_array().unwrap().len(), 1);
    assert_eq!(body["animated"].as_array().unwrap().len(), 0);
    let after = rules_now(&station);
    assert_eq!(after["fc"].animation_frames, 24);
    for (id, rule) in &before {
        assert_eq!(&after[id], rule, "{id}");
    }
    assert_eq!(after["ch07-enhanced"].animation_frames, 0);

    // With the choice: the 21 unedited ones get the animation; the edited and the owner's own stay.
    let (status, body) = station
        .json(
            Method::POST,
            &format!("{STATE}/add-missing?enableAnimation=true"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["added"].as_array().unwrap().len(), 0);
    assert_eq!(body["animated"].as_array().unwrap().len(), 21);
    assert_eq!(
        body["state"]["animationUpgradable"]
            .as_array()
            .unwrap()
            .len(),
        0
    );
    let after = rules_now(&station);
    assert_eq!(after["ch07-enhanced"].animation_frames, 24);
    assert_eq!(after["ch07-enhanced"].animation_frame_ms, 500);
    assert_eq!(after["ch13-enhanced"].animation_frames, 0);
    assert_eq!(after["ch13-enhanced"].name, "My channel 13");
    assert_eq!(after["ch14-enhanced"].animation_frames, 6);
    // A second call changes nothing and writes nothing.
    let revision = station.manager.snapshot().revision();
    let (_, body) = station
        .json(
            Method::POST,
            &format!("{STATE}/add-missing?enableAnimation=true"),
            None,
        )
        .await;
    assert_eq!(body["animated"].as_array().unwrap().len(), 0);
    assert_eq!(station.manager.snapshot().revision(), revision);
    station.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_rule_is_previewed_on_the_most_recent_product_it_selects() {
    let station = station();
    // The products are of 2023: the preview looks seven days back from now, so it names one.
    station.offer(original("13", 0));
    wait("the original is indexed", || station.originals() >= 1);
    let id = station
        .index
        .originals_in_range(
            UNIX_EPOCH,
            UNIX_EPOCH + Duration::from_secs(BASE + 60),
            None,
            10,
        )
        .unwrap()[0]
        .entry
        .id
        .clone();
    let response = station
        .send(
            Method::POST,
            &format!("{STATE}/preview"),
            Some(json!({"rule": invert_rule(), "productId": id, "maxSide": 128})),
        )
        .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/png");
    assert_eq!(response.headers()["x-product-id"], id.as_str());
    // Without a product: none of the last seven days is selected.
    let (status, body) = station
        .json(
            Method::POST,
            &format!("{STATE}/preview"),
            Some(json!({"rule": invert_rule()})),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.product_not_found");
    station.stop();
}

/// Task 446: the preview shows what the rule will make, with the neighbouring scan only when it accepts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_composition_is_previewed_with_the_neighbouring_scan_when_the_rule_accepts_it() {
    let station = station();
    station.offer(original("13", 0));
    station.offer(original("2", 604));
    wait("the originals are indexed", || station.originals() >= 2);
    let id = station
        .index
        .originals_in_range(
            UNIX_EPOCH + Duration::from_secs(BASE + 300),
            UNIX_EPOCH + Duration::from_secs(BASE + 900),
            None,
            10,
        )
        .unwrap()[0]
        .entry
        .id
        .clone();
    for (minutes, expected) in [
        (0, StatusCode::CONFLICT),
        (5, StatusCode::CONFLICT),
        (10, StatusCode::OK),
    ] {
        let rule = json!({"name": "Colour", "enabled": true, "kind": "false-colour",
            "recipe": {"type": "composition", "example": "false-colour-fc"},
            "neighbourMinutes": minutes});
        let response = station
            .send(
                Method::POST,
                &format!("{STATE}/preview"),
                Some(json!({"rule": rule, "productId": id, "maxSide": 128})),
            )
            .await;
        assert_eq!(response.status(), expected, "{minutes} minutes");
    }
    station.stop();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_backfill_is_counted_run_and_its_outputs_listed_with_their_rule() {
    let station = station();
    let (status, _) = station
        .json(
            Method::PUT,
            &format!("{STATE}/rules/inverted"),
            Some(invert_rule()),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    station.offer(original("13", 0));
    station.offer(original("13", 600));
    station.offer(original("2", 0));
    wait("the originals are indexed", || station.originals() >= 3);
    let range = format!("from={}&to={}", time(-60), time(3_600));
    let (status, body) = station
        .json(
            Method::GET,
            &format!("{STATE}/rules/inverted/backfill?{range}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (body["count"].as_u64(), body["truncated"].as_bool()),
        (Some(2), Some(false))
    );

    let (status, body) = station
        .json(
            Method::POST,
            &format!("{STATE}/rules/inverted/backfill"),
            Some(json!({"from": time(-60), "to": time(3_600)})),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED, "{body}");
    assert_eq!(body["total"], 2);
    wait("the back-fill ends", || {
        station.runner.backfill().is_some_and(|b| !b.running)
    });
    let (_, state) = station.json(Method::GET, STATE, None).await;
    assert_eq!(state["backfill"]["made"], 2);
    assert_eq!(state["backfill"]["running"], false);
    let inverted = state["rules"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["id"] == "inverted")
        .unwrap()
        .clone();
    assert_eq!(inverted["status"]["done"], 2);

    // The outputs are listed with their rule, filtered and counted by it.
    let (status, list) = station
        .json(Method::GET, "/api/v1/products?rule=inverted", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{list}");
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert!(
        items
            .iter()
            .all(|i| i["rule"] == "inverted" && i["productType"] == "enhanced")
    );
    let (_, facets) = station
        .json(Method::GET, "/api/v1/products/facets", None)
        .await;
    assert_eq!(facets["rule"]["values"][0]["value"], "inverted");
    let (_, latest) = station
        .json(
            Method::GET,
            "/api/v1/products/latest?satellite=goes-19",
            None,
        )
        .await;
    // Without a Satellite Manager the latest images answer not implemented; the line is checked in
    // the Image Manager tests.
    let _ = latest;
    let series = format!(
        "/api/v1/products/series?satellite=goes-19&productType=enhanced&channel=13&region=FD&from={}&to={}&rule=inverted",
        time(-60),
        time(3_600)
    );
    let (status, body) = station.json(Method::GET, &series, None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["frames"].as_array().unwrap().len(), 2);

    // Refusals: an unknown rule, a reversed range, nothing to cancel.
    let (status, body) = station
        .json(
            Method::GET,
            &format!("{STATE}/rules/nothing/backfill?{range}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.rule_not_found");
    let reversed = format!("from={}&to={}", time(3_600), time(-60));
    let (status, _) = station
        .json(
            Method::GET,
            &format!("{STATE}/rules/inverted/backfill?{reversed}"),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = station
        .json(Method::DELETE, &format!("{STATE}/backfill"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.backfill_not_running");
    station.stop();
}

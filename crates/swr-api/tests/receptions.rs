// SPDX-License-Identifier: GPL-3.0-or-later

//! The reception history resources (task 170): the list with filters, sort and paging, the facets,
//! the detail with its statistics (unavailable is `null`, never zero; an interrupted reception
//! keeps its last checkpoint as its end), the products of a reception, the validation of every
//! parameter in the standard error format, and the `receptions.history` channel.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![allow(clippy::too_many_lines)]

use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::Value;
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, RECEPTIONS_FACETS_PATH, RECEPTIONS_PATH,
    SystemStatus, router,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image::{ImageIndex, RenditionSettings, WorkerOptions};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::receptions::{
    self, EndReason, NewReception, PassMetadata, Quality, SourceKind, Statistics,
};
use swr_storage::{ProductStore, StoreOptions, StoredProduct};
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
    .with_rate_limits(swr_api::RateLimits::disabled())
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    let request = Request::builder()
        .method(Method::GET)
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

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(240);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn at(second: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(BASE + second)
}

fn new(id: &str, second: u64, satellite: &str, pipeline: &str, kind: SourceKind) -> NewReception {
    NewReception {
        id: id.to_owned(),
        instance: "main".to_owned(),
        started: at(second),
        satellite: Some(satellite.to_owned()),
        satellite_version: Some(2),
        plugin: "goes-hrit".to_owned(),
        plugin_version: Some("0.1.0".to_owned()),
        pipeline: pipeline.to_owned(),
        pipeline_version: Some("1.0.0".to_owned()),
        source_kind: kind,
        source_id: "rtlsdr:sn:1".to_owned(),
        source_model: Some("RTL2838".to_owned()),
        source_serial: Some("1".to_owned()),
        frequency_hz: Some(1_694_100_000),
        sample_rate_hz: Some(2_400_000),
        pass: None,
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

fn image(name: &str, minute: u64, reception: &str) -> StoredProduct {
    let time = BASE + minute * 60;
    let stamp = swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(time));
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes: png(10, 20),
        record: format!(
            "format=swr-product-record/1\nstatus=complete\nimage.channel=C13\n\
             image.region=Full Disk\nimage.time_utc={stamp}\nimage.format=png\n"
        ),
        received: UNIX_EPOCH + Duration::from_secs(time + 5),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(time)),
        reception: Some(reception.to_owned()),
    }
}

struct Station {
    _dir: tempfile::TempDir,
    threads: ThreadManager,
    store: ProductStore,
    index: ImageIndex,
    database: Database,
    app: Router,
    _removed: EventBus<swr_storage::ProductRemoved>,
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
    let cache = dir.path().join("cache");
    let index = ImageIndex::start(
        database.clone(),
        Arc::new(move |area| {
            if area == swr_storage::Area::Cache {
                cache.clone()
            } else {
                root.clone()
            }
        }),
        &store.stored_events(),
        &removed,
        64,
        WorkerOptions {
            renditions: Arc::new(|| RenditionSettings {
                preview_max_side: 32,
                tile_size: 16,
                ..RenditionSettings::default()
            }),
            ..WorkerOptions::fixed(16)
        },
        &threads,
    )
    .unwrap();
    let events = EventBus::new();
    let context = context()
        .with_images(index.clone(), database.clone())
        .with_receptions(database.clone(), events);
    let app = router(context.clone());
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

    /// Three receptions: `a` stopped (two products), `b` an error, `c` in progress (playback).
    fn fill(&self) {
        let db = &self.database;
        receptions::open_blocking(db, &new("a", 0, "goes-19", "hrit", SourceKind::Device)).unwrap();
        self.offer(image("one.png", 1, "a"));
        self.offer(image("two.png", 2, "a"));
        wait("indexed", || self.index.status().indexed == 2);
        let stats = Statistics {
            packets_received: Some(120),
            packets_lost: Some(0),
            images_received: Some(2),
            quality: Some(Quality {
                indicator: "mer_db".to_owned(),
                samples: 3,
                min: 5.5,
                avg: 7.0,
                max: 8.5,
            }),
            ..Statistics::default()
        };
        receptions::close_blocking(db, "a", at(600), EndReason::Stopped, None, &stats).unwrap();
        receptions::open_blocking(db, &new("b", 1_000, "goes-18", "hrit", SourceKind::Device))
            .unwrap();
        receptions::close_blocking(
            db,
            "b",
            at(1_100),
            EndReason::Error,
            Some("pipeline.source_lost"),
            &Statistics::default(),
        )
        .unwrap();
        receptions::open_blocking(
            db,
            &NewReception {
                pass: Some(PassMetadata {
                    aos: at(2_010),
                    los: at(2_610),
                    max_elevation_deg: 42.5,
                }),
                ..new("c", 2_000, "goes-19", "emwin", SourceKind::Playback)
            },
        )
        .unwrap();
    }

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn ids(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn without_the_history_the_resources_are_not_implemented() {
    let app = router(context());
    for path in [
        RECEPTIONS_PATH,
        RECEPTIONS_FACETS_PATH,
        "/api/v1/receptions/a",
        "/api/v1/receptions/a/products",
        "/api/v1/receptions/setting-changes",
    ] {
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
    let (status, body) = get(app, RECEPTIONS_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(ids(&body), ["c", "b", "a"]);
    assert_eq!(body["total"], 3);
    assert!(body["now"].as_str().unwrap().ends_with('Z'));
    let (_, body) = get(app, "/api/v1/receptions?order=asc&sort=start").await;
    assert_eq!(ids(&body), ["a", "b", "c"]);
    let (_, body) = get(app, "/api/v1/receptions?satellite=goes-19").await;
    assert_eq!(ids(&body), ["c", "a"]);
    let (_, body) = get(
        app,
        "/api/v1/receptions?satellite=goes-19&satellite=goes-18",
    )
    .await;
    assert_eq!(body["total"], 3);
    let (_, body) = get(app, "/api/v1/receptions?pipeline=emwin").await;
    assert_eq!(ids(&body), ["c"]);
    let (_, body) = get(app, "/api/v1/receptions?end=error&end=in_progress").await;
    assert_eq!(ids(&body), ["c", "b"]);
    let from = swr_storage::layout::utc_timestamp(at(500));
    let to = swr_storage::layout::utc_timestamp(at(1_500));
    let (_, body) = get(app, &format!("/api/v1/receptions?from={from}&to={to}")).await;
    assert_eq!(ids(&body), ["b"]);
    let (_, body) = get(app, "/api/v1/receptions?limit=2&offset=2").await;
    assert_eq!(
        (ids(&body), body["total"].clone()),
        (vec!["a".to_owned()], Value::from(3))
    );
    assert_eq!(body["limit"], 2);
    assert_eq!(body["offset"], 2);
    let (status, facets) = get(app, RECEPTIONS_FACETS_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        facets["satellites"],
        serde_json::json!(["goes-18", "goes-19"])
    );
    assert_eq!(facets["pipelines"], serde_json::json!(["emwin", "hrit"]));
    station.stop();
}

#[tokio::test]
async fn invalid_parameters_are_refused_in_the_standard_error_format() {
    let station = station();
    station.fill();
    let app = &station.app;
    for (query, field) in [
        ("limit=0", "limit"),
        ("limit=201", "limit"),
        ("offset=-1", "offset"),
        ("end=finished", "end"),
        ("from=yesterday", "from"),
        ("sort=end", "sort"),
        ("order=up", "order"),
        ("colour=red", "query"),
        ("limit=1&limit=2", "query"),
    ] {
        let (status, body) = get(app, &format!("/api/v1/receptions?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "reception.invalid_query", "{query}");
        let fields = body["error"]["fields"].as_array().unwrap();
        assert!(
            fields.iter().any(|f| f["field"] == field),
            "{query}: {fields:?}"
        );
    }
    let (status, _) = get(app, "/api/v1/receptions/facets?x=1").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, body) = get(app, "/api/v1/receptions/unknown").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "reception.not_found");
    let (status, body) = get(app, "/api/v1/receptions/bad%20id").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "reception.invalid_identifier");
    station.stop();
}

#[tokio::test]
async fn the_detail_has_the_statistics_and_never_turns_unavailable_into_zero() {
    let station = station();
    station.fill();
    let app = &station.app;
    let (status, body) = get(app, "/api/v1/receptions/a").await;
    assert_eq!(status, StatusCode::OK);
    let a = &body["reception"];
    assert_eq!(a["endReason"], "stopped");
    assert_eq!(a["inProgress"], false);
    assert_eq!(a["startedAt"], "2023-11-14T22:13:20.000Z");
    assert_eq!(a["endedAt"], "2023-11-14T22:23:20.000Z");
    assert_eq!(a["satellite"], "goes-19");
    assert_eq!(a["satelliteVersion"], 2);
    assert_eq!(a["pluginVersion"], "0.1.0");
    assert_eq!(a["pipelineVersion"], "1.0.0");
    assert_eq!(a["source"]["playback"], false);
    assert_eq!(a["source"]["model"], "RTL2838");
    assert_eq!(a["frequencyHz"], 1_694_100_000_u64);
    assert_eq!(a["productCount"], 2);
    let counted = &a["statistics"];
    assert_eq!(counted["packetsReceived"], 120);
    assert_eq!(counted["packetsLost"], 0);
    assert_eq!(counted["imagesReceived"], 2);
    // Not provided: null, never 0.
    assert_eq!(counted["decodingErrors"], Value::Null);
    assert_eq!(counted["sampleLoss"], Value::Null);
    assert_eq!(counted["quality"]["indicator"], "mer_db");
    assert_eq!(counted["quality"]["min"], 5.5);
    assert_eq!(counted["quality"]["max"], 8.5);

    let (_, body) = get(app, "/api/v1/receptions/b").await;
    assert_eq!(body["reception"]["endReason"], "error");
    assert_eq!(body["reception"]["endDetail"], "pipeline.source_lost");
    assert_eq!(body["reception"]["statistics"]["quality"], Value::Null);
    assert_eq!(body["reception"]["productCount"], 0);

    let (_, body) = get(app, "/api/v1/receptions/c").await;
    let c = &body["reception"];
    assert_eq!(c["inProgress"], true);
    assert_eq!(c["endedAt"], Value::Null);
    assert_eq!(c["endReason"], Value::Null);
    assert_eq!(c["source"]["playback"], true);
    assert_eq!(c["source"]["kind"], "playback");
    // A gated reception names its predicted pass, as an estimate; another has none.
    assert_eq!(c["pass"]["estimate"], true);
    assert_eq!(c["pass"]["aos"], "2023-11-14T22:46:50.000Z");
    assert_eq!(c["pass"]["los"], "2023-11-14T22:56:50.000Z");
    assert_eq!(c["pass"]["maxElevationDeg"], 42.5);
    assert_eq!(a["pass"], Value::Null);
    station.stop();
}

#[tokio::test]
async fn an_interrupted_reception_keeps_its_last_checkpoint_as_its_end() {
    let station = station();
    let db = &station.database;
    receptions::open_blocking(db, &new("x", 0, "goes-19", "hrit", SourceKind::Device)).unwrap();
    receptions::checkpoint_blocking(
        db,
        "x",
        at(300),
        &Statistics {
            packets_received: Some(9),
            ..Statistics::default()
        },
    )
    .unwrap();
    receptions::open_blocking(db, &new("y", 10, "goes-19", "hrit", SourceKind::Device)).unwrap();
    assert_eq!(receptions::recover_interrupted_blocking(db).unwrap(), 2);
    let (_, body) = get(&station.app, "/api/v1/receptions/x").await;
    let x = &body["reception"];
    assert_eq!(x["endReason"], "interrupted");
    assert_eq!(x["endedAt"], "2023-11-14T22:18:20.000Z");
    assert_eq!(x["endedAtIsCheckpoint"], true);
    assert_eq!(x["statistics"]["packetsReceived"], 9);
    let (_, body) = get(&station.app, "/api/v1/receptions/y").await;
    assert_eq!(body["reception"]["endReason"], "interrupted");
    assert_eq!(
        body["reception"]["endedAt"],
        Value::Null,
        "no end is invented"
    );
    station.stop();
}

#[tokio::test]
async fn the_products_of_a_reception_are_the_products_with_its_identifier() {
    let station = station();
    station.fill();
    let app = &station.app;
    let (status, body) = get(app, "/api/v1/receptions/a/products").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 2);
    for item in body["items"].as_array().unwrap() {
        assert_eq!(item["reception"], "a");
    }
    // The paging and the sort of the product list apply.
    let (_, body) = get(
        app,
        "/api/v1/receptions/a/products?limit=1&offset=1&order=asc",
    )
    .await;
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
    assert_eq!(body["total"], 2);
    let (_, body) = get(app, "/api/v1/receptions/b/products").await;
    assert_eq!(body["total"], 0);
    let (status, body) = get(app, "/api/v1/receptions/none/products").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "reception.not_found");
    let (status, _) = get(app, "/api/v1/receptions/a/products?limit=0").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    station.stop();
}

#[tokio::test]
async fn the_setting_changes_are_served_oldest_first_with_their_values_as_json() {
    use swr_storage::setting_changes::{self, NewChange, Setting};
    let station = station();
    station.fill();
    let row =
        |reception: &str, second: u64, setting: Setting, previous: Option<&str>, value: &str| {
            NewChange {
                reception: reception.to_owned(),
                at: at(second),
                setting,
                previous: previous.map(str::to_owned),
                value: value.to_owned(),
                actor: None,
            }
        };
    setting_changes::record_blocking(
        &station.database,
        &[
            row("c", 2_000, Setting::Gain, None, r#"{"overallDb":20.0}"#),
            row("c", 2_000, Setting::BiasTee, None, "false"),
            row(
                "c",
                2_060,
                Setting::Gain,
                Some(r#"{"overallDb":20.0}"#),
                r#"{"overallDb":30.0}"#,
            ),
            row("a", 10, Setting::Agc, None, r#"{"mode":null}"#),
        ],
    )
    .unwrap();
    let app = &station.app;
    let path =
        "/api/v1/receptions/setting-changes?from=2023-11-14T22:13:20Z&to=2023-11-14T23:13:20Z";
    let (status, body) = get(app, path).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["total"], 4);
    let items = body["items"].as_array().unwrap();
    assert_eq!(items[0]["reception"], "a");
    assert_eq!(items[0]["setting"], "agc");
    assert_eq!(items[0]["value"], serde_json::json!({"mode": null}));
    assert!(items[0]["previous"].is_null());
    assert_eq!(items[3]["setting"], "gain");
    assert_eq!(items[3]["previous"], serde_json::json!({"overallDb": 20.0}));
    assert_eq!(items[3]["value"], serde_json::json!({"overallDb": 30.0}));
    assert_eq!(items[3]["changedAt"], "2023-11-14T22:47:40.000Z");
    assert!(items[3]["actor"].is_null());
    assert_eq!(items[2]["value"], false);
    // One reception, and a page.
    let (_, body) = get(app, &format!("{path}&reception=c&limit=1&offset=1")).await;
    assert_eq!(body["total"], 3);
    assert_eq!(body["items"][0]["setting"], "biasTee");
    // Refusals in the standard format.
    let (status, body) = get(app, "/api/v1/receptions/setting-changes?setting=gain").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "reception.invalid_query");
    station.stop();
}

#[tokio::test]
async fn the_validation_report_is_one_download_without_personal_data_and_says_what_is_unavailable()
{
    let station = station();
    station.fill();
    let db = &station.database;
    // A gated pass: predicted rise at +100 s, reception began 40 s late; the plugin kept a summary.
    let gated = NewReception {
        pass: Some(PassMetadata {
            aos: at(100),
            los: at(760),
            max_elevation_deg: 47.25,
        }),
        ..new(
            "pass",
            140,
            "meteor-m2-4",
            "meteor-lrpt-reception",
            SourceKind::Device,
        )
    };
    receptions::open_blocking(db, &gated).unwrap();
    let summary = r#"{"version":1,"protocol":"meteor-lrpt","link":{"framesValid":922}}"#;
    receptions::close_blocking(
        db,
        "pass",
        at(800),
        EndReason::Stopped,
        None,
        &Statistics {
            packets_received: Some(9),
            link_summary: Some(summary.to_owned()),
            ..Statistics::default()
        },
    )
    .unwrap();

    let request = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/receptions/pass/validation-report")
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = station.app.clone().oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let disposition = response.headers()[header::CONTENT_DISPOSITION]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        disposition.starts_with("attachment; filename=\"swr-validation-"),
        "{disposition}"
    );
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    let report: Value = serde_json::from_str(&text).unwrap();

    assert_eq!(report["reportVersion"], 1);
    assert_eq!(report["reception"]["satellite"], "meteor-m2-4");
    assert_eq!(report["reception"]["source"]["driver"], "rtlsdr");
    assert_eq!(report["reception"]["source"]["model"], "RTL2838");
    assert_eq!(report["reception"]["durationSeconds"], 660.0);
    assert_eq!(report["pass"]["estimate"], true);
    assert_eq!(report["pass"]["startedAfterRiseSeconds"], 40.0);
    assert_eq!(report["pass"]["endedAfterSetSeconds"], 40.0);
    assert_eq!(report["statistics"]["packetsReceived"], 9);
    assert_eq!(report["statistics"]["link"]["link"]["framesValid"], 922);
    assert!(
        report["statistics"]["sampleLoss"].is_null(),
        "unavailable is null, never zero"
    );
    // This station has no recorder and no log attached: the report says so.
    let unavailable: Vec<&str> = report["unavailable"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(
        unavailable.contains(&"recordings") && unavailable.contains(&"log"),
        "{unavailable:?}"
    );
    // The unit of the receiver, its identifier and the serial never enter the report.
    assert!(!text.contains("sn:"), "{text}");
    assert!(
        !text.contains("source_serial") && !text.contains("\"serial\""),
        "{text}"
    );

    // A reception without a summary or a pass says so, and the products carry their checksums.
    let (_, a) = get(&station.app, "/api/v1/receptions/a").await;
    assert!(a["reception"]["statistics"]["linkSummary"].is_null());
    let request = Request::builder()
        .method(Method::GET)
        .uri("/api/v1/receptions/a/validation-report")
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = station.app.clone().oneshot(request).await.unwrap();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    let plain: Value = serde_json::from_slice(&bytes).unwrap();
    let list = plain["unavailable"].as_array().unwrap();
    assert!(
        list.iter().any(|v| v == "statistics.link") && list.iter().any(|v| v == "pass"),
        "{list:?}"
    );
    assert_eq!(plain["products"].as_array().unwrap().len(), 2);
    assert_eq!(plain["products"][0]["sha256"].as_str().unwrap().len(), 64);

    let (status, body) = get(&station.app, "/api/v1/receptions/none/validation-report").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "reception.not_found");
    // The summary is also in the detail, as the plugin wrote it.
    let (_, detail) = get(&station.app, "/api/v1/receptions/pass").await;
    assert_eq!(
        detail["reception"]["statistics"]["linkSummary"]["version"],
        1
    );
    station.stop();
}

// ---- the export of the history (task 351) --------------------------------------------------------

async fn raw(app: &Router, path: &str) -> (StatusCode, axum::http::HeaderMap, String) {
    let request = Request::builder()
        .method(Method::GET)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 64 << 20).await.unwrap();
    (
        parts.status,
        parts.headers,
        String::from_utf8(bytes.to_vec()).unwrap(),
    )
}

/// A reader of RFC 4180 written for this test, independent of the writer.
fn parse_csv(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                c => field.push(c),
            }
        } else {
            match c {
                '"' => quoted = true,
                ',' => row.push(std::mem::take(&mut field)),
                '\r' => {
                    assert_eq!(chars.next(), Some('\n'), "a bare carriage return");
                    row.push(std::mem::take(&mut field));
                    rows.push(std::mem::take(&mut row));
                }
                c => field.push(c),
            }
        }
    }
    assert!(
        !quoted && field.is_empty() && row.is_empty(),
        "the CSV ends in a row"
    );
    rows
}

/// The CSV as records keyed by the header.
fn csv_records(text: &str) -> Vec<std::collections::BTreeMap<String, String>> {
    let rows = parse_csv(text);
    let header = rows[0].clone();
    rows[1..]
        .iter()
        .map(|row| {
            assert_eq!(row.len(), header.len());
            header.iter().cloned().zip(row.iter().cloned()).collect()
        })
        .collect()
}

#[tokio::test]
async fn the_export_holds_the_rows_the_list_shows_under_the_same_filters_in_both_formats() {
    let station = station();
    station.fill();
    let app = &station.app;
    for filters in [
        "",
        "satellite=goes-19",
        "satellite=goes-19&satellite=goes-18",
        "pipeline=emwin",
        "end=error&end=in_progress",
        "order=asc",
        "from=2023-11-14T22:13:20Z&to=2023-11-14T22:33:20Z",
    ] {
        let (_, list) = get(app, &format!("/api/v1/receptions?limit=200&{filters}")).await;
        let (status, headers, csv) = raw(
            app,
            &format!("/api/v1/receptions/export?format=csv&{filters}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{filters}");
        assert_eq!(headers["content-type"], "text/csv; charset=utf-8");
        assert!(
            headers["content-disposition"]
                .to_str()
                .unwrap()
                .starts_with("attachment; filename=\"swr-receptions-")
        );
        assert_eq!(
            headers["x-export-total"],
            list["total"].to_string().as_str()
        );
        assert_eq!(headers["x-export-rows"], list["total"].to_string().as_str());
        assert_eq!(headers["x-export-truncated"], "false");
        assert_eq!(headers["x-export-format"], "swr.receptions; version=1");
        let records = csv_records(&csv);
        let csv_ids: Vec<&str> = records.iter().map(|r| r["id"].as_str()).collect();
        assert_eq!(
            csv_ids,
            ids(&list).iter().map(String::as_str).collect::<Vec<_>>(),
            "{filters}"
        );

        let (status, headers, json) = raw(
            app,
            &format!("/api/v1/receptions/export?format=json&{filters}"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers["content-type"], "application/json");
        let json: Value = serde_json::from_str(&json).unwrap();
        assert_eq!(json["format"], "swr.receptions");
        assert_eq!(json["version"], 1);
        assert_eq!(json["total"], list["total"]);
        assert_eq!(json["truncated"], false);
        assert_eq!(ids(&json), ids(&list), "{filters}");
        // The independent reader gives the values of the JSON, and the list's own values.
        for (record, item) in records.iter().zip(json["items"].as_array().unwrap()) {
            for (name, value) in record {
                match &item[name.as_str()] {
                    Value::Null => assert_eq!(value, "", "{name}"),
                    Value::String(text) => assert_eq!(value, text, "{name}"),
                    other => assert_eq!(value, &other.to_string(), "{name}"),
                }
            }
        }
        for (item, entry) in json["items"]
            .as_array()
            .unwrap()
            .iter()
            .zip(list["items"].as_array().unwrap())
        {
            assert_eq!(item["startedAtUtc"], entry["startedAt"]);
            assert_eq!(item["inProgress"], entry["inProgress"]);
            assert_eq!(
                item["packetsReceived"],
                entry["statistics"]["packetsReceived"]
            );
            assert_eq!(item["productCount"], entry["productCount"]);
        }
    }
    station.stop();
}

#[tokio::test]
async fn an_unknown_value_is_empty_never_zero_and_a_reception_in_progress_is_marked() {
    let station = station();
    station.fill();
    let (_, _, csv) = raw(&station.app, "/api/v1/receptions/export?format=csv").await;
    if let Some(dir) = std::env::var_os("SWR_EXPORT_DUMP") {
        // For the check with an independent reader (Python `csv`): a manual step, not a test.
        let (_, _, json) = raw(&station.app, "/api/v1/receptions/export?format=json").await;
        std::fs::write(std::path::Path::new(&dir).join("receptions.csv"), &csv).unwrap();
        std::fs::write(std::path::Path::new(&dir).join("receptions.json"), &json).unwrap();
    }
    let records = csv_records(&csv);
    let by = |id: &str| records.iter().find(|r| r["id"] == id).unwrap().clone();
    let a = by("a");
    assert_eq!(a["packetsLost"], "0");
    assert_eq!(a["decodingErrors"], "");
    assert_eq!(a["qualityIndicator"], "mer_db");
    assert_eq!(a["qualityMin"], "5.5");
    assert_eq!(a["durationSeconds"], "600");
    assert_eq!(a["productCount"], "2");
    assert_eq!(a["inProgress"], "false");
    let b = by("b");
    assert_eq!(b["endReason"], "error");
    assert_eq!(b["endDetail"], "pipeline.source_lost");
    assert_eq!(b["packetsReceived"], "");
    assert_eq!(b["qualityIndicator"], "");
    assert_eq!(b["qualitySamples"], "");
    let c = by("c");
    assert_eq!(c["inProgress"], "true");
    assert_eq!(c["endedAtUtc"], "");
    assert_eq!(c["durationSeconds"], "");
    assert_eq!(c["endReason"], "");
    assert_eq!(c["sourceKind"], "playback");
    assert_eq!(c["passGated"], "true");
    // The serial is masked and nothing of the predicted pass or the identifier of the source is in it.
    assert_eq!(c["sourceSerialMasked"], "*");
    assert!(!csv.contains("rtlsdr:sn:1"));
    assert!(!csv.contains("42.5"));
    assert!(!csv.contains("2023-11-14T22:46:50"), "the predicted rise");
    station.stop();
}

#[tokio::test]
async fn the_export_refuses_what_it_does_not_know_and_an_empty_history_is_a_header_only() {
    let station = station();
    let app = &station.app;
    for query in [
        "",
        "format=xml",
        "format=csv&format=json",
        "format=csv&limit=10",
        "format=csv&offset=1",
        "format=csv&sort=other",
        "format=csv&satellite=",
        "format=csv&end=nothing",
        "format=csv&from=yesterday",
        "format=csv&unknown=1",
    ] {
        let (status, body) = get(app, &format!("/api/v1/receptions/export?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "reception.invalid_query", "{query}");
    }
    let (status, headers, csv) = raw(app, "/api/v1/receptions/export?format=csv").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(headers["x-export-total"], "0");
    assert_eq!(headers["x-export-rows"], "0");
    assert!(csv.starts_with("id,instance,startedAtUtc,"));
    assert_eq!(csv.matches("\r\n").count(), 1);
    let (_, _, json) = raw(app, "/api/v1/receptions/export?format=json").await;
    let json: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["total"], 0);
    assert_eq!(json["items"].as_array().unwrap().len(), 0);
    station.stop();
}

#[tokio::test]
async fn without_the_history_the_export_is_not_implemented() {
    let (status, body) = get(&router(context()), "/api/v1/receptions/export?format=csv").await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
}

#[tokio::test]
async fn a_large_history_is_streamed_in_pages_and_a_third_export_at_once_is_refused() {
    use futures_util::StreamExt;

    let station = station();
    let total: u64 = 450;
    for n in 0..total {
        let id = format!("r{n:04}");
        receptions::open_blocking(
            &station.database,
            &new(&id, n, "goes-19", "hrit", SourceKind::Device),
        )
        .unwrap();
        receptions::close_blocking(
            &station.database,
            &id,
            at(n + 1),
            EndReason::Stopped,
            None,
            &Statistics::default(),
        )
        .unwrap();
    }
    let app = &station.app;
    let request = |format: &str| {
        Request::builder()
            .method(Method::GET)
            .uri(format!("/api/v1/receptions/export?format={format}"))
            .header(header::HOST, "localhost:8787")
            .header(header::ORIGIN, "http://localhost:8787")
            .body(Body::empty())
            .unwrap()
    };
    let first = app.clone().oneshot(request("csv")).await.unwrap();
    let second = app.clone().oneshot(request("json")).await.unwrap();
    // Two exports hold the two places until their bodies are read or dropped.
    let third = app.clone().oneshot(request("csv")).await.unwrap();
    assert_eq!(third.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(third.headers().contains_key(header::RETRY_AFTER));
    drop(second);

    let mut chunks = Vec::new();
    let mut stream = first.into_body().into_data_stream();
    while let Some(chunk) = stream.next().await {
        chunks.push(chunk.unwrap());
    }
    // The header, three pages of 200 rows at most, and the rows are never one buffer.
    assert!(chunks.len() >= 4, "{} chunks", chunks.len());
    assert!(chunks.iter().all(|chunk| chunk.len() < 256 * 1024));
    let text = String::from_utf8(chunks.concat()).unwrap();
    let records = csv_records(&text);
    assert_eq!(records.len() as u64, total);
    assert_eq!(records[0]["id"], "r0449");
    assert_eq!(records[449]["id"], "r0000");
    let mut seen: Vec<&str> = records.iter().map(|r| r["id"].as_str()).collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen.len() as u64, total, "no row twice");
    // The places are free again.
    let (status, _, _) = raw(app, "/api/v1/receptions/export?format=csv").await;
    assert_eq!(status, StatusCode::OK);
    station.stop();
}

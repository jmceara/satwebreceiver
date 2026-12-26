// SPDX-License-Identifier: GPL-3.0-or-later

//! The product resources (task 088): the list with filters, sort and paging, the detail by
//! identifier, the state of the index and the re-indexing command, over a real product store,
//! database and image index. Inputs are validated with explicit limits and the standard error
//! format; no answer shows a path.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::format_push_string)]
#![allow(clippy::too_many_lines)]

use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::Value;
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, PRODUCTS_FACETS_PATH, PRODUCTS_PATH,
    PRODUCTS_REINDEX_CANCEL_PATH, PRODUCTS_REINDEX_PATH, PRODUCTS_STATUS_PATH, SystemStatus,
    router,
};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image::{ImageIndex, RenditionSettings, WorkerOptions};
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
    (
        status,
        serde_json::from_str(&text).unwrap_or(Value::Null),
        text,
    )
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value) {
    let (status, body, _) = send(app, Method::GET, path).await;
    (status, body)
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(240);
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

fn image(
    name: &str,
    minute: u64,
    satellite: &str,
    channel: &str,
    region: &str,
    status: &str,
) -> StoredProduct {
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
    dir: tempfile::TempDir,
    threads: ThreadManager,
    store: ProductStore,
    index: ImageIndex,
    database: Database,
    app: Router,
    removed: EventBus<ProductRemoved>,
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
    let app = router(context().with_images(index.clone(), database.clone()));
    Station {
        dir,
        threads,
        store,
        index,
        database,
        app,
        removed,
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

    fn fill(&self) {
        self.offer(image("a.png", 0, "goes-18", "C02", "Full Disk", "complete"));
        self.offer(image(
            "b.png",
            10,
            "goes-19",
            "C02",
            "Mesoscale 1",
            "incomplete",
        ));
        self.offer(image(
            "c.png",
            20,
            "goes-19",
            "C13",
            "Full Disk",
            "complete",
        ));
        self.offer(image(
            "d.png",
            30,
            "goes-19",
            "C13",
            "Full Disk",
            "complete",
        ));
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
    assert_eq!(
        (body["offset"].as_u64(), body["limit"].as_u64()),
        (Some(0), Some(50))
    );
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
    assert_eq!(
        (
            first["widthPx"].as_u64(),
            first["heightPx"].as_u64(),
            first["bitDepth"].as_u64()
        ),
        (Some(10), Some(20), Some(16))
    );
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
    assert_eq!(
        (names(&beyond).as_str(), beyond["total"].as_u64()),
        ("", Some(4))
    );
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
        (
            "satellite=a%00b".into(),
            "satellite",
            "image.invalid_filter",
        ),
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
        (
            "limit=1&limit=2".into(),
            "query",
            "image.repeated_parameter",
        ),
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
async fn the_neighbors_follow_the_order_and_the_filters_of_the_list() {
    let station = station();
    station.fill();
    let app = &station.app;
    // For every listing, the neighbors of every row are the rows around it in the list itself, so
    // the first and the last have no previous and no next.
    for query in [
        "",
        "order=asc",
        "channel=C13",
        "region=Full%20Disk&order=asc",
        "sort=channel&order=asc",
        "sort=satellite",
        "status=complete&sort=region",
        "from=2023-11-14T22:23:20Z&to=2023-11-14T22:43:20Z",
        "channel=C02&order=asc",
    ] {
        let (_, list) = get(app, &format!("{PRODUCTS_PATH}?{query}")).await;
        let ids: Vec<String> = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect();
        assert!(!ids.is_empty(), "{query}");
        for (at, id) in ids.iter().enumerate() {
            let (status, body) = get(app, &format!("{PRODUCTS_PATH}/{id}/neighbors?{query}")).await;
            assert_eq!(status, StatusCode::OK, "{query}: {body}");
            let expect =
                |index: Option<usize>| index.map_or(Value::Null, |i| Value::from(ids[i].clone()));
            assert_eq!(body["previous"], expect(at.checked_sub(1)), "{query} #{at}");
            assert_eq!(
                body["next"],
                expect((at + 1 < ids.len()).then_some(at + 1)),
                "{query} #{at}"
            );
            assert_eq!(
                body["position"].as_u64(),
                Some(at as u64 + 1),
                "{query} #{at}"
            );
            assert_eq!(body["total"].as_u64(), Some(ids.len() as u64), "{query}");
        }
    }
    station.stop();
}

#[tokio::test]
async fn the_neighbors_refuse_what_they_cannot_answer() {
    let station = station();
    station.fill();
    let app = &station.app;
    let (_, list) = get(app, PRODUCTS_PATH).await;
    let id = list["items"][0]["id"].as_str().unwrap().to_owned(); // d: channel C13
    // Not part of the listing: it exists, the filter leaves it out.
    let (status, body) = get(app, &format!("{PRODUCTS_PATH}/{id}/neighbors?channel=C02")).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.not_in_listing");
    // Unknown product, malformed identifier.
    let (status, body) = get(
        app,
        &format!("{PRODUCTS_PATH}/{}/neighbors", "0".repeat(32)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.product_not_found");
    let (status, body) = get(app, &format!("{PRODUCTS_PATH}/nope/neighbors")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "image.invalid_identifier");
    // Invalid parameters are refused as for the list; the paging ones are not accepted.
    for (query, field, code) in [
        ("sort=path", "sort", "image.invalid_sort"),
        ("status=done", "status", "image.invalid_filter"),
        ("limit=1", "limit", "image.unknown_parameter"),
        ("offset=1", "offset", "image.unknown_parameter"),
        ("cursor=o1", "cursor", "image.unknown_parameter"),
        ("path=/etc", "query", "image.unknown_parameter"),
    ] {
        let (status, body) = get(app, &format!("{PRODUCTS_PATH}/{id}/neighbors?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "image.invalid_query", "{query}");
        assert_eq!(body["error"]["fields"][0]["field"], field, "{query}");
        assert_eq!(body["error"]["fields"][0]["code"], code, "{query}");
    }
    station.stop();
}

#[tokio::test]
async fn a_product_is_read_by_its_identifier_and_no_answer_shows_a_path() {
    let station = station();
    station.fill();
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let id = list["items"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(id.len(), 32);
    let (status, detail, text) =
        send(&station.app, Method::GET, &format!("{PRODUCTS_PATH}/{id}")).await;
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
    for bad in [
        "not-an-id",
        &"A".repeat(32),
        &"0".repeat(31),
        "..%2F..%2Fetc",
        &"g".repeat(32),
    ] {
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
    assert!(
        matches!(body["state"].as_str(), Some("Available" | "Running")),
        "{body}"
    );

    // No re-indexing yet: idle, and nothing to cancel.
    let (status, body) = get(&station.app, PRODUCTS_REINDEX_PATH).await;
    assert_eq!(
        (status, body["state"].as_str()),
        (StatusCode::OK, Some("idle"))
    );
    let (status, body, _) = send(&station.app, Method::POST, PRODUCTS_REINDEX_CANCEL_PATH).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "image.reindex_not_running");

    let (status, body, _) = send(&station.app, Method::POST, PRODUCTS_REINDEX_PATH).await;
    assert_eq!(status, StatusCode::ACCEPTED);
    assert!(matches!(
        body["state"].as_str(),
        Some("running" | "finished")
    ));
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

/// A readable 16-bit grayscale PNG of 64 x 48 pixels.
const GRADIENT: &[u8] = include_bytes!("../../../tests/data/api/gradient-64x48-16bit.png");

async fn raw_get(
    app: &Router,
    path: &str,
    if_none_match: Option<&str>,
) -> axum::response::Response {
    let mut request = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:8787");
    if let Some(tag) = if_none_match {
        request = request.header(header::IF_NONE_MATCH, tag);
    }
    app.clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap()
}

#[tokio::test]
async fn the_thumbnail_is_a_png_with_validators_and_never_an_invented_image() {
    let station = station();
    let mut real = image("real.png", 0, "goes-19", "C13", "Full Disk", "complete");
    real.bytes = GRADIENT.to_vec();
    station.offer(real);
    let mut bad = image("bad.png", 10, "goes-19", "C13", "Full Disk", "complete");
    bad.bytes = b"not a png".to_vec();
    station.offer(bad);
    station.offer(StoredProduct {
        kind: "emwin-text".to_owned(),
        bytes: b"TEXT".to_vec(),
        record: "format=swr-product-record/1
status=complete
"
        .to_owned(),
        ..image("w.txt", 20, "goes-19", "C13", "Full Disk", "complete")
    });
    wait("indexed", || station.index.status().indexed == 3);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let ids: Vec<(String, String)> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| {
            (
                item["media"].as_str().unwrap().to_owned(),
                item["id"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    // Newest first: the text, the corrupt image, the real image.
    let (text_id, bad_id, real_id) = (&ids[0].1, &ids[1].1, &ids[2].1);
    assert_eq!(ids[0].0, "other");

    // The real one: first not ready or ready (it was queued on arrival), then a PNG.
    let path = format!("{PRODUCTS_PATH}/{real_id}/thumbnail");
    let mut response = raw_get(&station.app, &path, None).await;
    let deadline = Instant::now() + Duration::from_secs(240);
    while response.status() == StatusCode::SERVICE_UNAVAILABLE {
        assert!(response.headers().contains_key(header::RETRY_AFTER));
        let body = axum::body::to_bytes(response.into_body(), 1 << 16)
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["code"], "image.thumbnail_not_ready");
        assert!(Instant::now() < deadline, "the thumbnail never came");
        tokio::time::sleep(Duration::from_millis(20)).await;
        response = raw_get(&station.app, &path, None).await;
    }
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(etag.starts_with('"') && etag.ends_with("-16\""), "{etag}");
    assert!(
        response.headers()[header::CACHE_CONTROL]
            .to_str()
            .unwrap()
            .contains("max-age")
    );
    let png = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(&png[1..4], b"PNG");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 16);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 12);

    // Conditional requests: a matching tag, a list of tags, a weak tag and a stale one.
    for (tag, status) in [
        (etag.as_str(), StatusCode::NOT_MODIFIED),
        ("\"other\", ".to_owned().as_str(), StatusCode::OK),
        ("*", StatusCode::NOT_MODIFIED),
        ("\"stale-16\"", StatusCode::OK),
    ] {
        let tag = if tag.starts_with("\"other") {
            format!("\"other\", {etag}")
        } else {
            tag.to_owned()
        };
        let expected = if tag.contains(&etag) || tag == "*" {
            StatusCode::NOT_MODIFIED
        } else {
            StatusCode::OK
        };
        let _ = status;
        let response = raw_get(&station.app, &path, Some(&tag)).await;
        assert_eq!(response.status(), expected, "{tag}");
        assert_eq!(response.headers()[header::ETAG], etag.as_str());
    }
    let weak = raw_get(&station.app, &path, Some(&format!("W/{etag}"))).await;
    assert_eq!(weak.status(), StatusCode::NOT_MODIFIED);

    // A corrupt image and a text product have no thumbnail: 422, not a picture.
    wait("the corrupt image is rejected", || {
        station.index.thumbnail_status().failed >= 1
    });
    for id in [bad_id, text_id] {
        let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/thumbnail")).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{id}");
        assert_eq!(body["error"]["code"], "image.thumbnail_unavailable");
    }
    // Identifier validation and unknown products behave as for the detail.
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/not-an-id/thumbnail"),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("image.invalid_identifier"))
    );
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{}/thumbnail", "0".repeat(32)),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("image.product_not_found"))
    );
    // The status shows the thumbnail work.
    let (_, status) = get(&station.app, PRODUCTS_STATUS_PATH).await;
    assert_eq!(status["thumbnails"]["sizePx"], 16);
    assert!(status["thumbnails"]["made"].as_u64().unwrap() >= 1);
    station.stop();
}

/// Asks for `path` until the answer is no longer "not ready"; every "not ready" answer is the
/// documented one (503, `Retry-After`, `image.rendition_not_ready`). Returns the answer and how
/// many times it was not ready.
async fn when_ready(app: &Router, path: &str) -> (axum::response::Response, u32) {
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut waited = 0;
    loop {
        let response = raw_get(app, path, None).await;
        if response.status() != StatusCode::SERVICE_UNAVAILABLE {
            return (response, waited);
        }
        waited += 1;
        assert!(response.headers().contains_key(header::RETRY_AFTER));
        let body = axum::body::to_bytes(response.into_body(), 1 << 16)
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["code"], "image.rendition_not_ready");
        assert!(Instant::now() < deadline, "{path} never came");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// The width and height a JPEG declares.
fn jpeg_size(jpeg: &[u8]) -> (u32, u32) {
    assert_eq!(&jpeg[..2], &[0xFF, 0xD8]);
    let mut at = 2;
    loop {
        let length = usize::from(u16::from_be_bytes([jpeg[at + 2], jpeg[at + 3]]));
        if jpeg[at + 1] == 0xC0 {
            return (
                u32::from(u16::from_be_bytes([jpeg[at + 7], jpeg[at + 8]])),
                u32::from(u16::from_be_bytes([jpeg[at + 5], jpeg[at + 6]])),
            );
        }
        at += 2 + length;
    }
}

/// The validators of a rendition: the tag, a day of private caching, and `304` for the same tag.
async fn check_validators(
    app: &Router,
    path: &str,
    response: &axum::response::Response,
    kind: &str,
) {
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(
        etag.starts_with('"') && etag.contains(kind) && etag.contains("-q85"),
        "{etag}"
    );
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, max-age=86400"
    );
    let same = raw_get(app, path, Some(&etag)).await;
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    assert_eq!(same.headers()[header::ETAG], etag.as_str());
    let body = axum::body::to_bytes(same.into_body(), 1 << 16)
        .await
        .unwrap();
    assert!(body.is_empty(), "a 304 has no body");
    let stale = raw_get(app, path, Some("\"another-tag\"")).await;
    assert_eq!(stale.status(), StatusCode::OK);
}

#[tokio::test]
async fn the_preview_and_the_tiles_are_jpeg_with_validators_and_never_an_invented_image() {
    // The station makes previews of 32 pixels and tiles of 16.
    let station = station();
    let mut real = image("real.png", 0, "goes-19", "C13", "Full Disk", "complete");
    real.bytes = GRADIENT.to_vec();
    station.offer(real);
    let mut bad = image("bad.png", 10, "goes-19", "C13", "Full Disk", "complete");
    bad.bytes = b"not a png".to_vec();
    station.offer(bad);
    station.offer(StoredProduct {
        kind: "emwin-text".to_owned(),
        bytes: b"TEXT".to_vec(),
        record: "format=swr-product-record/1\nstatus=complete\n".to_owned(),
        ..image("w.txt", 20, "goes-19", "C13", "Full Disk", "complete")
    });
    wait("indexed", || station.index.status().indexed == 3);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let ids: Vec<String> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect();
    // Newest first: the text, the corrupt image, the real image.
    let (text_id, bad_id, real_id) = (&ids[0], &ids[1], &ids[2]);
    let (_, detail) = get(&station.app, &format!("{PRODUCTS_PATH}/{real_id}")).await;
    let checksum = detail["checksum"].as_str().unwrap().to_owned();

    // The preview: made after indexing, a JPEG of 32 x 24 (the 64 x 48 image at the setting).
    let path = format!("{PRODUCTS_PATH}/{real_id}/preview");
    let (response, _) = when_ready(&station.app, &path).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
    check_validators(&station.app, &path, &response, "-preview-32").await;
    let jpeg = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(jpeg_size(&jpeg), (32, 24));

    // The card's picture is at most 768 pixels and never larger than the image (64 x 48 here).
    let card_path = format!("{path}?size=card");
    let (response, _) = when_ready(&station.app, &card_path).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(etag.contains("-preview-"), "{etag}");
    let other = raw_get(&station.app, &format!("{path}?size=huge"), None).await;
    assert_eq!(other.status(), StatusCode::BAD_REQUEST);

    // A tile asked for before the pyramid exists: not ready, and the build is queued by it.
    let tile_path = format!("{PRODUCTS_PATH}/{real_id}/tiles/2/0/0");
    assert_eq!(station.index.rendition_status().pyramids, 0);
    let (response, waited) = when_ready(&station.app, &tile_path).await;
    assert!(
        waited >= 1,
        "the first request cannot find a pyramid nobody asked for"
    );
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
    check_validators(&station.app, &tile_path, &response, "-tile-16").await;
    let jpeg = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(jpeg_size(&jpeg), (16, 16));
    assert_eq!(station.index.rendition_status().pyramids, 1);

    // The manifest: 64 x 48 in tiles of 16 is three levels (64, 32, 16).
    let manifest_path = format!("{PRODUCTS_PATH}/{real_id}/tiles");
    let response = raw_get(&station.app, &manifest_path, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "application/json");
    check_validators(&station.app, &manifest_path, &response, "-tiles-16").await;
    let body = axum::body::to_bytes(response.into_body(), 1 << 16)
        .await
        .unwrap();
    let manifest: Value = serde_json::from_slice(&body).unwrap();
    // The sample the frontend tests its guard with (tests/data/api/tiles-manifest.json).
    let sample: Value =
        serde_json::from_str(include_str!("../../../tests/data/api/tiles-manifest.json")).unwrap();
    assert_eq!(manifest, sample);
    assert_eq!(manifest["sourceChecksum"], checksum.as_str());
    // Every tile the manifest promises is served; the smallest level is the whole image.
    for (z, columns, rows) in [(0, 1, 1), (1, 2, 2), (2, 4, 3)] {
        for y in 0..rows {
            for x in 0..columns {
                let path = format!("{PRODUCTS_PATH}/{real_id}/tiles/{z}/{x}/{y}");
                let response = raw_get(&station.app, &path, None).await;
                assert_eq!(response.status(), StatusCode::OK, "{path}");
            }
        }
    }
    let smallest = raw_get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{real_id}/tiles/0/0/0"),
        None,
    )
    .await;
    let jpeg = axum::body::to_bytes(smallest.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(jpeg_size(&jpeg), (16, 12));
    assert_eq!(
        station.index.rendition_status().pyramids,
        1,
        "the pyramid is reused"
    );

    // Tile numbers outside the manifest, or that are not integers: 400 in the standard format.
    for numbers in [
        "3/0/0",
        "2/4/0",
        "2/0/3",
        "0/1/0",
        "0/0/1",
        "-1/0/0",
        "2/x/0",
        "2/0/1.5",
        "2/0/+1",
        "99999999999/0/0",
        "2/0/%20",
        "4294967296/0/0",
    ] {
        let path = format!("{PRODUCTS_PATH}/{real_id}/tiles/{numbers}");
        let (status, body) = get(&station.app, &path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{numbers}");
        assert_eq!(body["error"]["code"], "image.invalid_tile", "{numbers}");
    }

    // A product that is not an image: 404 image.not_an_image on the three resources.
    for resource in ["preview", "tiles", "tiles/0/0/0"] {
        let (status, body) = get(
            &station.app,
            &format!("{PRODUCTS_PATH}/{text_id}/{resource}"),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{resource}");
        assert_eq!(body["error"]["code"], "image.not_an_image", "{resource}");
    }
    // An image that cannot be read has no rendition: 422, not a picture.
    for resource in ["preview", "tiles"] {
        let path = format!("{PRODUCTS_PATH}/{bad_id}/{resource}");
        let (response, _) = when_ready(&station.app, &path).await;
        assert_eq!(
            response.status(),
            StatusCode::UNPROCESSABLE_ENTITY,
            "{resource}"
        );
        let body = axum::body::to_bytes(response.into_body(), 1 << 16)
            .await
            .unwrap();
        let value: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(value["error"]["code"], "image.rendition_unavailable");
        assert!(
            !String::from_utf8_lossy(&body).contains("products"),
            "no path in the answer"
        );
    }
    // Identifier validation and unknown products behave as for the detail.
    for resource in ["preview", "tiles", "tiles/0/0/0"] {
        let (status, body) = get(
            &station.app,
            &format!("{PRODUCTS_PATH}/not-an-id/{resource}"),
        )
        .await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::BAD_REQUEST, Some("image.invalid_identifier"))
        );
        let (status, body) = get(
            &station.app,
            &format!("{PRODUCTS_PATH}/{}/{resource}", "0".repeat(32)),
        )
        .await;
        assert_eq!(
            (status, body["error"]["code"].as_str()),
            (StatusCode::NOT_FOUND, Some("image.product_not_found"))
        );
    }
    station.stop();
}

#[tokio::test]
async fn the_image_is_the_stored_file_or_a_labelled_rendition_with_validators_and_a_fixed_size_set()
{
    let station = station();
    // A PNG whose header says 8 bits is sent as stored (the bytes are not decoded for that); the
    // 16-bit gradient needs a display rendition.
    let mut shallow = GRADIENT.to_vec();
    shallow[24] = 8;
    let mut eight = image("eight.png", 0, "goes-19", "C13", "Full Disk", "complete");
    eight.bytes = shallow.clone();
    station.offer(eight);
    let mut deep = image("deep.png", 10, "goes-19", "C13", "Full Disk", "complete");
    deep.bytes = GRADIENT.to_vec();
    station.offer(deep);
    station.offer(StoredProduct {
        kind: "emwin-text".to_owned(),
        bytes: b"TEXT".to_vec(),
        record: "format=swr-product-record/1\nstatus=complete\n".to_owned(),
        ..image("w.txt", 20, "goes-19", "C13", "Full Disk", "complete")
    });
    wait("indexed", || station.index.status().indexed == 3);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let ids: Vec<String> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect();
    let (text_id, deep_id, eight_id) = (&ids[0], &ids[1], &ids[2]);

    // As stored: the same octets (and so the same checksum), with the type fixed by the server.
    let (_, detail) = get(&station.app, &format!("{PRODUCTS_PATH}/{eight_id}")).await;
    let path = format!("{PRODUCTS_PATH}/{eight_id}/image");
    let response = raw_get(&station.app, &path, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
    assert_eq!(response.headers()["x-image-variant"], "original");
    assert_eq!(response.headers()["x-content-type-options"], "nosniff");
    assert_eq!(
        response.headers()[header::CACHE_CONTROL],
        "private, max-age=86400"
    );
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(etag.ends_with("-original\""), "{etag}");
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(body.as_ref(), shallow.as_slice());
    let digest = swr_storage::files::checksum_of(&body);
    assert_eq!(
        detail["checksum"],
        digest.as_str(),
        "the checksum of the stored file"
    );
    // Conditional request: 304 without a body; another tag gets the file.
    let same = raw_get(&station.app, &path, Some(&etag)).await;
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    assert!(
        axum::body::to_bytes(same.into_body(), 1 << 10)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        raw_get(&station.app, &path, Some("\"other\""))
            .await
            .status(),
        StatusCode::OK
    );

    // A size at least as large as the image leaves it as stored.
    let large = raw_get(&station.app, &format!("{path}?maxSide=1024"), None).await;
    assert_eq!(large.headers()["x-image-variant"], "original");

    // The 16-bit one: first not ready (queued), then a PNG of 8 bits labelled as a rendition.
    let path = format!("{PRODUCTS_PATH}/{deep_id}/image");
    let (response, waited) = when_ready(&station.app, &path).await;
    assert!(
        waited >= 1,
        "the first request cannot find a rendition nobody asked for"
    );
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/png");
    assert_eq!(response.headers()["x-image-variant"], "display-rendition");
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(etag.ends_with("-display-full\""), "{etag}");
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(
        &body[..8],
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
    );
    assert_eq!(
        (body[16..20].to_vec(), body[20..24].to_vec(), body[24]),
        (
            64_u32.to_be_bytes().to_vec(),
            48_u32.to_be_bytes().to_vec(),
            8
        )
    );
    let same = raw_get(&station.app, &path, Some(&etag)).await;
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    // The detail still says what the original is, so the interface can say it.
    let (_, detail) = get(&station.app, &format!("{PRODUCTS_PATH}/{deep_id}")).await;
    assert_eq!(
        (detail["bitDepth"].as_u64(), detail["widthPx"].as_u64()),
        (Some(16), Some(64))
    );

    // The size parameter accepts only the documented values and nothing else is a parameter.
    for query in [
        "maxSide=0",
        "maxSide=1000",
        "maxSide=-1",
        "maxSide=abc",
        "maxSide=",
        "maxSide=1e3",
        "maxSide=999999999999",
    ] {
        let (status, body) = get(
            &station.app,
            &format!("{PRODUCTS_PATH}/{deep_id}/image?{query}"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(
            body["error"]["fields"][0]["code"], "image.invalid_size",
            "{query}"
        );
    }
    for query in [
        "path=../x",
        "format=jpeg",
        "maxSide=1024&maxSide=2048",
        "maxSide=1024&x=1",
    ] {
        let (status, _) = get(
            &station.app,
            &format!("{PRODUCTS_PATH}/{deep_id}/image?{query}"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
    // A product that is not an image, an unknown one and a malformed identifier.
    let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{text_id}/image")).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("image.not_an_image"))
    );
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{}/image", "0".repeat(32)),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("image.product_not_found"))
    );
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/..%2f..%2fetc/image"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_ne!(body["error"]["code"], Value::Null);
    station.stop();
}

#[tokio::test]
async fn an_image_that_cannot_be_decoded_has_no_rendition_and_is_never_replaced_by_a_picture() {
    let station = station();
    let mut bad = image("bad.png", 0, "goes-19", "C13", "Full Disk", "complete");
    bad.bytes = b"not a png".to_vec();
    station.offer(bad);
    wait("indexed", || station.index.status().indexed == 1);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let id = list["items"][0]["id"].as_str().unwrap().to_owned();
    let (response, _) = when_ready(&station.app, &format!("{PRODUCTS_PATH}/{id}/image")).await;
    // The row says 16 bits (the indexed header), the bytes are no PNG: nothing is invented.
    assert_eq!(response.status(), StatusCode::UNPROCESSABLE_ENTITY);
    station.stop();
}

// ---- filters and organization (task 092) -------------------------------------------------------

#[tokio::test]
async fn a_filter_repeated_in_the_query_matches_any_of_its_values() {
    let station = station();
    station.fill();
    let app = &station.app;
    for (query, expected) in [
        ("satellite=goes-18&satellite=goes-19", "dcba"),
        ("channel=C02&channel=C13", "dcba"),
        ("status=incomplete&status=complete", "dcba"),
        ("region=Mesoscale%201&region=Full%20Disk&channel=C02", "ba"),
        ("channel=C13&channel=C13", "dc"),
        ("timeFrom=22:30&timeTo=22:43", "dc"),
        ("timeFrom=22:23&timeTo=22:23", "b"),
        ("timeFrom=22:44", ""),
        ("group=channel", "badc"),
        ("group=satellite&order=asc", "abcd"),
        ("group=date", "dcba"),
        ("group=status&sort=channel", "adcb"),
    ] {
        let (status, body) = get(app, &format!("{PRODUCTS_PATH}?{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}: {body}");
        assert_eq!(names(&body), expected, "{query}");
    }
    station.stop();
}

#[tokio::test]
async fn a_grouped_list_carries_the_groups_with_their_counts_over_every_page() {
    let station = station();
    station.fill();
    let app = &station.app;
    let (_, body) = get(
        app,
        &format!("{PRODUCTS_PATH}?group=channel&limit=1&offset=1"),
    )
    .await;
    assert_eq!(names(&body), "a");
    assert_eq!(body["groups"]["by"], "channel");
    assert_eq!(body["groups"]["truncated"], false);
    assert_eq!(
        body["groups"]["items"],
        serde_json::json!([{"value": "C02", "count": 2}, {"value": "C13", "count": 2}])
    );
    let (_, by_day) = get(app, &format!("{PRODUCTS_PATH}?group=date")).await;
    assert_eq!(
        by_day["groups"]["items"],
        serde_json::json!([{"value": "2023-11-14", "count": 4}])
    );
    let (_, plain) = get(app, PRODUCTS_PATH).await;
    assert!(plain.get("groups").is_none(), "no grouping, no groups");
    station.stop();
}

/// Task 243: a GOES-18 image received through a GOES-19 reception (synthetic stand-in files; the
/// real one is checked by `goes_hrit_relayed_images` of the composition root) is listed, filtered
/// and offered under GOES-18, and says it was relayed through GOES-19; an image of the receiving
/// satellite says nothing of the kind.
#[tokio::test]
async fn a_relayed_image_is_listed_under_its_own_satellite_and_says_it_was_relayed() {
    let station = station();
    let mut relayed = image("r.png", 40, "goes-19", "C13", "Full Disk", "complete");
    relayed.record.push_str(
        "image.satellite=GOES-18
",
    );
    station.offer(image(
        "o.png",
        30,
        "goes-19",
        "C13",
        "Full Disk",
        "complete",
    ));
    station.offer(relayed);
    wait("indexed", || station.index.status().indexed == 2);
    let app = &station.app;

    let (status, body) = get(app, &format!("{PRODUCTS_PATH}?satellite=goes-18")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["total"], 1);
    let item = &body["items"][0];
    assert_eq!(item["satellite"], "goes-18");
    assert_eq!(item["relayedVia"], "goes-19");
    let (_, own) = get(app, &format!("{PRODUCTS_PATH}?satellite=goes-19")).await;
    assert_eq!(own["total"], 1);
    assert_eq!(own["items"][0]["satellite"], "goes-19");
    assert!(own["items"][0].get("relayedVia").is_none(), "{own}");

    // The detail the viewer reads says the same.
    let id = item["id"].as_str().unwrap();
    let (_, detail) = get(app, &format!("{PRODUCTS_PATH}/{id}")).await;
    assert_eq!(
        (&detail["satellite"], &detail["relayedVia"]),
        (&"goes-18".into(), &"goes-19".into())
    );

    // The gallery filter offers both satellites.
    let (_, facets) = get(app, PRODUCTS_FACETS_PATH).await;
    let values: Vec<&str> = facets["satellite"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["value"].as_str().unwrap())
        .collect();
    assert_eq!(values.len(), 2, "{facets}");
    assert!(
        values.contains(&"goes-18") && values.contains(&"goes-19"),
        "{facets}"
    );
    station.stop();
}

#[tokio::test]
async fn the_facets_resource_answers_values_counts_and_date_bounds() {
    let station = station();
    station.fill();
    let app = &station.app;
    let (status, body) = get(app, PRODUCTS_FACETS_PATH).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body["satellite"],
        serde_json::json!({"values": [{"value": "goes-19", "count": 3}, {"value": "goes-18", "count": 1}], "truncated": false})
    );
    assert_eq!(
        body["channel"]["values"][0],
        serde_json::json!({"value": "C02", "count": 2})
    );
    assert_eq!(
        body["type"]["values"][0],
        serde_json::json!({"value": "image-abi", "count": 4})
    );
    assert_eq!(
        body["format"]["values"][0],
        serde_json::json!({"value": "png", "count": 4})
    );
    assert_eq!(
        body["status"]["values"][0],
        serde_json::json!({"value": "complete", "count": 3})
    );
    assert_eq!(body["earliest"], "2023-11-14T22:13:20.000Z");
    assert_eq!(body["latest"], "2023-11-14T22:43:20.000Z");
    // Under the other filters, the criterion's own left out.
    let (_, narrowed) = get(
        app,
        &format!("{PRODUCTS_FACETS_PATH}?channel=C13&media=image"),
    )
    .await;
    assert_eq!(narrowed["channel"]["values"].as_array().unwrap().len(), 2);
    assert_eq!(
        narrowed["satellite"]["values"],
        serde_json::json!([{"value": "goes-19", "count": 2}])
    );
    // An empty selection has no bounds.
    let (_, none) = get(app, &format!("{PRODUCTS_FACETS_PATH}?channel=C99")).await;
    assert_eq!(
        (&none["earliest"], &none["latest"]),
        (&Value::Null, &Value::Null)
    );
    // A page, a sort or a grouping is not a facet parameter.
    for query in [
        "limit=5",
        "offset=1",
        "cursor=o1",
        "sort=time",
        "order=asc",
        "group=channel",
    ] {
        let (status, body) = get(app, &format!("{PRODUCTS_FACETS_PATH}?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(
            body["error"]["fields"][0]["code"], "image.unknown_parameter",
            "{query}"
        );
    }
    station.stop();
}

#[tokio::test]
async fn the_new_parameters_are_validated_with_explicit_types_and_limits() {
    let station = station();
    station.fill();
    let many = (0..21)
        .map(|n| format!("channel=C{n:02}"))
        .collect::<Vec<_>>()
        .join("&");
    let enough = (0..20)
        .map(|n| format!("channel=C{n:02}"))
        .collect::<Vec<_>>()
        .join("&");
    let cases: Vec<(String, &str, &str)> = vec![
        ("group=path".into(), "group", "image.invalid_sort"),
        ("group=".into(), "group", "image.invalid_sort"),
        (
            "group=channel&group=region".into(),
            "query",
            "image.repeated_parameter",
        ),
        ("timeFrom=7:00".into(), "timeFrom", "image.invalid_time"),
        ("timeFrom=24:00".into(), "timeFrom", "image.invalid_time"),
        ("timeTo=12:60".into(), "timeTo", "image.invalid_time"),
        ("timeTo=noon".into(), "timeTo", "image.invalid_time"),
        (
            "timeFrom=18:00&timeTo=06:00".into(),
            "timeTo",
            "image.invalid_time",
        ),
        (
            "timeFrom=08:00&timeFrom=09:00".into(),
            "query",
            "image.repeated_parameter",
        ),
        (
            "status=complete&status=done".into(),
            "status",
            "image.invalid_filter",
        ),
        (many, "channel", "image.invalid_filter"),
        (
            "satellite=ok&satellite=a%00b".into(),
            "satellite",
            "image.invalid_filter",
        ),
    ];
    for (query, field, code) in cases {
        for path in [PRODUCTS_PATH, PRODUCTS_FACETS_PATH] {
            let (status, body) = get(&station.app, &format!("{path}?{query}")).await;
            if path == PRODUCTS_FACETS_PATH && field == "group" {
                continue;
            }
            assert_eq!(status, StatusCode::BAD_REQUEST, "{path}?{query}");
            assert_eq!(
                body["error"]["code"], "image.invalid_query",
                "{path}?{query}"
            );
            assert_eq!(body["error"]["fields"][0]["field"], field, "{path}?{query}");
            assert_eq!(body["error"]["fields"][0]["code"], code, "{path}?{query}");
        }
    }
    let (status, _) = get(&station.app, &format!("{PRODUCTS_PATH}?{enough}")).await;
    assert_eq!(status, StatusCode::OK, "twenty values are accepted");
    station.stop();
}

#[tokio::test]
async fn the_neighbors_follow_the_filters_the_time_of_day_and_the_grouping() {
    let station = station();
    station.fill();
    let app = &station.app;
    for query in [
        "channel=C02&channel=C13&group=channel",
        "timeFrom=22:20&timeTo=22:50",
        "group=satellite&sort=channel&order=asc",
        "group=date&order=asc",
    ] {
        let (_, list) = get(app, &format!("{PRODUCTS_PATH}?{query}")).await;
        let ids: Vec<String> = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|item| item["id"].as_str().unwrap().to_owned())
            .collect();
        for (n, id) in ids.iter().enumerate() {
            let (status, body) =
                get(app, &format!("/api/v1/products/{id}/neighbors?{query}")).await;
            assert_eq!(status, StatusCode::OK, "{query}");
            assert_eq!(body["position"], n + 1, "{query}");
            assert_eq!(body["total"], ids.len(), "{query}");
            let neighbor = |at: Option<usize>| {
                at.and_then(|i| ids.get(i))
                    .map_or(Value::Null, |v| Value::String(v.clone()))
            };
            assert_eq!(body["previous"], neighbor(n.checked_sub(1)), "{query}");
            assert_eq!(body["next"], neighbor(Some(n + 1)), "{query}");
        }
    }
    station.stop();
}

#[tokio::test]
async fn the_catalog_describes_what_it_knows_counts_what_the_index_holds_and_lists_the_rest_raw() {
    use swr_satellite::{Catalog, SatelliteManager};
    let station = station();
    // Channels `13` and `2` are described by the catalog of the plugin; `C13` and `C99` are not.
    station.offer(image("a.png", 0, "goes-19", "13", "Full Disk", "complete"));
    station.offer(image("b.png", 50, "goes-19", "13", "Full Disk", "complete"));
    station.offer(image("c.png", 5, "goes-19", "2", "Full Disk", "complete"));
    station.offer(image("d.png", 9, "goes-19", "C99", "Full Disk", "complete"));
    station.offer(image(
        "e.png",
        7,
        "mystery-1",
        "13",
        "Full Disk",
        "complete",
    ));
    wait("indexed", || station.index.status().indexed == 5);
    let mut catalogs = swr_image::CatalogSet::new();
    catalogs
        .add(
            "goes-hrit",
            include_str!("../../swr-plugin-goes-hrit/catalog/goes-r-hrit.json"),
        )
        .unwrap();
    let app = router(
        context()
            .with_images(station.index.clone(), station.database.clone())
            .with_satellites(Arc::new(SatelliteManager::new(Catalog::builtin())))
            .with_catalogs(Arc::new(catalogs)),
    );
    let (status, body) = get(&app, "/api/v1/catalog").await;
    assert_eq!(status, StatusCode::OK);
    let satellites = body["satellites"].as_array().unwrap();
    let find = |id: &str| satellites.iter().find(|s| s["id"] == id).unwrap();
    let goes19 = find("goes-19");
    assert_eq!(goes19["activeTransmission"], "hrit");
    let channels = goes19["channels"].as_array().unwrap();
    let channel = |id: &str| channels.iter().find(|c| c["id"] == id).unwrap();
    let c13 = channel("13");
    assert_eq!(
        (c13["described"].as_bool(), c13["count"].as_u64()),
        (Some(true), Some(2))
    );
    assert_eq!(c13["latest"], "2023-11-14T23:03:20.000Z");
    assert_eq!(c13["carriedByActiveTransmission"], true);
    assert_eq!(c13["wavelengthMicrometers"], 10.35);
    assert_eq!(c13["shortName"]["pt-BR"], "Janela do infravermelho limpa");
    // A described channel with no product is listed with zero and no time.
    let c7 = channel("7");
    assert_eq!(
        (c7["count"].as_u64(), &c7["latest"]),
        (Some(0), &Value::Null)
    );
    // A described channel the transmission does not carry says so.
    assert_eq!(channel("1")["carriedByActiveTransmission"], false);
    // A value of the index absent from the catalog: raw id, not described.
    let raw = channel("C99");
    assert_eq!(
        (raw["described"].as_bool(), raw["count"].as_u64()),
        (Some(false), Some(1))
    );
    assert!(raw.get("shortName").is_none());
    let kind = goes19["productKinds"]
        .as_array()
        .unwrap()
        .iter()
        .find(|k| k["id"] == "image-abi")
        .unwrap();
    assert_eq!(
        (kind["described"].as_bool(), kind["count"].as_u64()),
        (Some(true), Some(4))
    );
    assert_eq!(kind["nominalRepeatMinutes"], 30);
    // A satellite with no profile: its products are listed, none described.
    let mystery = find("mystery-1");
    assert_eq!(mystery["channels"][0]["described"], false);
    assert_eq!(mystery["productKinds"][0]["count"], 1);
    // Without the satellite manager the resource is not implemented.
    let bare = router(context().with_images(station.index.clone(), station.database.clone()));
    assert_eq!(
        get(&bare, "/api/v1/catalog").await.0,
        StatusCode::NOT_IMPLEMENTED
    );
    station.stop();
}

#[tokio::test]
async fn the_latest_resource_gives_the_newest_image_per_product_and_validates_the_satellite() {
    use swr_satellite::{Catalog, SatelliteManager};
    let station = station();
    station.offer(image("a.png", 0, "goes-19", "13", "Full Disk", "complete"));
    station.offer(image(
        "b.png",
        20,
        "goes-19",
        "13",
        "Full Disk",
        "incomplete",
    ));
    station.offer(image("c.png", 5, "goes-19", "2", "Full Disk", "complete"));
    station.offer(image("d.png", 60, "goes-18", "13", "Full Disk", "complete"));
    wait("indexed", || station.index.status().indexed == 4);
    let app = router(
        context()
            .with_images(station.index.clone(), station.database.clone())
            .with_satellites(Arc::new(SatelliteManager::new(Catalog::builtin()))),
    );
    let (status, body) = get(&app, "/api/v1/products/latest?satellite=goes-19").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["satellite"], "goes-19");
    let items = body["items"].as_array().unwrap();
    assert_eq!(
        items.len(),
        2,
        "one card per channel, the other satellite left out"
    );
    let c13 = items.iter().find(|i| i["channel"] == "13").unwrap();
    assert_eq!(c13["time"], "2023-11-14T22:33:20.000Z");
    assert_eq!(c13["status"], "incomplete");
    assert_eq!(
        (c13["width"].as_u64(), c13["height"].as_u64()),
        (Some(10), Some(20))
    );
    assert_eq!(c13["productType"], "image-abi");
    assert!(c13["id"].as_str().is_some_and(|id| id.len() == 32));
    assert!(c13.get("path").is_none());
    // Missing, unknown, malformed and extra parameters use the standard error format.
    for (path, expected, code) in [
        (
            "/api/v1/products/latest",
            StatusCode::BAD_REQUEST,
            "image.invalid_query",
        ),
        (
            "/api/v1/products/latest?satellite=",
            StatusCode::BAD_REQUEST,
            "image.invalid_query",
        ),
        (
            "/api/v1/products/latest?satellite=nope-1",
            StatusCode::NOT_FOUND,
            "satellite.unknown_profile",
        ),
        (
            "/api/v1/products/latest?satellite=goes-19&limit=1",
            StatusCode::BAD_REQUEST,
            "image.invalid_query",
        ),
        (
            "/api/v1/products/latest?satellite=goes-19&satellite=goes-18",
            StatusCode::BAD_REQUEST,
            "image.invalid_query",
        ),
    ] {
        let (status, body) = get(&app, path).await;
        assert_eq!(status, expected, "{path}");
        assert_eq!(body["error"]["code"], code, "{path}");
    }
    // Without the satellite manager the resource is not implemented.
    let bare = router(context().with_images(station.index.clone(), station.database.clone()));
    assert_eq!(
        get(&bare, "/api/v1/products/latest?satellite=goes-19")
            .await
            .0,
        StatusCode::NOT_IMPLEMENTED
    );
    station.stop();
}

/// An ABI level 2 product: it has no channel, only the product the record names (task 270).
fn level_two(name: &str, minute: u64, product: &str) -> StoredProduct {
    let mut stored = image(name, minute, "goes-19", "N/A", "Full Disk", "complete");
    stored.record.push_str(&format!(
        "image.product={product}
"
    ));
    stored
}

#[tokio::test]
async fn a_product_without_a_channel_is_listed_under_its_title_in_the_latest_resource_and_the_detail()
 {
    use swr_satellite::{Catalog, SatelliteManager};
    let station = station();
    station.offer(level_two("acha.png", 0, "ACHA"));
    station.offer(level_two("lst.png", 5, "LST"));
    station.offer(image(
        "c13.png",
        10,
        "goes-19",
        "13",
        "Full Disk",
        "complete",
    ));
    wait("indexed", || station.index.status().indexed == 3);
    let app = router(
        context()
            .with_images(station.index.clone(), station.database.clone())
            .with_satellites(Arc::new(SatelliteManager::new(Catalog::builtin()))),
    );
    let (status, body) = get(&app, "/api/v1/products/latest?satellite=goes-19").await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(
        items.len(),
        3,
        "one card for each level 2 product and one for the channel"
    );
    let mut titles: Vec<&str> = items.iter().filter_map(|i| i["title"].as_str()).collect();
    titles.sort_unstable();
    assert_eq!(titles, ["ACHA", "LST"]);
    // A product with a channel is named by its channel: it carries no title.
    let c13 = items.iter().find(|i| i["channel"] == "13").unwrap();
    assert!(c13.get("title").is_none());
    let acha = items.iter().find(|i| i["title"] == "ACHA").unwrap();
    assert!(acha["channel"].is_null());
    // The list and the detail carry it too.
    let id = acha["id"].as_str().unwrap();
    let (_, detail) = get(&app, &format!("/api/v1/products/{id}")).await;
    assert_eq!(detail["title"], "ACHA");
    let (_, list) = get(&app, PRODUCTS_PATH).await;
    let listed: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|i| i["title"].as_str())
        .collect();
    assert_eq!(listed.len(), 2);
    station.stop();
}

fn stamp(minute: u64) -> String {
    let time = BASE + minute * 60;
    swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(time))
}

fn goes_catalogs() -> Arc<swr_image::CatalogSet> {
    let mut catalogs = swr_image::CatalogSet::new();
    catalogs
        .add(
            "goes-hrit",
            include_str!("../../swr-plugin-goes-hrit/catalog/goes-r-hrit.json"),
        )
        .unwrap();
    Arc::new(catalogs)
}

#[tokio::test]
async fn the_series_resource_gives_the_frames_in_order_with_the_gaps_and_validates_the_query() {
    let station = station();
    // Image product `image-abi` repeats every 30 minutes in the catalog: 0, 30, 60, then a gap.
    for (name, minute, status) in [
        ("a.png", 60, "complete"),
        ("b.png", 0, "complete"),
        ("c.png", 30, "incomplete"),
        ("d.png", 150, "complete"),
        ("e.png", 180, "complete"),
    ] {
        station.offer(image(name, minute, "goes-19", "13", "Full Disk", status));
    }
    station.offer(image("f.png", 40, "goes-19", "2", "Full Disk", "complete"));
    station.offer(image("g.png", 41, "goes-18", "13", "Full Disk", "complete"));
    wait("indexed", || station.index.status().indexed == 7);
    let app = router(
        context()
            .with_images(station.index.clone(), station.database.clone())
            .with_catalogs(goes_catalogs()),
    );
    let (from, to) = (stamp(0), stamp(210));
    let base = format!(
        "/api/v1/products/series?satellite=goes-19&productType=image-abi&channel=13&region=Full%20Disk&from={from}&to={to}"
    );
    let (status, body) = get(&app, &base).await;
    assert_eq!(status, StatusCode::OK);
    let frames = body["frames"].as_array().unwrap();
    let times: Vec<&str> = frames.iter().map(|f| f["time"].as_str().unwrap()).collect();
    assert_eq!(
        times,
        [
            "2023-11-14T22:13:20.000Z",
            "2023-11-14T22:43:20.000Z",
            "2023-11-14T23:13:20.000Z",
            "2023-11-15T00:43:20.000Z",
            "2023-11-15T01:13:20.000Z"
        ]
    );
    assert_eq!(frames[1]["status"], "incomplete");
    assert!(frames[0]["id"].as_str().is_some_and(|id| id.len() == 32));
    assert!(frames[0].get("path").is_none());
    assert_eq!(body["truncated"], false);
    // 60 to 150 minutes is 90: three repeat times, two frames missing; the end of the range is 30
    // minutes after the last frame, which is not a gap.
    assert_eq!(
        body["gaps"],
        serde_json::json!([{
            "from": "2023-11-14T23:13:20.000Z",
            "to": "2023-11-15T00:43:20.000Z",
            "missingFrames": 2
        }])
    );
    // Half-open range: a frame at `to` is left out.
    let (_, body) = get(
        &app,
        &base.replace(&format!("to={to}"), &format!("to={}", stamp(180))),
    )
    .await;
    assert_eq!(body["frames"].as_array().unwrap().len(), 4);
    // A range with no frame is one gap; a product that does not exist has no frames.
    let (_, body) = get(&app, &base.replace("channel=13", "channel=99")).await;
    assert_eq!(body["frames"], serde_json::json!([]));
    assert_eq!(body["gaps"].as_array().unwrap().len(), 1);
    assert_eq!(body["gaps"][0]["missingFrames"], 6);
    // An empty channel selects the products that have none.
    let (status, body) = get(
        &app,
        &base.replace("channel=13&region=Full%20Disk", "channel=&region="),
    )
    .await;
    assert_eq!(
        (status, body["frames"].as_array().unwrap().len()),
        (StatusCode::OK, 0)
    );
    // Missing, malformed and out-of-range parameters use the standard error format.
    let wide = stamp(7 * 24 * 60 + 1);
    for (path, field) in [
        ("/api/v1/products/series".to_owned(), "satellite"),
        (base.replace("satellite=goes-19&", ""), "satellite"),
        (base.replace("productType=image-abi&", ""), "productType"),
        (base.replace("channel=13&", ""), "channel"),
        (base.replace("&region=Full%20Disk", ""), "region"),
        (base.replace(&format!("&from={from}"), ""), "from"),
        (base.replace(&format!("&to={to}"), ""), "to"),
        (
            base.replace(&format!("from={from}"), "from=yesterday"),
            "from",
        ),
        (
            base.replace(&format!("to={to}"), &format!("to={from}")),
            "to",
        ),
        (
            base.replace(&format!("to={to}"), &format!("to={}", stamp(0)))
                .replace(&format!("from={from}"), &format!("from={}", stamp(5))),
            "to",
        ),
        (
            base.replace(&format!("to={to}"), &format!("to={wide}")),
            "to",
        ),
        (format!("{base}&limit=5"), "query"),
        (format!("{base}&channel=14"), "channel"),
    ] {
        let (status, body) = get(&app, &path).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{path}");
        assert_eq!(body["error"]["code"], "image.invalid_query", "{path}");
        let fields = body["error"]["fields"].as_array().unwrap();
        assert!(fields.iter().any(|f| f["field"] == field), "{path}: {body}");
    }
    // Exactly seven days is accepted.
    let week = stamp(7 * 24 * 60);
    let (status, _) = get(
        &app,
        &base.replace(&format!("to={to}"), &format!("to={week}")),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Without the image index the resource is not implemented.
    assert_eq!(
        get(&router(context()), &base).await.0,
        StatusCode::NOT_IMPLEMENTED
    );
    station.stop();
}

#[tokio::test]
async fn the_series_is_cut_to_the_configured_frames_keeping_the_newest_and_never_calls_the_cut_a_gap()
 {
    let station = station();
    for minute in 0..14u64 {
        station.offer(image(
            &format!("p{minute}.png"),
            minute * 30,
            "goes-19",
            "13",
            "Full Disk",
            "complete",
        ));
    }
    wait("indexed", || station.index.status().indexed == 14);
    let mut settings = swr_config::Settings::default();
    settings.images.animation_max_frames = 10;
    let manager = Arc::new(swr_config::ConfigManager::new(settings, EventBus::new()));
    let app = router(
        context()
            .with_images(station.index.clone(), station.database.clone())
            .with_catalogs(goes_catalogs())
            .with_config(swr_api::ConfigServices::new(manager, None)),
    );
    let path = format!(
        "/api/v1/products/series?satellite=goes-19&productType=image-abi&channel=13&region=Full%20Disk&from={}&to={}",
        stamp(0),
        stamp(14 * 30)
    );
    let (status, body) = get(&app, &path).await;
    assert_eq!(status, StatusCode::OK);
    let frames = body["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 10);
    assert_eq!(body["truncated"], true);
    assert_eq!(
        frames[0]["time"], "2023-11-15T00:13:20.000Z",
        "the newest ten: from the fifth"
    );
    assert_eq!(frames[9]["time"], "2023-11-15T04:43:20.000Z");
    assert_eq!(
        body["gaps"],
        serde_json::json!([]),
        "the frames left out are not missing ones"
    );
    station.stop();
}

#[tokio::test]
async fn the_metadata_has_its_sections_the_headers_as_text_and_no_absolute_path() {
    let station = station();
    let mut product = image("m.png", 0, "goes-19", "C13", "Full Disk", "complete");
    product
        .record
        .push_str("note=<script>alert(1)</script>\nodd=bad\x00ctl\n");
    station.offer(product);
    wait("indexed", || station.index.status().indexed == 1);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let id = list["items"][0]["id"].as_str().unwrap().to_owned();
    let (status, body, text) = send(
        &station.app,
        Method::GET,
        &format!("{PRODUCTS_PATH}/{id}/metadata"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["id"], id.as_str());
    assert_eq!(body["product"]["satellite"], "goes-19");
    assert_eq!(body["product"]["channel"], "C13");
    assert_eq!(body["product"]["status"], "complete");
    assert_eq!(body["product"]["timeFromReception"], false);
    assert_eq!(body["file"]["checksumAlgorithm"], "sha256");
    assert_eq!(body["file"]["checksum"].as_str().unwrap().len(), 64);
    assert!(
        body["file"]["path"]
            .as_str()
            .unwrap()
            .starts_with("products/")
    );
    assert_eq!(body["reception"]["reception"], "reception-1");
    let headers = body["sourceHeaders"].as_array().unwrap();
    let header = |name: &str| headers.iter().find(|h| h["name"] == name).unwrap();
    assert_eq!(header("image.channel")["value"], "C13");
    // Hostile values stay text exactly as received; a control character is replaced and flagged.
    assert_eq!(header("note")["value"], "<script>alert(1)</script>");
    assert_eq!(header("odd")["replaced"], true);
    assert!(
        !text.contains(":\\") && !text.contains(":/"),
        "an absolute path leaked: {text}"
    );
    assert!(body["derivedVersions"].is_array());
    // Refusals.
    let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/metadata?x=1")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"]["fields"][0]["code"],
        "image.unknown_parameter"
    );
    let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/not-an-id/metadata")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "image.invalid_identifier");
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{}/metadata", "0".repeat(32)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.product_not_found");
    station.stop();
}

#[tokio::test]
async fn the_history_is_paged_newest_first_validated_and_has_the_real_events() {
    let station = station();
    station.offer(image("h.png", 0, "goes-19", "C13", "Full Disk", "complete"));
    wait("indexed", || station.index.status().indexed == 1);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let id = list["items"][0]["id"].as_str().unwrap().to_owned();
    let path = format!("{PRODUCTS_PATH}/{id}/history");
    wait("the history is written", || {
        station.index.status().indexed == 1 && history_len(&station, &path) >= 3
    });
    let (status, body) = get(&station.app, &path).await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert_eq!(
        usize::try_from(body["total"].as_u64().unwrap()).unwrap(),
        items.len()
    );
    let kinds: Vec<&str> = items.iter().map(|i| i["type"].as_str().unwrap()).collect();
    for kind in ["received", "stored", "indexed"] {
        assert!(kinds.contains(&kind), "{kind} missing in {kinds:?}");
    }
    // Newest first: the sequence numbers fall.
    let seqs: Vec<u64> = items.iter().map(|i| i["seq"].as_u64().unwrap()).collect();
    assert!(seqs.windows(2).all(|w| w[0] > w[1]), "{seqs:?}");
    assert!(items[0]["detail"].is_object());
    // Paging.
    let (_, page) = get(&station.app, &format!("{path}?limit=1&offset=1")).await;
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
    assert_eq!(page["items"][0]["seq"].as_u64().unwrap(), seqs[1]);
    assert_eq!(
        (page["limit"].as_u64(), page["offset"].as_u64()),
        (Some(1), Some(1))
    );
    for query in ["limit=0", "limit=201", "limit=x", "offset=-1", "foo=1"] {
        let (status, body) = get(&station.app, &format!("{path}?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert!(
            !body["error"]["fields"].as_array().unwrap().is_empty(),
            "{query}"
        );
    }
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{}/history", "0".repeat(32)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.product_not_found");
    station.stop();
}

/// The total of the history, read through the database (a blocking helper for `wait`).
fn history_len(station: &Station, path: &str) -> u64 {
    let id = path.split('/').nth_back(1).unwrap().to_owned();
    swr_storage::history::list_blocking(&station.database, &id, 200)
        .map_or(0, |entries| u64::try_from(entries.len()).unwrap())
}

// ---- the coverage and the partial image (task 094) --------------------------------------------

/// An incomplete 10 by 20 image whose lines 5 to 9 were never received (fill 0 in the file).
fn gapped(name: &str, minute: u64, status: &str, coverage: &str) -> StoredProduct {
    let pixels: Vec<u8> = (0..20_usize)
        .flat_map(|y| std::iter::repeat_n(if (5..10).contains(&y) { 0_u8 } else { 200 }, 10))
        .collect();
    let mut product = image(name, minute, "goes-19", "C13", "Full Disk", status);
    product.bytes = swr_image::rendition::encode::png(&pixels, 10, 20).unwrap();
    product
        .record
        .push_str("image.columns=10\nimage.lines=20\n");
    product.record.push_str(coverage);
    product
}

const FOUR_SEGMENTS: &str = "image.segments=4\nimage.segments_received=3\nimage.missing_segments=2\n\
    image.missing_lines=5-9\nimage.missing_line_count=5\nimage.closed=timeout\n\
    reason=segments missing; filled\n";

#[tokio::test]
async fn the_coverage_lists_the_missing_regions_with_the_real_counts_and_says_when_it_does_not_know()
 {
    let station = station();
    station.offer(gapped("known.png", 0, "incomplete", FOUR_SEGMENTS));
    station.offer(gapped("unknown.png", 10, "incomplete", ""));
    station.offer(gapped(
        "whole.png",
        20,
        "complete",
        "image.segments=4\nimage.segments_received=4\n",
    ));
    wait("indexed", || station.index.status().indexed == 3);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let item = |minute: &str| {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["time"].as_str().unwrap()[14..16] == *minute)
            .unwrap()
            .clone()
    };
    let (whole, unknown, known) = (item("33"), item("23"), item("13"));
    // The counts are the real ones; a complete product carries none; unknown stays null.
    assert_eq!(
        known["completeness"],
        serde_json::json!({ "segmentsReceived": 3, "segmentsExpected": 4 })
    );
    assert_eq!(
        unknown["completeness"],
        serde_json::json!({ "segmentsReceived": null, "segmentsExpected": null })
    );
    assert!(whole.get("completeness").is_none());

    let path = |item: &Value| format!("{PRODUCTS_PATH}/{}/coverage", item["id"].as_str().unwrap());
    let (status, body) = get(&station.app, &path(&known)).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["known"], true);
    assert_eq!(
        (
            body["segmentsReceived"].as_u64(),
            body["segmentsExpected"].as_u64()
        ),
        (Some(3), Some(4))
    );
    assert_eq!(body["missingSegments"], serde_json::json!([2]));
    assert_eq!(
        body["missingRegions"],
        serde_json::json!([{ "x": 0, "y": 5, "width": 10, "height": 5, "kind": "missing" }])
    );
    assert_eq!(
        (
            body["missingLines"].as_u64(),
            body["regionsComplete"].as_bool()
        ),
        (Some(5), Some(true))
    );
    assert_eq!(
        (body["widthPx"].as_u64(), body["heightPx"].as_u64()),
        (Some(10), Some(20))
    );
    assert_eq!(
        (body["closedBy"].as_str(), body["status"].as_str()),
        (Some("timeout"), Some("incomplete"))
    );

    let (_, body) = get(&station.app, &path(&unknown)).await;
    assert_eq!(body["known"], false, "nothing is estimated");
    assert_eq!(body["segmentsExpected"], Value::Null);
    assert_eq!(body["missingRegions"], serde_json::json!([]));

    let (_, body) = get(&station.app, &path(&whole)).await;
    assert_eq!(
        (body["known"].as_bool(), body["missingRegions"].clone()),
        (Some(true), serde_json::json!([]))
    );
    assert_eq!(body["segmentsReceived"], 4);

    // Refusals.
    let (status, body) = get(&station.app, &format!("{}?x=1", path(&known))).await;
    assert_eq!(
        (status, body["error"]["fields"][0]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("image.unknown_parameter"))
    );
    let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/not-an-id/coverage")).await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::BAD_REQUEST, Some("image.invalid_identifier"))
    );
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{}/coverage", "0".repeat(32)),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("image.product_not_found"))
    );
    station.stop();
}

#[tokio::test]
async fn the_image_of_an_incomplete_product_is_a_labelled_partial_rendition_without_the_fill() {
    let station = station();
    station.offer(gapped("known.png", 0, "incomplete", FOUR_SEGMENTS));
    station.offer(gapped("unknown.png", 10, "incomplete", ""));
    wait("indexed", || station.index.status().indexed == 2);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let id_at = |minute: &str| {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["time"].as_str().unwrap()[14..16] == *minute)
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let (known, unknown) = (id_at("13"), id_at("23"));
    let path = format!("{PRODUCTS_PATH}/{known}/image");
    let (response, _) = when_ready(&station.app, &path).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["x-image-variant"], "partial-rendition");
    let etag = response.headers()[header::ETAG]
        .to_str()
        .unwrap()
        .to_owned();
    assert!(etag.contains("-partial-full-"), "{etag}");
    let body = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    assert_eq!(
        body[25], 4,
        "grayscale with alpha: the missing lines carry no data"
    );
    assert_eq!(
        raw_get(&station.app, &path, Some(&etag)).await.status(),
        StatusCode::NOT_MODIFIED
    );

    // A product whose coverage is unknown is sent as stored: nothing is hidden or invented.
    let (response, _) = when_ready(&station.app, &format!("{PRODUCTS_PATH}/{unknown}/image")).await;
    assert_eq!(response.headers()["x-image-variant"], "original");
    station.stop();
}

// ---- the export of the original and of the derived versions (task 095) ------------------------

async fn body_of(response: axum::response::Response) -> Vec<u8> {
    axum::body::to_bytes(response.into_body(), 1 << 22)
        .await
        .unwrap()
        .to_vec()
}

async fn ranged(app: &Router, path: &str, range: &str) -> axum::response::Response {
    let request = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::RANGE, range)
        .body(Body::empty())
        .unwrap();
    app.clone().oneshot(request).await.unwrap()
}

#[allow(clippy::used_underscore_binding)]
/// The file of a product on disk, found through its metadata (the test knows the data root).
async fn file_of(station: &Station, id: &str) -> std::path::PathBuf {
    let (_, metadata) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/metadata")).await;
    let path = metadata["file"]["path"].as_str().unwrap();
    station
        .dir
        .path()
        .join("products")
        .join(path.strip_prefix("products/").unwrap())
}

async fn first_id(station: &Station) -> String {
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    list["items"][0]["id"].as_str().unwrap().to_owned()
}

fn history_kinds(station: &Station, id: &str) -> Vec<String> {
    swr_storage::history::list_blocking(&station.database, id, 200)
        .unwrap()
        .into_iter()
        .map(|entry| entry.kind)
        .collect()
}

#[allow(clippy::used_underscore_binding)]
/// Records a derived file under the data root for the original `parent`; returns its identifier.
fn derive(station: &Station, parent: &str, relative: &str, kind: &str, bytes: &[u8]) -> String {
    let root = station.dir.path().join("products");
    let target = root.join(relative);
    std::fs::create_dir_all(target.parent().unwrap()).unwrap();
    std::fs::write(&target, bytes).unwrap();
    let reference = swr_storage::files::FileReference {
        area: swr_storage::Area::Derived,
        path: relative.to_owned(),
        size: bytes.len() as u64,
        checksum: swr_storage::files::checksum_of(bytes),
        layout_version: swr_storage::LAYOUT_VERSION,
        satellite: Some("goes-19".to_owned()),
        plugin: "goes-hrit".to_owned(),
        product_type: kind.to_owned(),
        product_time: UNIX_EPOCH + Duration::from_secs(BASE),
        time_from_reception: false,
        stored_at: UNIX_EPOCH + Duration::from_secs(BASE + 100),
        reception: None,
        parent_id: Some(parent.to_owned()),
    };
    swr_storage::files::record_blocking(&station.database, &reference).unwrap();
    reference.id()
}

#[tokio::test]
async fn the_original_is_downloaded_byte_for_byte_with_its_checksum_range_and_headers() {
    let station = station();
    station.offer(image("o.png", 0, "goes-19", "C13", "Full Disk", "complete"));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let on_disk = std::fs::read(file_of(&station, &id).await).unwrap();
    let path = format!("{PRODUCTS_PATH}/{id}/download");

    let response = raw_get(&station.app, &path, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    let h = response.headers().clone();
    assert_eq!(h[header::CONTENT_TYPE], "image/png");
    assert_eq!(
        h[header::CONTENT_LENGTH],
        on_disk.len().to_string().as_str()
    );
    assert_eq!(h[header::ACCEPT_RANGES], "bytes");
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert_eq!(h["x-export-version"], "original");
    let disposition = h[header::CONTENT_DISPOSITION].to_str().unwrap();
    assert!(
        disposition.starts_with("attachment; filename=\""),
        "{disposition}"
    );
    assert!(
        disposition.contains("goes-19_image-abi_C13_20231114T221320Z_original.png"),
        "{disposition}"
    );
    let (_, detail) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}")).await;
    assert_eq!(h["x-checksum-sha256"], detail["checksum"].as_str().unwrap());
    let etag = h[header::ETAG].to_str().unwrap().to_owned();
    let body = body_of(response).await;
    assert_eq!(body, on_disk, "byte-identical to the stored file");
    assert_eq!(
        swr_storage::files::checksum_of(&body),
        detail["checksum"].as_str().unwrap()
    );

    // One range, a suffix, an open range; a range beyond the end; several ranges are ignored.
    let part = ranged(&station.app, &path, "bytes=2-9").await;
    assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        part.headers()[header::CONTENT_RANGE],
        format!("bytes 2-9/{}", on_disk.len()).as_str()
    );
    assert_eq!(body_of(part).await, on_disk[2..10]);
    let tail = ranged(&station.app, &path, "bytes=-5").await;
    assert_eq!(tail.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(body_of(tail).await, on_disk[on_disk.len() - 5..]);
    let open = ranged(
        &station.app,
        &path,
        &format!("bytes={}-", on_disk.len() - 3),
    )
    .await;
    assert_eq!(body_of(open).await, on_disk[on_disk.len() - 3..]);
    let beyond = ranged(&station.app, &path, &format!("bytes={}-", on_disk.len())).await;
    assert_eq!(beyond.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(
        beyond.headers()[header::CONTENT_RANGE],
        format!("bytes */{}", on_disk.len()).as_str()
    );
    let error: Value = serde_json::from_slice(&body_of(beyond).await).unwrap();
    assert_eq!(error["error"]["code"], "image.range_not_satisfiable");
    let many = ranged(&station.app, &path, "bytes=0-1,4-5").await;
    assert_eq!(many.status(), StatusCode::OK);
    assert_eq!(body_of(many).await, on_disk);

    // Validators, HEAD, and what no request can ask.
    assert_eq!(
        raw_get(&station.app, &path, Some(&etag)).await.status(),
        StatusCode::NOT_MODIFIED
    );
    let (status, _, text) = send(&station.app, Method::HEAD, &path).await;
    assert_eq!((status, text.is_empty()), (StatusCode::OK, true));
    for query in ["path=../x", "name=x", "download=1"] {
        let (status, _) = get(&station.app, &format!("{path}?{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
    }
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/..%2f..%2fetc/download"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "image.invalid_identifier");
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{}/download", "0".repeat(32)),
    )
    .await;
    assert_eq!(
        (status, body["error"]["code"].as_str()),
        (StatusCode::NOT_FOUND, Some("image.product_not_found"))
    );
    // Reading never changed the file.
    assert_eq!(
        std::fs::read(file_of(&station, &id).await).unwrap(),
        on_disk
    );
    station.stop();
}

#[tokio::test]
async fn derived_versions_are_listed_labelled_and_downloaded_by_identifier_of_their_own_product() {
    let station = station();
    station.offer(image("a.png", 0, "goes-19", "C13", "Full Disk", "complete"));
    let mut deep = image("b.png", 10, "goes-19", "C02", "Full Disk", "incomplete");
    deep.bytes = GRADIENT.to_vec();
    station.offer(deep);
    wait("indexed", || station.index.status().indexed == 2);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let (second, first) = (
        list["items"][0]["id"].as_str().unwrap().to_owned(),
        list["items"][1]["id"].as_str().unwrap().to_owned(),
    );
    let bytes = png(8, 4);
    let derived = derive(
        &station,
        &first,
        "derived/e1/enhanced.png",
        "enhanced-image",
        &bytes,
    );
    let other = derive(
        &station,
        &second,
        "derived/e2/enhanced.png",
        "enhanced-image",
        &bytes,
    );

    let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{first}/exports")).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["original"]["status"], "complete");
    assert_eq!(body["original"]["incomplete"], false);
    assert_eq!(body["original"]["available"], true);
    assert_eq!(body["original"]["checksumAlgorithm"], "sha256");
    assert!(
        body["original"]["fileName"]
            .as_str()
            .unwrap()
            .ends_with("_original.png")
    );
    let items = body["derived"].as_array().unwrap();
    assert_eq!(items.len(), 1, "{body}");
    let item = &items[0];
    assert_eq!(item["id"], derived.as_str());
    assert_eq!(item["kind"], "enhanced-image");
    assert_eq!(item["format"], "png");
    assert_eq!(
        (item["widthPx"].as_u64(), item["heightPx"].as_u64()),
        (Some(8), Some(4))
    );
    assert_eq!(item["sizeBytes"].as_u64(), Some(bytes.len() as u64));
    assert_eq!(
        item["checksum"],
        swr_storage::files::checksum_of(&bytes).as_str()
    );
    let name = item["fileName"].as_str().unwrap();
    assert!(
        name.ends_with("_derived-enhanced-image.png") && !name.contains("original"),
        "{name}"
    );

    // The identifier of the version downloads it, labelled as derived.
    let response = raw_get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{first}/exports/{derived}/download"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["x-export-version"],
        "derived-enhanced-image"
    );
    assert!(
        response.headers()[header::CONTENT_DISPOSITION]
            .to_str()
            .unwrap()
            .contains(name)
    );
    assert_eq!(
        response.headers()["x-checksum-sha256"],
        swr_storage::files::checksum_of(&bytes).as_str()
    );
    assert_eq!(body_of(response).await, bytes);

    // The version of another product, a malformed identifier and an unknown one are refused.
    for (version, status, code) in [
        (
            other.as_str(),
            StatusCode::NOT_FOUND,
            "image.version_not_found",
        ),
        (
            "0000000000000000000000000000000f",
            StatusCode::NOT_FOUND,
            "image.version_not_found",
        ),
        ("display", StatusCode::NOT_FOUND, "image.version_not_found"),
        (
            "original",
            StatusCode::BAD_REQUEST,
            "image.invalid_identifier",
        ),
        (
            "..%2f..%2fx",
            StatusCode::BAD_REQUEST,
            "image.invalid_identifier",
        ),
        (
            "ABCDEF",
            StatusCode::BAD_REQUEST,
            "image.invalid_identifier",
        ),
    ] {
        let (got, body) = get(
            &station.app,
            &format!("{PRODUCTS_PATH}/{first}/exports/{version}/download"),
        )
        .await;
        assert_eq!(
            (got, body["error"]["code"].as_str()),
            (status, Some(code)),
            "{version}"
        );
    }

    // The display rendition is listed once it exists, as a derived version, and downloads as one.
    let (response, _) = when_ready(&station.app, &format!("{PRODUCTS_PATH}/{second}/image")).await;
    assert_eq!(response.headers()["x-image-variant"], "display-rendition");
    let shown = body_of(response).await;
    let (_, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{second}/exports")).await;
    assert_eq!(body["original"]["status"], "incomplete");
    assert_eq!(body["original"]["incomplete"], true);
    let kinds: Vec<&str> = body["derived"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds, ["display-rendition", "enhanced-image"], "{body}");
    let rendition = &body["derived"][0];
    assert_eq!(rendition["id"], "display");
    assert_eq!(rendition["checksum"], Value::Null);
    assert_eq!(
        (
            rendition["widthPx"].as_u64(),
            rendition["heightPx"].as_u64()
        ),
        (Some(64), Some(48))
    );
    let response = raw_get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{second}/exports/display/download"),
        None,
    )
    .await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response.headers()["x-export-version"],
        "derived-display-rendition"
    );
    assert_eq!(
        response.headers()["x-checksum-sha256"],
        swr_storage::files::checksum_of(&shown).as_str()
    );
    assert_eq!(body_of(response).await, shown);
    // The original of the product is still its own file, not the rendition.
    let original = raw_get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{second}/download"),
        None,
    )
    .await;
    assert_eq!(body_of(original).await, GRADIENT);
    station.stop();
}

#[tokio::test]
async fn a_missing_file_gives_the_safe_error_and_nothing_is_regenerated() {
    let station = station();
    station.offer(image("m.png", 0, "goes-19", "C13", "Full Disk", "complete"));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let file = file_of(&station, &id).await;
    std::fs::remove_file(&file).unwrap();
    let (status, body, text) = send(
        &station.app,
        Method::GET,
        &format!("{PRODUCTS_PATH}/{id}/download"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.file_missing");
    assert!(
        body["error"]["message"]
            .as_str()
            .unwrap()
            .contains("Re-index")
    );
    let shown = text.to_lowercase();
    assert!(
        !shown.contains("products/") && !shown.contains('\\'),
        "{text}"
    );
    assert!(!file.exists(), "an original is never recreated");
    let (_, exports) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/exports")).await;
    assert_eq!(exports["original"]["available"], false);
    assert!(!history_kinds(&station, &id).contains(&"exported".to_owned()));
    station.stop();
}

#[tokio::test]
async fn each_download_is_added_to_the_history_with_the_version_and_a_head_is_not() {
    let station = station();
    station.offer(image("h.png", 0, "goes-19", "C13", "Full Disk", "complete"));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let derived = derive(
        &station,
        &id,
        "derived/h1/x.png",
        "enhanced-image",
        &png(2, 2),
    );
    let _ = send(
        &station.app,
        Method::HEAD,
        &format!("{PRODUCTS_PATH}/{id}/download"),
    )
    .await;
    body_of(
        raw_get(
            &station.app,
            &format!("{PRODUCTS_PATH}/{id}/download"),
            None,
        )
        .await,
    )
    .await;
    body_of(
        raw_get(
            &station.app,
            &format!("{PRODUCTS_PATH}/{id}/exports/{derived}/download"),
            None,
        )
        .await,
    )
    .await;
    wait("the history is written", || {
        history_kinds(&station, &id)
            .iter()
            .filter(|kind| *kind == "exported")
            .count()
            >= 2
    });
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        history_kinds(&station, &id)
            .iter()
            .filter(|kind| *kind == "exported")
            .count(),
        2
    );
    let (_, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/history")).await;
    let versions: Vec<&str> = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["type"] == "exported")
        .map(|item| item["detail"]["version"].as_str().unwrap())
        .collect();
    assert_eq!(versions, ["derived-enhanced-image", "original"]);
    station.stop();
}

#[tokio::test]
async fn downloads_above_the_bound_are_refused_and_a_finished_one_frees_its_place() {
    let station = station();
    station.offer(image("l.png", 0, "goes-19", "C13", "Full Disk", "complete"));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let path = format!("{PRODUCTS_PATH}/{id}/download");
    // Responses that are not read hold their place: a slow client holds one chunk, not the file.
    let mut held = Vec::new();
    for _ in 0..4 {
        let response = raw_get(&station.app, &path, None).await;
        assert_eq!(response.status(), StatusCode::OK);
        held.push(response);
    }
    let refused = raw_get(&station.app, &path, None).await;
    assert_eq!(refused.status(), StatusCode::TOO_MANY_REQUESTS);
    assert!(refused.headers().contains_key(header::RETRY_AFTER));
    let error: Value = serde_json::from_slice(&body_of(refused).await).unwrap();
    assert_eq!(error["error"]["code"], "image.too_many_downloads");
    drop(held.pop());
    assert_eq!(
        raw_get(&station.app, &path, None).await.status(),
        StatusCode::OK
    );
    drop(held);
    station.stop();
}

// ---- physical values (task 244) ----------------------------------------------------------------

use std::fmt::Write as _;

/// The image data function of channel 13 of GOES-19 as received (recording of task 200).
const CH13_FUNCTION: &str = include_str!("../../swr-image/tests/data/data-functions/ch13.txt");

/// A real 8-bit image whose pixel at (x, y) is `(x * 7 + y * 13) % 256`, with a data function in
/// its record. Lines 5 to 6 were not received.
fn calibrated(name: &str, function: Option<&str>) -> StoredProduct {
    let pixels: Vec<u8> = (0..11_usize)
        .flat_map(|y| (0..19_usize).map(move |x| u8::try_from((x * 7 + y * 13) % 256).unwrap()))
        .collect();
    let mut product = image(name, 0, "goes-19", "13", "Full Disk", "incomplete");
    product.bytes = swr_image::rendition::encode::png(&pixels, 19, 11).unwrap();
    product.record.push_str(
        "image.columns=19\nimage.lines=11\nimage.fill_value=0\nimage.segments=2\n\
         image.segments_received=1\nimage.missing_lines=5-6\n",
    );
    if let Some(function) = function {
        let escaped = function.replace('\\', "\\\\").replace('\n', "\\x0A");
        let _ = writeln!(product.record, "lrit.data_function={escaped}");
    }
    product
}

/// A text product (not an image).
fn words(name: &str, minute: u64) -> StoredProduct {
    StoredProduct {
        kind: "emwin-text".to_owned(),
        record: "format=swr-product-record/1\nstatus=complete\n".to_owned(),
        bytes: b"WEATHER".to_vec(),
        product_time: None,
        ..image(name, minute, "goes-19", "C13", "Full Disk", "complete")
    }
}

#[tokio::test]
async fn the_metadata_carries_the_calibration_of_an_image_and_null_when_there_is_none() {
    let station = station();
    station.offer(calibrated("a.png", Some(CH13_FUNCTION)));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/metadata")).await;
    assert_eq!(status, StatusCode::OK);
    let c = &body["calibration"];
    assert_eq!(c["quantity"], "brightness_temperature");
    assert_eq!(c["name"], "toa_brightness_temperature");
    assert_eq!(c["unit"], "K");
    assert_eq!(c["bitsPerPixel"], 8);
    assert_eq!(c["direction"], "decreasing");
    assert_eq!(c["fillCount"], 0);
    assert_eq!(c["minValue"], 89.62);
    assert_eq!(c["maxValue"], 340.3495);
    // Task 242: count 255 is 89.62 K, count 0 is 340.35 K.
    let values = c["values"].as_array().unwrap();
    assert_eq!(values.len(), 256);
    assert_eq!(values[255], 89.62);
    assert_eq!(values[0], 340.3495);
    station.stop();
}

#[tokio::test]
async fn an_image_without_a_usable_data_function_has_no_physical_value() {
    let station = station();
    station.offer(calibrated("a.png", None));
    let mut broken = calibrated("b.png", Some("$HALFTONE:=8\n0:=1\n1:=3\n2:=2\n"));
    broken.product_time = broken.product_time.map(|t| t + Duration::from_secs(60));
    station.offer(broken);
    station.offer(words("t.txt", 2));
    wait("indexed", || station.index.status().indexed == 3);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    for item in list["items"].as_array().unwrap() {
        let id = item["id"].as_str().unwrap();
        let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/metadata")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["calibration"], Value::Null, "{item}");
    }
    station.stop();
}

#[tokio::test]
async fn the_pixel_resource_gives_the_transmitted_count_and_says_which_lines_were_not_received() {
    let station = station();
    station.offer(calibrated("a.png", Some(CH13_FUNCTION)));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let pixel = format!("{PRODUCTS_PATH}/{id}/pixel");
    for (x, y) in [(0_u64, 0_u64), (18, 10), (5, 3), (4, 8)] {
        let (status, body) = get(&station.app, &format!("{pixel}?x={x}&y={y}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["id"], id.as_str());
        assert_eq!((body["x"].as_u64(), body["y"].as_u64()), (Some(x), Some(y)));
        assert_eq!(body["count"].as_u64(), Some((x * 7 + y * 13) % 256));
        assert_eq!(body["received"], true);
        // The shape of the answer of a grayscale product has not changed: no colour fields.
        let mut keys: Vec<&str> = body
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["count", "id", "received", "x", "y"]);
    }
    for y in [5, 6] {
        let (_, body) = get(&station.app, &format!("{pixel}?x=1&y={y}")).await;
        assert_eq!(body["received"], false, "line {y}");
    }
    // The order of the parameters does not matter.
    let (status, body) = get(&station.app, &format!("{pixel}?y=3&x=5")).await;
    assert_eq!((status, body["count"].as_u64()), (StatusCode::OK, Some(74)));
    station.stop();
}

#[tokio::test]
async fn the_pixel_resource_validates_its_query_and_refuses_what_it_cannot_read() {
    let station = station();
    station.offer(calibrated("a.png", Some(CH13_FUNCTION)));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let pixel = format!("{PRODUCTS_PATH}/{id}/pixel");
    for query in [
        "",
        "?x=1",
        "?y=1",
        "?x=a&y=1",
        "?x=-1&y=1",
        "?x=1.5&y=1",
        "?x=123456789&y=1",
        "?x=1&x=2&y=1",
        "?x=1&y=1&z=1",
    ] {
        let (status, body) = get(&station.app, &format!("{pixel}{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "image.invalid_query", "{query}");
    }
    // Outside the image: the answer says the size.
    for query in ["?x=19&y=0", "?x=0&y=11", "?x=99999&y=99999"] {
        let (status, body) = get(&station.app, &format!("{pixel}{query}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}");
        assert_eq!(body["error"]["code"], "image.pixel_out_of_range");
        assert!(
            body["error"]["message"]
                .as_str()
                .unwrap()
                .contains("19 x 11")
        );
    }
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/not-an-id/pixel?x=0&y=0"),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "image.invalid_identifier");
    let (status, body) = get(
        &station.app,
        &format!("{PRODUCTS_PATH}/{}/pixel?x=0&y=0", "0".repeat(32)),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "image.product_not_found");
    station.stop();
}

#[tokio::test]
async fn an_original_that_is_not_eight_bits_or_not_an_image_has_no_pixel_readout() {
    let station = station();
    // The header of this image says 16 bits.
    station.offer(image("a.png", 0, "goes-19", "C13", "Full Disk", "complete"));
    station.offer(words("t.txt", 1));
    wait("indexed", || station.index.status().indexed == 2);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let mut seen = Vec::new();
    for item in list["items"].as_array().unwrap() {
        let id = item["id"].as_str().unwrap();
        let (status, body) =
            get(&station.app, &format!("{PRODUCTS_PATH}/{id}/pixel?x=0&y=0")).await;
        seen.push((status, body["error"]["code"].as_str().unwrap().to_owned()));
    }
    seen.sort();
    assert_eq!(
        seen,
        [
            (StatusCode::NOT_FOUND, "image.not_an_image".to_owned()),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                "image.pixel_unavailable".to_owned()
            ),
        ]
    );
    station.stop();
}

// ---- native navigation (task 245) --------------------------------------------------------------

/// The calibrated image of task 244 with a navigation record that puts its pixel (9, 5) at the
/// sub-satellite point of GOES-19 (0°, 75° W), 2 km pixels, or, with `column_offset` far from the
/// image, every pixel off the disk.
fn navigated(name: &str, column_offset: i32) -> StoredProduct {
    let mut product = calibrated(name, Some(CH13_FUNCTION));
    let _ = write!(
        product.record,
        "lrit.navigation.projection=geos(-75.0)\nlrit.navigation.column_scaling=20425338\n\
         lrit.navigation.line_scaling=20425338\nlrit.navigation.column_offset={column_offset}\n\
         lrit.navigation.line_offset=5\nlrit.ancillary=Satellite = G19;sweep_angle_axis = x\n"
    );
    product
}

#[tokio::test]
async fn the_metadata_carries_the_navigation_of_a_georeferenced_image_and_null_otherwise() {
    let station = station();
    station.offer(navigated("a.png", 9));
    let mut plain = calibrated("b.png", Some(CH13_FUNCTION));
    plain.product_time = plain.product_time.map(|t| t + Duration::from_secs(60));
    station.offer(plain);
    station.offer(words("t.txt", 2));
    wait("indexed", || station.index.status().indexed == 3);
    let (_, list) = get(&station.app, PRODUCTS_PATH).await;
    let mut navigated = 0;
    for item in list["items"].as_array().unwrap() {
        let id = item["id"].as_str().unwrap();
        let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/metadata")).await;
        assert_eq!(status, StatusCode::OK);
        let n = &body["navigation"];
        if n.is_null() {
            assert_eq!(n, &Value::Null, "{item}");
        } else {
            navigated += 1;
            assert_eq!(n["projection"], "geos(-75.0)");
            assert_eq!(n["subSatelliteLongitude"], -75.0);
            assert_eq!(n["sweepAxis"], "x");
            assert_eq!(n["source"], "navigation_record");
            assert_eq!(n["semiMajorAxisM"], 6_378_137.0);
            assert_eq!(n["perspectivePointHeightM"], 35_786_023.0);
            let step = n["columnStepRad"].as_f64().unwrap();
            assert!((step - 5.6e-5).abs() < 1e-8, "{step}");
            assert!((n["lineStepRad"].as_f64().unwrap() + step).abs() < 1e-12);
            assert!((n["columnOriginRad"].as_f64().unwrap() + 9.0 * step).abs() < 1e-12);
        }
    }
    assert_eq!(
        navigated, 1,
        "only the image with a navigation record is georeferenced"
    );
    station.stop();
}

#[tokio::test]
async fn the_pixel_of_a_georeferenced_image_says_where_it_is_on_earth() {
    let station = station();
    station.offer(navigated("a.png", 9));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let pixel = format!("{PRODUCTS_PATH}/{id}/pixel");
    let (status, body) = get(&station.app, &format!("{pixel}?x=9&y=5")).await;
    assert_eq!(status, StatusCode::OK);
    // (9 * 7 + 5 * 13) % 256: the count of the pixel is unchanged.
    assert_eq!(body["count"].as_u64(), Some(128));
    let l = &body["location"];
    assert_eq!(l["onDisk"], true);
    assert!(l["latitude"].as_f64().unwrap().abs() < 1e-9, "{l}");
    assert!(
        (l["longitude"].as_f64().unwrap() + 75.0).abs() < 1e-9,
        "{l}"
    );
    assert!(l["sunElevation"].as_f64().unwrap().abs() <= 90.0, "{l}");
    // One column east is 5.6e-5 rad of scan angle: about 2 km, 0.0185° of longitude at nadir.
    let (_, east) = get(&station.app, &format!("{pixel}?x=10&y=5")).await;
    let longitude = east["location"]["longitude"].as_f64().unwrap();
    assert!((longitude + 75.0 - 0.0185).abs() < 0.001, "{longitude}");
    // A line further down is further south.
    let (_, south) = get(&station.app, &format!("{pixel}?x=9&y=6")).await;
    assert!(south["location"]["latitude"].as_f64().unwrap() < 0.0);
    station.stop();
}

#[tokio::test]
async fn a_pixel_off_the_disk_has_no_ground_point_and_a_plain_image_no_location() {
    let station = station();
    station.offer(navigated("a.png", 9 + 3000));
    wait("indexed", || station.index.status().indexed == 1);
    let id = first_id(&station).await;
    let (status, body) = get(&station.app, &format!("{PRODUCTS_PATH}/{id}/pixel?x=0&y=0")).await;
    assert_eq!(status, StatusCode::OK);
    let mut keys: Vec<&str> = body["location"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    keys.sort_unstable();
    assert_eq!(keys, ["onDisk"]);
    assert_eq!(body["location"]["onDisk"], false);
    station.stop();
    // Without navigation the answer has no location at all (checked with its keys by the test of
    // task 244 above).
}

#[tokio::test]
async fn an_image_is_deleted_by_the_operator_with_its_files_and_the_deletion_is_recorded() {
    use swr_storage::retention::{PolicySet, Retention, RetentionOptions};

    let station = station();
    station.fill();
    let root = station.dir.path().to_path_buf();
    let products = root.join("products");
    let cache = root.join("cache");
    let retention = Retention::new(
        station.database.clone(),
        RetentionOptions {
            directories: Arc::new(move |area| {
                if area == swr_storage::Area::Cache {
                    cache.clone()
                } else {
                    products.clone()
                }
            }),
            policies: Arc::new(|| PolicySet::from_storage(&swr_config::Storage::default())),
            busy: Arc::new(|| false),
            removed: station.removed.clone(),
            events: EventBus::new(),
            compactor: None,
        },
    );
    let app = router(
        context()
            .with_images(station.index.clone(), station.database.clone())
            .with_retention(retention),
    );
    let (_, body) = get(&app, PRODUCTS_PATH).await;
    let id = body["items"][0]["id"].as_str().unwrap().to_owned();
    let path = format!("/api/v1/products/{id}");

    let (status, _, _) = send(&app, Method::DELETE, &path).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = get(&app, &path).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (_, body) = get(&app, PRODUCTS_PATH).await;
    assert_eq!(body["total"], 3);
    // The history says who: a manual run of the manual-deletion policy.
    let runs = swr_storage::retention::runs_blocking(&station.database, 10).unwrap();
    assert!(
        runs.iter()
            .any(|run| run.policy_id == "manual-deletion" && run.files_removed >= 1)
    );
    // Deleting it again, and an identifier that is not valid.
    let (status, body, _) = send(&app, Method::DELETE, &path).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{body}");
    let (status, _, _) = send(&app, Method::DELETE, "/api/v1/products/not-valid!").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // Without the retention service the resource is not implemented.
    let bare = router(context().with_images(station.index.clone(), station.database.clone()));
    let other = body_id(&get(&bare, PRODUCTS_PATH).await.1);
    let (status, _, _) = send(&bare, Method::DELETE, &format!("/api/v1/products/{other}")).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    station.stop();
}

fn body_id(body: &Value) -> String {
    body["items"][0]["id"].as_str().unwrap().to_owned()
}

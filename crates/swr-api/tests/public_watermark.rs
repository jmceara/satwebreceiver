// SPDX-License-Identifier: GPL-3.0-or-later

//! The guarantee of the public gallery under a watermark (task 397, ADR-043): with the scope on, no
//! public route returns a byte of an unmarked image or animation, however the cache is, whatever the
//! thread that makes the marked files is doing, and whichever route is asked. A table of the routes
//! fails when a public route is added without being in it.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, PUBLIC_GALLERY_LATEST_PATH,
    PUBLIC_GALLERY_PATH, PUBLIC_GALLERY_PRODUCTS_PATH, PUBLIC_GALLERY_SEARCH_PATH, RateLimits,
    SystemStatus, router,
};
use swr_config::{ConfigManager, PublicGallery, Real, Settings, Watermark, WatermarkScope};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image::watermark::{Mark, MarkingState};
use swr_image::{ImageIndex, RenditionSettings, WorkerOptions};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::index::{self, IndexedProduct};
use swr_storage::{ProductStore, StoreOptions, StoredProduct, cache};
use tower::ServiceExt;

const GRADIENT: &[u8] = include_bytes!("../../../tests/data/api/gradient-64x48-16bit.png");
const FALSE_COLOUR: &str = "false-colour-fc";

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

fn context(manager: &Arc<ConfigManager>) -> ApiContext {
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
    .with_rate_limits(RateLimits::disabled())
    .with_config(ConfigServices::new(Arc::clone(manager), None))
}

/// The settings: the gallery on with the false colour and channel 13, and the watermark of `scope`
/// with the text `text` at full opacity.
fn settings(scope: WatermarkScope, text: &str) -> Settings {
    let mut settings = Settings::default();
    settings.images.public_gallery = PublicGallery {
        enabled: true,
        title: "Sky".to_owned(),
        products: vec![
            "channel:C13".to_owned(),
            format!("rule:{FALSE_COLOUR}"),
            format!("animation:{FALSE_COLOUR}"),
        ],
        max_age_days: 7,
        show_station_location: false,
    };
    settings.images.watermark = Watermark {
        scope,
        ..Watermark::default()
    };
    text.clone_into(&mut settings.images.watermark.text.content);
    settings.images.watermark.text.opacity = Real(1.0);
    settings.images.watermark.placement.x = Real(0.5);
    settings.images.watermark.placement.y = Real(0.5);
    settings.images.watermark.placement.width = Real(0.8);
    settings.images.watermark.placement.height = Real(0.5);
    settings
}

fn manager(settings: Settings) -> Arc<ConfigManager> {
    Arc::new(ConfigManager::new(settings, EventBus::new()))
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(240);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn image(name: &str, minutes_ago: u64, channel: &str) -> StoredProduct {
    let time = SystemTime::now() - Duration::from_secs(minutes_ago * 60);
    let stamp = swr_storage::layout::utc_timestamp(time);
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes: GRADIENT.to_vec(),
        record: format!(
            "format=swr-product-record/1\nstatus=complete\nimage.channel={channel}\n\
             image.region=Full Disk\nimage.time_utc={stamp}\nimage.format=png\n"
        ),
        received: time + Duration::from_secs(5),
        product_time: Some(time),
        reception: Some("reception-1".to_owned()),
    }
}

struct Station {
    dir: tempfile::TempDir,
    threads: ThreadManager,
    store: ProductStore,
    index: ImageIndex,
    database: Database,
    /// `fc` (false colour), `c13` and `other` (both channel 13) and `animation` (a GIF animation of
    /// the rule): the four published products.
    ids: std::collections::HashMap<&'static str, String>,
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
    let cache_directory = dir.path().join("cache");
    let index = ImageIndex::start(
        database.clone(),
        Arc::new(move |area| {
            if area == swr_storage::Area::Cache {
                cache_directory.clone()
            } else {
                root.clone()
            }
        }),
        &store.stored_events(),
        &EventBus::new(),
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
    let mut station = Station {
        dir,
        threads,
        store,
        index,
        database,
        ids: std::collections::HashMap::new(),
    };
    station.fill();
    station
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

    fn fill(&mut self) {
        self.offer(image("fc.png", 5, "C13"));
        self.offer(image("c13.png", 10, "C13"));
        self.offer(image("other.png", 20, "C13"));
        self.offer(image("anim.png", 30, "C07"));
        wait("indexed", || self.index.status().indexed == 4);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let page = runtime
            .block_on(index::list(
                &self.database,
                &index::IndexQuery {
                    limit: 10,
                    ..index::IndexQuery::default()
                },
            ))
            .unwrap();
        // Newest first: fc, c13, other, anim.
        for (name, product) in ["fc", "c13", "other", "animation"]
            .into_iter()
            .zip(&page.items)
        {
            self.ids.insert(name, product.entry.id.clone());
            if name == "fc" {
                let mut entry = product.entry.clone();
                entry.rule = Some(FALSE_COLOUR.to_owned());
                "enhanced".clone_into(&mut entry.product_type);
                index::upsert_blocking(&self.database, &entry).unwrap();
            }
        }
        // The fourth image becomes the animation of the rule (its file stays the test image: what is
        // checked is the gate; the marked copy of a real animation is tested in swr-image).
        let mut entry = page.items[3].entry.clone();
        entry.rule = Some(FALSE_COLOUR.to_owned());
        swr_image::animation::KIND.clone_into(&mut entry.product_type);
        entry.format = Some("gif".to_owned());
        index::upsert_blocking(&self.database, &entry).unwrap();
        self.ids.insert("animation", entry.id.clone());
    }

    fn id(&self, name: &str) -> &str {
        &self.ids[name]
    }

    fn cache(&self) -> PathBuf {
        self.dir.path().join("cache")
    }

    fn product(&self, name: &str) -> IndexedProduct {
        index::get_blocking(&self.database, self.id(name))
            .unwrap()
            .unwrap()
    }

    /// The mark the routes use for `settings`.
    fn mark(&self, settings: &Settings) -> Arc<Mark> {
        self.index
            .mark_for(&settings.images.watermark, "", &PathBuf::new())
            .unwrap()
    }

    /// Makes the marked file of `name` as the thread would.
    fn make(&self, name: &str, settings: &Settings) {
        let mark = self.mark(settings);
        self.index
            .mark_product(&self.product(name), &mark, 85)
            .unwrap();
    }

    /// The marked file of the animation: the bytes are stand-ins, the routes do not decode a GIF.
    fn make_animation(&self, settings: &Settings, bytes: &[u8]) {
        let mark = self.mark(settings);
        let path =
            cache::marked_path(&self.cache(), self.id("animation"), mark.hash(), "gif").unwrap();
        cache::write(&path, bytes).unwrap();
    }

    fn app(&self, manager: &Arc<ConfigManager>) -> Router {
        router(context(manager).with_images(self.index.clone(), self.database.clone()))
    }

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

struct Answer {
    status: StatusCode,
    body: Vec<u8>,
    headers: HeaderMap,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    /// Whether the body starts as a picture or an animation.
    fn has_pixels(&self) -> bool {
        self.body.starts_with(&[0x89, b'P', b'N', b'G'])
            || self.body.starts_with(&[0xFF, 0xD8])
            || self.body.starts_with(b"GIF8")
            || self.body.starts_with(b"RIFF")
    }
}

async fn fetch(app: &Router, method: Method, path: &str, body: Option<&Value>) -> Answer {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .header(header::ORIGIN, "http://localhost:8787");
    let body = match body {
        Some(value) => {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(value).unwrap())
        }
        None => Body::empty(),
    };
    let response = app
        .clone()
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), 1 << 24)
        .await
        .unwrap()
        .to_vec();
    Answer {
        status,
        body,
        headers,
    }
}

async fn get(app: &Router, path: &str) -> Answer {
    fetch(app, Method::GET, path, None).await
}

/// `path` once its rendition is made.
async fn ready(app: &Router, path: &str) -> Answer {
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let answer = get(app, path).await;
        if answer.status != StatusCode::SERVICE_UNAVAILABLE {
            return answer;
        }
        assert!(Instant::now() < deadline, "{path} never came");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Removes the cache. A worker of the station may be writing in it, and the removal of a folder
/// that gains a file meanwhile fails: it is tried again until it holds.
fn remove_cache(cache: &std::path::Path) {
    let deadline = Instant::now() + Duration::from_secs(240);
    while let Err(error) = std::fs::remove_dir_all(cache) {
        assert!(Instant::now() < deadline, "the cache stays: {error}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn run(test: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

fn public(id: &str, tail: &str) -> String {
    format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}{tail}")
}

fn private(id: &str, tail: &str) -> String {
    format!("/api/v1/products/{id}{tail}")
}

/// The routes of a public product that return picture data, with the private route that returns the
/// picture of the original: the public answer under a watermark must differ from it.
const PIXEL_ROUTES: [(&str, &str); 6] = [
    ("/thumbnail", "/thumbnail"),
    ("/preview", "/preview"),
    ("/image", "/image"),
    ("/tiles/0/0/0", "/tiles/0/0/0"),
    ("/download", "/image"),
    ("/tiles", "/tiles"),
];

/// The public routes that carry no picture, by what they show of a product.
const DATA_ROUTES: [&str; 5] = [
    "",
    "/overlay?layers=borders,grid",
    "/pixel?x=0&y=0",
    "/values",
    "/animation",
];

fn ids_of(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn an_unmarked_product_is_nowhere_and_no_route_returns_a_picture() {
    let station = station();
    run(async {
        let manager = manager(settings(WatermarkScope::PublicGallery, "WM"));
        let app = station.app(&manager);
        for name in ["fc", "c13", "other"] {
            let id = station.id(name);
            for (tail, _) in PIXEL_ROUTES {
                let answer = get(&app, &public(id, tail)).await;
                assert_eq!(answer.status, StatusCode::NOT_FOUND, "{name} {tail}");
                assert_eq!(answer.json()["error"]["code"], "public.not_found");
                assert!(!answer.has_pixels(), "{name} {tail}");
            }
            for tail in DATA_ROUTES {
                let answer = get(&app, &public(id, tail)).await;
                assert_eq!(answer.status, StatusCode::NOT_FOUND, "{name} {tail}");
            }
        }
        let animation = station.id("animation");
        for tail in ["", "/animation", "/download", "/thumbnail", "/preview"] {
            let answer = get(&app, &public(animation, tail)).await;
            assert_eq!(answer.status, StatusCode::NOT_FOUND, "animation {tail}");
            assert!(!answer.has_pixels());
        }
        // The listings leave them out and say so with a count of zero.
        let list = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await;
        assert_eq!(list.status, StatusCode::OK);
        assert_eq!(list.json()["total"], 0);
        assert!(ids_of(&list.json()).is_empty());
        let latest = get(&app, PUBLIC_GALLERY_LATEST_PATH).await;
        assert!(ids_of(&latest.json()).is_empty());
        let search = fetch(
            &app,
            Method::POST,
            PUBLIC_GALLERY_SEARCH_PATH,
            Some(&json!({})),
        )
        .await;
        assert_eq!(
            search.status,
            StatusCode::OK,
            "{}",
            String::from_utf8_lossy(&search.body)
        );
        assert_eq!(search.json()["total"], 0);
        assert!(ids_of(&search.json()).is_empty());
        // The description names no product and returns no picture.
        let description = get(&app, PUBLIC_GALLERY_PATH).await;
        assert_eq!(description.status, StatusCode::OK);
        assert!(!description.has_pixels());
    });
    station.stop();
}

#[test]
fn a_marked_product_is_served_marked_on_every_picture_route_and_the_others_stay_hidden() {
    let station = station();
    let on = settings(WatermarkScope::PublicGallery, "WM");
    station.make("fc", &on);
    station.make("c13", &on);
    run(async {
        let app = station.app(&manager(on.clone()));
        let off_app = station.app(&manager(settings(WatermarkScope::Off, "WM")));
        for name in ["fc", "c13"] {
            let id = station.id(name);
            for (tail, original) in PIXEL_ROUTES {
                let served = ready(&app, &public(id, tail)).await;
                assert_eq!(served.status, StatusCode::OK, "{name} {tail}");
                assert!(served.has_pixels() || tail == "/tiles", "{name} {tail}");
                // The same route with the scope off is the original's rendition: the marked answer is not.
                let plain = ready(&off_app, &public(id, tail)).await;
                assert_eq!(plain.status, StatusCode::OK, "{name} {tail} (scope off)");
                let own = ready(&off_app, &private(id, original)).await;
                assert_eq!(own.status, StatusCode::OK, "{name} {original} private");
                assert_eq!(
                    plain.body, own.body,
                    "scope off: the original, as before ({tail})"
                );
                if tail != "/tiles" {
                    assert_ne!(served.body, own.body, "{name} {tail} carries the mark");
                }
                // Asked again: the same, from the cache.
                let again = ready(&app, &public(id, tail)).await;
                assert_eq!(again.body, served.body, "{name} {tail} again");
            }
            assert_eq!(
                get(&app, &public(id, "")).await.status,
                StatusCode::OK,
                "{name}"
            );
            for tail in DATA_ROUTES.iter().take(4) {
                let answer = get(&app, &public(id, tail)).await;
                assert_ne!(
                    answer.json()["error"]["code"],
                    "public.not_found",
                    "{name} {tail}: it is published"
                );
            }
        }
        // The product without a marked file is nowhere, though it is selected.
        let other = station.id("other");
        for (tail, _) in PIXEL_ROUTES {
            let answer = get(&app, &public(other, tail)).await;
            assert_eq!(answer.status, StatusCode::NOT_FOUND, "other {tail}");
            assert!(!answer.has_pixels());
        }
        let list = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await.json();
        assert_eq!(list["total"], 2);
        let mut listed = ids_of(&list);
        listed.sort();
        let mut expected = vec![station.id("fc").to_owned(), station.id("c13").to_owned()];
        expected.sort();
        assert_eq!(listed, expected);
        let search = fetch(
            &app,
            Method::POST,
            PUBLIC_GALLERY_SEARCH_PATH,
            Some(&json!({})),
        )
        .await;
        assert_eq!(search.json()["total"], 2);
        let latest = get(&app, PUBLIC_GALLERY_LATEST_PATH).await.json();
        assert!(!ids_of(&latest).contains(&other.to_owned()));
        // Paging counts what a visitor sees.
        let page = get(&app, &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}?limit=1"))
            .await
            .json();
        assert_eq!(page["total"], 2);
        assert_eq!(ids_of(&page).len(), 1);
        assert_eq!(page["nextCursor"], "o1");
        let second = get(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}?limit=1&cursor=o1"),
        )
        .await
        .json();
        assert_eq!(ids_of(&second).len(), 1);
        assert!(second["nextCursor"].is_null());
    });
    station.stop();
}

#[test]
fn deleting_the_cache_empties_the_gallery_and_never_serves_the_original() {
    let station = station();
    let on = settings(WatermarkScope::PublicGallery, "WM");
    station.make("fc", &on);
    run(async {
        let app = station.app(&manager(on.clone()));
        let id = station.id("fc");
        let before = ready(&app, &public(id, "/image")).await;
        assert_eq!(before.status, StatusCode::OK);
        remove_cache(&station.cache());
        for (tail, _) in PIXEL_ROUTES {
            let answer = get(&app, &public(id, tail)).await;
            assert_eq!(
                answer.status,
                StatusCode::NOT_FOUND,
                "{tail} after the cache is gone"
            );
            assert!(!answer.has_pixels());
        }
        let list = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await.json();
        assert!(
            ids_of(&list).is_empty(),
            "the listing stops showing it: {list}"
        );
    });
    station.stop();
}

#[test]
fn a_changed_mark_serves_neither_the_old_file_nor_the_original_until_the_new_one_exists() {
    let station = station();
    let one = settings(WatermarkScope::PublicGallery, "ONE");
    let two = settings(WatermarkScope::PublicGallery, "TWO");
    station.make("fc", &one);
    run(async {
        let id = station.id("fc");
        let app_one = station.app(&manager(one.clone()));
        let first = ready(&app_one, &public(id, "/image")).await;
        assert_eq!(first.status, StatusCode::OK);
        let thumbnail_one = ready(&app_one, &public(id, "/thumbnail")).await;
        assert_eq!(thumbnail_one.status, StatusCode::OK);

        // The administrator saves another mark: nothing is served for the product until it exists.
        let app_two = station.app(&manager(two.clone()));
        for (tail, _) in PIXEL_ROUTES {
            let answer = get(&app_two, &public(id, tail)).await;
            assert_eq!(
                answer.status,
                StatusCode::NOT_FOUND,
                "{tail} before the new file"
            );
            assert!(!answer.has_pixels());
        }
        assert!(ids_of(&get(&app_two, PUBLIC_GALLERY_PRODUCTS_PATH).await.json()).is_empty());

        station.make("fc", &two);
        let second = ready(&app_two, &public(id, "/image")).await;
        assert_eq!(second.status, StatusCode::OK);
        assert_ne!(second.body, first.body, "the new look");
        // The renditions are made again from the new marked file.
        let thumbnail_two = ready(&app_two, &public(id, "/thumbnail")).await;
        assert_eq!(thumbnail_two.status, StatusCode::OK);
        assert_ne!(thumbnail_two.body, thumbnail_one.body);
        // The old look is not served any more, not even by the old settings.
        let stale = get(&app_one, &public(id, "/image")).await;
        assert_eq!(stale.status, StatusCode::NOT_FOUND);
    });
    station.stop();
}

#[test]
fn nothing_unmarked_is_served_while_the_thread_makes_the_files() {
    let station = station();
    let on = settings(WatermarkScope::PublicGallery, "WM");
    let configuration = manager(on.clone());
    // The real source: the thread walks the window at its pace (30 a minute).
    station.index.set_marking_source(swr_api::marking_source(
        Arc::clone(&configuration),
        PathBuf::new(),
    ));
    run(async {
        let app = station.app(&configuration);
        let off = station.app(&manager(settings(WatermarkScope::Off, "WM")));
        let mut originals = Vec::new();
        for name in ["fc", "c13", "other"] {
            originals.push((
                name,
                ready(&off, &private(station.id(name), "/image")).await.body,
            ));
        }
        let mut served = [false; 3];
        let deadline = Instant::now() + Duration::from_secs(240);
        while !served.iter().all(|done| *done) {
            assert!(
                Instant::now() < deadline,
                "the thread did not mark every product"
            );
            for (n, (name, original)) in originals.iter().enumerate() {
                let answer = get(&app, &public(station.id(name), "/image")).await;
                match answer.status {
                    StatusCode::OK => {
                        assert_ne!(
                            &answer.body, original,
                            "{name}: an unmarked picture was served"
                        );
                        served[n] = true;
                    }
                    StatusCode::NOT_FOUND | StatusCode::SERVICE_UNAVAILABLE => {
                        assert!(!answer.has_pixels(), "{name}: pixels in a refusal");
                    }
                    other => panic!("{name}: {other}"),
                }
            }
            for tail in ["/thumbnail", "/preview", "/download"] {
                let answer = get(&app, &public(station.id("fc"), tail)).await;
                if answer.status == StatusCode::OK {
                    let plain = ready(&off, &public(station.id("fc"), tail)).await;
                    assert_ne!(answer.body, plain.body, "{tail}");
                }
            }
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
        // The animation of the test is not a GIF: it cannot be marked, and is counted so.
        let mut status = station.index.marking_status();
        let deadline = Instant::now() + Duration::from_secs(240);
        while status.state != MarkingState::Idle {
            assert!(Instant::now() < deadline, "{status:?}");
            tokio::time::sleep(Duration::from_millis(50)).await;
            status = station.index.marking_status();
        }
        assert_eq!(status.unmarkable, 1, "{status:?}");
        assert_eq!(status.ready, 3, "{status:?}");
        assert_eq!(status.out_of_date, 0, "{status:?}");
        assert_eq!(status.state, MarkingState::Idle);
        let list = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await.json();
        assert_eq!(list["total"], 3);
    });
    station.stop();
}

#[test]
fn an_animation_is_served_only_as_its_marked_copy() {
    let station = station();
    let on = settings(WatermarkScope::PublicGallery, "WM");
    run(async {
        let app = station.app(&manager(on.clone()));
        let id = station.id("animation");
        // Marked first frame of the card exists for a GIF in its own marked file only.
        station.make_animation(&on, b"GIF89a-marked-copy");
        let animation = get(&app, &public(id, "/animation")).await;
        assert_eq!(animation.status, StatusCode::OK);
        assert_eq!(animation.body, b"GIF89a-marked-copy");
        assert_eq!(animation.headers[header::CONTENT_TYPE], "image/gif");
        let download = get(&app, &public(id, "/download")).await;
        assert_eq!(download.body, b"GIF89a-marked-copy");
        assert!(
            download.headers[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .starts_with("attachment")
        );
        let detail = get(&app, &public(id, "")).await.json();
        assert_eq!(detail["kind"], "animation");
        assert_eq!(
            detail["sizeBytes"], 18,
            "the size of the file that is served"
        );
        // Scope off: the animation route reads the stored file (here there is none: not found,
        // never the marked copy).
        let off = station.app(&manager(settings(WatermarkScope::Off, "WM")));
        let plain = get(&off, &public(id, "/animation")).await;
        assert_ne!(plain.body, b"GIF89a-marked-copy");
    });
    station.stop();
}

#[test]
fn the_scope_exports_marks_downloads_and_leaves_the_public_gallery_alone() {
    let station = station();
    let exports = settings(WatermarkScope::Exports, "WM");
    run(async {
        let app = station.app(&manager(exports.clone()));
        let off = station.app(&manager(settings(WatermarkScope::Off, "WM")));
        let id = station.id("c13");
        let original = get(&off, &private(id, "/download")).await;
        assert_eq!(original.status, StatusCode::OK);
        assert_eq!(original.body, GRADIENT, "scope off: the stored file");
        // The download is the marked copy, made when asked.
        let marked = get(&app, &private(id, "/download")).await;
        assert_eq!(marked.status, StatusCode::OK);
        assert!(marked.has_pixels());
        assert_ne!(marked.body, original.body);
        // Asked again, the same file (idempotent).
        assert_eq!(get(&app, &private(id, "/download")).await.body, marked.body);
        // The display version too.
        let version = get(&app, &private(id, "/exports/display/download")).await;
        assert_ne!(version.status, StatusCode::INTERNAL_SERVER_ERROR);
        // The public gallery is not covered: it serves what it served before, nothing hidden.
        let public_image = ready(&app, &public(id, "/image")).await;
        let own = ready(&off, &private(id, "/image")).await;
        assert_eq!(public_image.body, own.body);
        // The viewer of a signed-in user shows the original.
        let viewer = ready(&app, &private(id, "/image")).await;
        assert_eq!(viewer.body, own.body);
    });
    station.stop();
}

#[test]
fn no_path_reaches_a_stored_or_marked_file_directly() {
    let station = station();
    let on = settings(WatermarkScope::PublicGallery, "WM");
    station.make("fc", &on);
    let mark = station.mark(&on);
    let view = swr_image::watermark::view_id(station.id("fc"), mark.hash());
    run(async {
        let app = station.app(&manager(on.clone()));
        let id = station.id("fc");
        let marked_name = format!("marked-{}.png", mark.hash());
        let paths = [
            // The identifier is the only parameter: nothing else names a file.
            public("..%2F..%2Fproducts", "/image"),
            public("%2e%2e/%2e%2e/cache", "/image"),
            public(&format!("{id}%2F..%2F{id}"), "/image"),
            public(&marked_name, ""),
            public(&marked_name, "/image"),
            public(&view, "/image"),
            public(&view, "/thumbnail"),
            private(&view, "/image"),
            private(&view, "/thumbnail"),
            private(&view, "/download"),
            format!("/cache/renditions/{}/{id}/{marked_name}", &id[..2]),
            format!("/api/v1/public/gallery/files/{id}/{marked_name}"),
            format!("/data/cache/renditions/{}/{id}/{marked_name}", &id[..2]),
        ];
        for path in paths {
            let answer = get(&app, &path).await;
            assert!(
                answer.status == StatusCode::NOT_FOUND || answer.status == StatusCode::BAD_REQUEST,
                "{path}: {}",
                answer.status
            );
            assert!(!answer.has_pixels(), "{path}");
        }
        // The view of another mark is not a name for the marked file either.
        let other = swr_image::watermark::view_id(station.id("c13"), mark.hash());
        assert_eq!(
            get(&app, &public(&other, "/image")).await.status,
            StatusCode::NOT_FOUND
        );
    });
    station.stop();
}

/// The routes the public gallery has, read from its sources, are all in the tables above: a route
/// added without a rule for its pixels fails here.
#[test]
fn every_public_route_is_in_the_table() {
    let sources = [
        include_str!("../src/public_gallery.rs"),
        include_str!("../src/public_gallery/search.rs"),
    ];
    let mut found = Vec::new();
    for source in sources {
        for line in source.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("pub const PUBLIC_GALLERY_")
                && let Some((_, path)) = rest.split_once("&str = \"")
                && path.starts_with('/')
            {
                found.push(path.trim_end_matches("\";").to_owned());
            }
        }
    }
    found.sort();
    let base = "/api/v1/public/gallery";
    let mut known: Vec<String> = [
        base.to_owned(),
        format!("{base}/latest"),
        format!("{base}/products"),
        format!("{base}/search"),
        format!("{base}/products/{{id}}"),
        format!("{base}/products/{{id}}/overlay"),
        format!("{base}/products/{{id}}/pixel"),
        format!("{base}/products/{{id}}/values"),
        format!("{base}/products/{{id}}/animation"),
    ]
    .into();
    for (tail, _) in PIXEL_ROUTES {
        // The tile route has parameters in its path; the manifest is `/tiles`.
        let tail = if tail == "/tiles/0/0/0" {
            "/tiles/{z}/{x}/{y}"
        } else {
            tail
        };
        known.push(format!("{base}/products/{{id}}{tail}"));
    }
    known.sort();
    known.dedup();
    assert_eq!(
        found, known,
        "a public route was added or removed: give it a rule for its pixels in the table of this test"
    );
}

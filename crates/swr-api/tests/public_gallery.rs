// SPDX-License-Identifier: GPL-3.0-or-later

//! The public gallery (task 274, ADR-036): anonymous visitors reach only the products the
//! administrator selected, every route answers `404` while the gallery is off, the setting applies
//! at once, a session is never needed even while authentication is active, and the rate limiter
//! still applies.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ClassLimit, ConfigServices,
    PUBLIC_GALLERY_LATEST_PATH, PUBLIC_GALLERY_PATH, PUBLIC_GALLERY_PRODUCTS_PATH, RateLimits,
    SystemStatus, router,
};
use swr_auth::{Authenticator, HashParams, Password, Role};
use swr_config::{ConfigManager, PublicGallery, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image::{ImageIndex, RenditionSettings, WorkerOptions};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::index;
use swr_storage::{ProductStore, StoreOptions, StoredProduct};
use tower::ServiceExt;

const GRADIENT: &[u8] = include_bytes!("../../../tests/data/api/gradient-64x48-16bit.png");
const FALSE_COLOUR: &str = "false-colour-fc";

const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};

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

fn gallery(enabled: bool, products: &[&str]) -> Settings {
    let mut settings = Settings::default();
    settings.images.public_gallery = PublicGallery {
        enabled,
        title: "Sky over the station".to_owned(),
        products: products.iter().map(|p| (*p).to_owned()).collect(),
        max_age_days: 7,
        show_station_location: false,
    };
    settings
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// A received image `minutes_ago` minutes old, as the HRIT plugin stores it.
fn image(name: &str, minutes_ago: u64, channel: &str, region: &str, status: &str) -> StoredProduct {
    let time = SystemTime::now() - Duration::from_secs(minutes_ago * 60);
    let stamp = swr_storage::layout::utc_timestamp(time);
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some("goes-19".to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes: GRADIENT.to_vec(),
        record: format!(
            "format=swr-product-record/1\nstatus={status}\nimage.channel={channel}\n\
             image.region={region}\nimage.time_utc={stamp}\nimage.format=png\n"
        ),
        received: time + Duration::from_secs(5),
        product_time: Some(time),
        reception: Some("reception-1".to_owned()),
    }
}

struct Station {
    _dir: tempfile::TempDir,
    threads: ThreadManager,
    store: ProductStore,
    index: ImageIndex,
    database: Database,
    /// Identifiers by name: `fc` (false colour, 5 min), `c13` (channel 13, 10 min), `old`
    /// (false colour, 30 days), `growing` (false colour still being received).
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
        _dir: dir,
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

    /// Four images; three of them then become products of the false colour rule, as the
    /// automatic enhanced products would make them.
    fn fill(&mut self) {
        self.offer(image("fc.png", 5, "C13", "Full Disk", "complete"));
        self.offer(image("c13.png", 10, "C13", "Full Disk", "complete"));
        self.offer(image(
            "old.png",
            30 * 24 * 60,
            "C13",
            "Full Disk",
            "complete",
        ));
        self.offer(image("growing.png", 1, "C13", "Full Disk", "in_progress"));
        wait("indexed", || self.index.status().indexed == 4);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let query = index::IndexQuery {
            limit: 10,
            ..index::IndexQuery::default()
        };
        let page = runtime
            .block_on(index::list(&self.database, &query))
            .unwrap();
        // Newest first: growing, fc, c13, old.
        let names = ["growing", "fc", "c13", "old"];
        for (name, product) in names.into_iter().zip(&page.items) {
            self.ids.insert(name, product.entry.id.clone());
            if name != "c13" {
                let mut entry = product.entry.clone();
                entry.rule = Some(FALSE_COLOUR.to_owned());
                "enhanced".clone_into(&mut entry.product_type);
                index::upsert_blocking(&self.database, &entry).unwrap();
            }
        }
    }

    fn id(&self, name: &str) -> &str {
        &self.ids[name]
    }

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }

    fn app(&self, manager: &Arc<ConfigManager>) -> Router {
        router(context(manager).with_images(self.index.clone(), self.database.clone()))
    }
}

async fn get(app: &Router, path: &str) -> (StatusCode, Value, axum::http::HeaderMap) {
    let request = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        headers,
    )
}

/// `path` once its rendition is made.
async fn when_ready(app: &Router, path: &str) -> (StatusCode, Value, axum::http::HeaderMap) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let answer = get(app, path).await;
        if answer.0 != StatusCode::SERVICE_UNAVAILABLE {
            return answer;
        }
        assert!(Instant::now() < deadline, "{path} never came");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Runs the requests of a test on a runtime of its own; the station is made and stopped outside it.
fn run(test: impl std::future::Future<Output = ()>) {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(test);
}

/// Every public route, for the product `id`.
fn every_route(id: &str) -> Vec<String> {
    vec![
        PUBLIC_GALLERY_PATH.to_owned(),
        PUBLIC_GALLERY_LATEST_PATH.to_owned(),
        PUBLIC_GALLERY_PRODUCTS_PATH.to_owned(),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/thumbnail"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/preview"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/image"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/tiles"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/tiles/0/0/0"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/overlay?layers=borders,grid"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/pixel?x=0&y=0"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/values"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/download"),
        format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/animation"),
    ]
}

fn ids(body: &Value) -> Vec<String> {
    body["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["id"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_disabled_gallery_answers_not_found_on_every_public_route() {
    let station = station();
    run(async {
        // Off, even with the false colour selected.
        let manager = Arc::new(ConfigManager::new(
            gallery(false, &["rule:false-colour-fc"]),
            EventBus::new(),
        ));
        let app = station.app(&manager);
        for path in every_route(station.id("fc")) {
            let (status, body, _) = get(&app, &path).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{path}");
            assert_eq!(body["error"]["code"], "public.not_found", "{path}");
        }
    });
    station.stop();
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "one tour of every route of the gallery"
)]
fn a_visitor_sees_and_zooms_only_the_published_false_colour_images() {
    let station = station();
    run(async {
        let manager = Arc::new(ConfigManager::new(
            gallery(true, &["rule:false-colour-fc"]),
            EventBus::new(),
        ));
        let app = station.app(&manager);

        // The description: the title, the window and the selected product with its rule name.
        let (status, body, headers) = get(&app, PUBLIC_GALLERY_PATH).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["title"], "Sky over the station");
        assert_eq!(body["maxAgeDays"], 7);
        assert_eq!(body["products"][0]["selector"], "rule:false-colour-fc");
        assert_eq!(body["products"][0]["kind"], "rule");
        assert!(
            body["station"].is_null(),
            "the position is hidden unless allowed"
        );
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");

        // The list: only the recent, finished false colour image; never the channel image, the one
        // outside the window or the one still being received.
        let (status, body, _) = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ids(&body), [station.id("fc")]);
        assert_eq!(body["total"], 1);
        let item = &body["items"][0];
        assert_eq!(item["product"], "rule:false-colour-fc");
        for private in [
            "reception",
            "plugin",
            "checksum",
            "path",
            "sizeBytes",
            "indexedAt",
        ] {
            assert!(item.get(private).is_none(), "{private} is not public");
        }
        let (_, latest, _) = get(&app, PUBLIC_GALLERY_LATEST_PATH).await;
        assert_eq!(ids(&latest), [station.id("fc")]);
        // A visitor cannot widen the window, nor ask for a product that is not published.
        let (_, body, _) = get(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}?from=2000-01-01T00:00:00Z"),
        )
        .await;
        assert_eq!(ids(&body), [station.id("fc")]);
        let (status, body, _) = get(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}?product=channel:C13"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert!(
            ids(&body).is_empty(),
            "an unpublished selector never means everything"
        );
        let (status, _, _) =
            get(&app, &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}?reception=x")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // The published image: detail, zoom tiles and download, shareable for five minutes.
        let fc = station.id("fc").to_owned();
        let (status, detail, _) = get(&app, &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}")).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(detail["rule"], FALSE_COLOUR);
        let (status, manifest, headers) =
            when_ready(&app, &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}/tiles")).await;
        assert_eq!(status, StatusCode::OK, "{manifest}");
        assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=300");
        let (status, _, headers) = when_ready(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}/tiles/0/0/0"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_TYPE], "image/jpeg");
        assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=300");
        let (status, _, headers) = when_ready(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}/download"),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
        assert!(
            disposition.starts_with("attachment; filename=\"goes-19_Full-Disk_false-colour-fc_"),
            "{disposition}"
        );

        // The map layers and the value under the pointer: the private answers of a published image,
        // with nothing about the station and no source product.
        let (status, overlay, headers) = get(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}/overlay?layers=borders,grid"),
        )
        .await;
        assert_eq!(status, StatusCode::OK, "{overlay}");
        assert_eq!(overlay["id"], fc.as_str());
        assert_eq!(
            overlay["georeferenced"], false,
            "a plain PNG has no navigation"
        );
        for private in ["station", "navigationFrom", "source", "reception"] {
            assert!(overlay.get(private).is_none(), "{private} is not public");
        }
        assert_eq!(headers[header::CACHE_CONTROL], "no-store");
        let (status, pixel, _) = get(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}/pixel?x=0&y=0"),
        )
        .await;
        // The private answer: a value, or its own refusal for a file whose pixels cannot be read;
        // never the gallery's `404`.
        assert!(
            status == StatusCode::OK
                || (status == StatusCode::UNPROCESSABLE_ENTITY
                    && pixel["error"]["code"] == "image.pixel_unavailable"),
            "{status} {pixel}"
        );
        assert!(pixel.get("source").is_none());
        let (status, _, _) = get(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}/pixel?x=0"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // The values: only what turns a count into a value; nothing of the reception or the file.
        let (status, values, _) =
            get(&app, &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}/values")).await;
        assert_eq!(status, StatusCode::OK, "{values}");
        for private in [
            "reception",
            "file",
            "checksum",
            "path",
            "navigationFrom",
            "id",
        ] {
            assert!(values.get(private).is_none(), "{private} is not public");
        }
        let (status, _, _) = get(
            &app,
            &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{fc}/values?x=1"),
        )
        .await;
        assert_eq!(status, StatusCode::BAD_REQUEST);

        // Every other product, and an identifier that does not exist, answer the same 404.
        for name in ["c13", "old", "growing"] {
            for path in every_route(station.id(name)).into_iter().skip(3) {
                let (status, body, _) = get(&app, &path).await;
                assert_eq!(status, StatusCode::NOT_FOUND, "{name} {path}");
                assert_eq!(body["error"]["code"], "public.not_found");
            }
        }
        for id in ["0".repeat(32), "not-an-id".to_owned()] {
            let (status, body, _) =
                get(&app, &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}")).await;
            assert_eq!(status, StatusCode::NOT_FOUND);
            assert_eq!(body["error"]["code"], "public.not_found");
        }
    });
    station.stop();
}

#[test]
fn a_channel_publishes_the_received_images_and_the_position_only_rounded() {
    let station = station();
    run(async {
        let mut settings = gallery(true, &["channel:C13"]);
        settings.images.public_gallery.show_station_location = true;
        settings.antenna.station.latitude = Some(swr_config::Real(-23.5478));
        settings.antenna.station.longitude = Some(swr_config::Real(-46.6361));
        let manager = Arc::new(ConfigManager::new(settings, EventBus::new()));
        let app = station.app(&manager);
        let (_, body, _) = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await;
        assert_eq!(
            ids(&body),
            [station.id("c13")],
            "the false colour versions are not channel images"
        );
        let (_, body, _) = get(&app, PUBLIC_GALLERY_PATH).await;
        assert_eq!(
            body["station"],
            json!({ "latitude": -23.5, "longitude": -46.6 })
        );
    });
    station.stop();
}

#[test]
fn the_setting_saved_through_the_configuration_applies_at_once() {
    let station = station();
    run(async {
        let manager = Arc::new(ConfigManager::new(Settings::default(), EventBus::new()));
        let app = station.app(&manager);
        assert_eq!(
            get(&app, PUBLIC_GALLERY_PATH).await.0,
            StatusCode::NOT_FOUND
        );
        let (_, config, _) = get(&app, "/api/v1/config").await;
        let revision = config["revision"].as_str().unwrap().to_owned();
        let mut images = config["settings"]["images"].clone();
        images["publicGallery"] = json!({ "enabled": true, "products": ["rule:false-colour-fc"] });
        let request = Request::builder()
            .method(Method::PUT)
            .uri("/api/v1/config/sections/images")
            .header(header::HOST, "localhost:8787")
            .header(header::ORIGIN, "http://localhost:8787")
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::IF_MATCH, format!("\"{revision}\""))
            .body(Body::from(images.to_string()))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let (status, body, _) = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ids(&body), [station.id("fc")]);
        let (_, config, _) = get(&app, "/api/v1/config").await;
        assert_eq!(
            config["settings"]["images"]["publicGallery"]["enabled"],
            true
        );
    });
    station.stop();
}

#[test]
fn no_session_is_needed_while_authentication_is_active_and_the_limiter_still_applies() {
    let station = station();
    run(async {
        let manager = Arc::new(ConfigManager::new(
            gallery(true, &["rule:false-colour-fc"]),
            EventBus::new(),
        ));
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let credentials = Database::open_credentials(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions {
                read_connections: 1,
                ..DatabaseOptions::default()
            },
            &threads,
            EventBus::new(),
        );
        let auth = Authenticator::start(credentials.clone(), FAST, &threads).unwrap();
        auth.create_user(
            "admin",
            Role::Admin,
            Password::new("correct horse battery".into()),
        )
        .await
        .unwrap();
        auth.refresh().await.unwrap();
        let limits = RateLimits {
            enabled: true,
            classes: [ClassLimit {
                per_minute: 1,
                burst: 3,
            }; 6],
            max_keys: 1_024,
        };
        let app = router(
            context(&manager)
                .with_images(station.index.clone(), station.database.clone())
                .with_auth(auth.clone())
                .with_rate_limits(limits),
        );
        // The private list needs a session; the public one does not.
        assert_eq!(
            get(&app, "/api/v1/products").await.0,
            StatusCode::UNAUTHORIZED
        );
        let (status, body, _) = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(ids(&body), [station.id("fc")]);
        assert_eq!(get(&app, PUBLIC_GALLERY_PATH).await.0, StatusCode::OK);
        // The burst of three reads is spent by now: the next one is refused with a wait.
        let (status, body, headers) = get(&app, PUBLIC_GALLERY_PATH).await;
        assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(body["error"]["code"], "api.rate_limited");
        assert!(headers.contains_key(header::RETRY_AFTER));
        drop(app);
        let _ = credentials.shutdown(Duration::from_secs(5));
        let _ = threads.shutdown(Duration::from_secs(5));
    });
    station.stop();
}

/// The animations of task 392: an automatic one made by the rule `fc-anim` (recent), an old one of
/// the same rule, one a person exported (it has no rule) and a recent one of another rule. Their
/// files are the bytes of the test image: what is checked is the gate and the headers.
fn add_animations(station: &mut Station) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let made = [
        ("auto", "anim-auto.png", 20, Some("fc-anim")),
        ("auto_old", "anim-old.png", 30 * 24 * 60, Some("fc-anim")),
        ("manual", "anim-manual.png", 25, None),
        ("other", "anim-other.png", 26, Some("other-anim")),
    ];
    for (_, name, minutes_ago, _) in made {
        station.offer(image(name, minutes_ago, "C13", "Full Disk", "complete"));
    }
    wait("indexed", || station.index.status().indexed == 8);
    let query = index::IndexQuery {
        limit: 20,
        ..index::IndexQuery::default()
    };
    let page = runtime
        .block_on(index::list(&station.database, &query))
        .unwrap();
    for (key, name, _, rule) in made {
        let product = page.items.iter().find(|p| p.path.ends_with(name)).unwrap();
        let mut entry = product.entry.clone();
        entry.rule = rule.map(str::to_owned);
        "animation".clone_into(&mut entry.product_type);
        entry.format = Some("gif".to_owned());
        index::upsert_blocking(&station.database, &entry).unwrap();
        station.ids.insert(key, entry.id.clone());
    }
}

async fn file(
    app: &Router,
    path: &str,
    range: Option<&str>,
) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let mut request = Request::builder()
        .uri(path)
        .header(header::HOST, "localhost:8787");
    if let Some(range) = range {
        request = request.header(header::RANGE, range);
    }
    let response = app
        .clone()
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let (status, headers) = (response.status(), response.headers().clone());
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, headers, bytes.to_vec())
}

#[test]
#[allow(clippy::too_many_lines, reason = "one tour of the animation routes")]
fn a_visitor_sees_and_plays_only_the_animations_an_automatic_rule_made_and_the_administrator_published()
 {
    let mut station = station();
    add_animations(&mut station);
    run(async {
        let manager = Arc::new(ConfigManager::new(
            gallery(true, &["animation:fc-anim"]),
            EventBus::new(),
        ));
        let app = station.app(&manager);
        let (status, body, _) = get(&app, PUBLIC_GALLERY_PATH).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["products"][0]["selector"], "animation:fc-anim");
        assert_eq!(body["products"][0]["kind"], "animation");

        // The recent animation of the published rule only: not the old one, not the export a person
        // asked for (no rule), not the animation of another rule, and no image.
        let (_, body, _) = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await;
        assert_eq!(ids(&body), [station.id("auto")]);
        let item = &body["items"][0];
        assert_eq!(item["kind"], "animation");
        assert_eq!(item["format"], "gif");
        assert_eq!(item["product"], "animation:fc-anim");
        let allowed = [
            "id",
            "product",
            "satellite",
            "channel",
            "region",
            "rule",
            "title",
            "status",
            "time",
            "widthPx",
            "heightPx",
            "kind",
            "format",
            "durationMs",
            "frameCount",
            "sizeBytes",
        ];
        for key in item.as_object().unwrap().keys() {
            assert!(allowed.contains(&key.as_str()), "{key} is not public");
        }
        for private in [
            "reception",
            "plugin",
            "checksum",
            "path",
            "indexedAt",
            "parent",
        ] {
            assert!(item.get(private).is_none(), "{private} is not public");
        }
        let (_, latest, _) = get(&app, PUBLIC_GALLERY_LATEST_PATH).await;
        assert_eq!(ids(&latest), [station.id("auto")]);

        // The file: played inline, one range served, no checksum, a public cache age.
        let path = format!(
            "{PUBLIC_GALLERY_PRODUCTS_PATH}/{}/animation",
            station.id("auto")
        );
        let (status, headers, bytes) = file(&app, &path, None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_TYPE], "image/gif");
        assert_eq!(headers[header::CACHE_CONTROL], "public, max-age=300");
        assert_eq!(headers[header::ACCEPT_RANGES], "bytes");
        let disposition = headers[header::CONTENT_DISPOSITION].to_str().unwrap();
        assert!(disposition.starts_with("inline; filename=\"goes-19_Full-Disk_fc-anim_"));
        assert!(disposition.ends_with(".gif\""), "{disposition}");
        for private in ["etag", "x-checksum-sha256", "x-export-version"] {
            assert!(headers.get(private).is_none(), "{private} is not public");
        }
        let (status, headers, part) = file(&app, &path, Some("bytes=0-3")).await;
        assert_eq!(status, StatusCode::PARTIAL_CONTENT);
        assert_eq!(part, bytes[..4]);
        assert!(
            headers[header::CONTENT_RANGE]
                .to_str()
                .unwrap()
                .starts_with("bytes 0-3/")
        );

        // Saved: the same file as an attachment, and nothing written in the history of the product.
        let (status, headers, saved) = file(
            &app,
            &format!(
                "{PUBLIC_GALLERY_PRODUCTS_PATH}/{}/download",
                station.id("auto")
            ),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(saved, bytes);
        assert!(
            headers[header::CONTENT_DISPOSITION]
                .to_str()
                .unwrap()
                .starts_with("attachment; filename=\"")
        );
        // The history is written by a worker: give it the time it needs, then look.
        tokio::time::sleep(Duration::from_millis(300)).await;
        let history =
            swr_storage::history::list_blocking(&station.database, station.id("auto"), 50)
                .unwrap_or_default();
        assert!(
            history.iter().all(|entry| entry.kind != "exported"),
            "a visitor's download is not an export"
        );

        // An animation is not an image: the pixel, tile, map and value routes answer 404, and the
        // picture of the card is the first frame, which this one has not (404).
        let id = station.id("auto");
        for tail in [
            "image",
            "tiles",
            "tiles/0/0/0",
            "overlay?layers=borders",
            "pixel?x=0&y=0",
            "values",
            "thumbnail",
            "preview",
        ] {
            let (status, body, _) =
                get(&app, &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{id}/{tail}")).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{tail}");
            assert_eq!(body["error"]["code"], "public.not_found", "{tail}");
        }

        // The others are the plain 404 of a missing product, on every route.
        for name in ["auto_old", "manual", "other", "c13", "fc"] {
            for path in every_route(station.id(name)).into_iter().skip(3) {
                let (status, body, _) = get(&app, &path).await;
                assert_eq!(status, StatusCode::NOT_FOUND, "{name} {path}");
                assert_eq!(body["error"]["code"], "public.not_found");
            }
        }
        // A published image is not an animation file.
        let manager_both = Arc::new(ConfigManager::new(
            gallery(true, &["animation:fc-anim", "rule:false-colour-fc"]),
            EventBus::new(),
        ));
        let both = station.app(&manager_both);
        let (status, body, _) = get(
            &both,
            &format!(
                "{PUBLIC_GALLERY_PRODUCTS_PATH}/{}/animation",
                station.id("fc")
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "public.not_found");
        let (_, body, _) = get(&both, PUBLIC_GALLERY_PRODUCTS_PATH).await;
        let kinds: Vec<(String, String)> = body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| {
                (
                    i["id"].as_str().unwrap().to_owned(),
                    i["kind"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        assert!(kinds.contains(&(station.id("fc").to_owned(), "image".to_owned())));
        assert!(kinds.contains(&(station.id("auto").to_owned(), "animation".to_owned())));
        assert_eq!(kinds.len(), 2);
    });
    station.stop();
}

#[test]
fn a_channel_or_a_rule_never_publishes_an_animation_and_the_gallery_off_hides_them() {
    let mut station = station();
    add_animations(&mut station);
    run(async {
        let manager = Arc::new(ConfigManager::new(
            gallery(true, &["channel:C13", "rule:fc-anim", "rule:other-anim"]),
            EventBus::new(),
        ));
        let app = station.app(&manager);
        let (_, body, _) = get(&app, PUBLIC_GALLERY_PRODUCTS_PATH).await;
        assert_eq!(ids(&body), [station.id("c13")], "only the received image");
        for name in ["auto", "manual", "other"] {
            let (status, _, _) = get(
                &app,
                &format!("{PUBLIC_GALLERY_PRODUCTS_PATH}/{}", station.id(name)),
            )
            .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{name}");
        }
        // Off: the animation file is gone with the rest.
        let off = Arc::new(ConfigManager::new(
            gallery(false, &["animation:fc-anim"]),
            EventBus::new(),
        ));
        let app = station.app(&off);
        let (status, body, _) = get(
            &app,
            &format!(
                "{PUBLIC_GALLERY_PRODUCTS_PATH}/{}/animation",
                station.id("auto")
            ),
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "public.not_found");
    });
    station.stop();
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The read resources of the external API (task 364, ADR-041): every route with its scope, the
//! paging, the filters and the errors, the images and the download (validators, ranges, rate
//! class), what the answers leave out, and the contract samples of `tests/data/api/external-v1/`.
//!
//! Set `SWR_UPDATE_SAMPLES=1` to write the samples again after a deliberate change of the contract.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
#![allow(clippy::too_many_lines)]

use std::collections::{BTreeMap, BTreeSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use serde_json::Value;
use swr_alert::AlertEvent;
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, RateClass, RateLimits,
    SystemStatus, TokenAccess, external_routes, router,
};
use swr_auth::{AuthOptions, Authenticator, HashParams, NewToken, Password, Role};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image::{ImageIndex, RenditionSettings, WorkerOptions};
use swr_satellite::{Catalog, SatelliteManager};
use swr_storage::alerts::{self, AlertState, AlertUpdate, Bounds, Step};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::quality::{MinuteAggregate, insert_minutes_blocking};
use swr_storage::receptions::{
    self, EndReason, NewReception, PassMetadata, Quality, SourceKind, Statistics,
};
use swr_storage::{ProductStore, StoreOptions, StoredProduct};
use tower::ServiceExt;

/// 2023-11-14T22:13:20Z.
const BASE: u64 = 1_700_000_000;
const HOST: &str = "localhost:8787";
const PASSWORD: &str = "correct horse battery";
const FAST: HashParams = HashParams {
    memory_kib: 64,
    iterations: 1,
    parallelism: 1,
};
const EXAMPLE: &str = include_str!("../../swr-satellite/tests/data/synthetic-example.json");
const GRADIENT: &[u8] = include_bytes!("../../../tests/data/api/gradient-64x48-16bit.png");
/// The satellite of the synthetic example profile.
const SAT: &str = "example-geo-1";
/// Words that must never reach a client: the source device, its serial number, the subjects of an
/// alert, who acknowledged it and the names of the folders of the station.
const PRIVATE: [&str; 8] = [
    "RTL2838",
    "rtlsdr:sn:",
    "SERIAL-1234",
    "simulated:sn:",
    "secret-operator",
    "10.0.0.7",
    "products/",
    "\\\\",
];

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    bytes: Vec<u8>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or(Value::Null)
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }

    fn code(&self) -> String {
        self.json()["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned()
    }
}

struct Station {
    app: Router,
    index: ImageIndex,
    store: ProductStore,
    database: Database,
    auth: Authenticator,
    credentials: Database,
    threads: ThreadManager,
    admin: i64,
    _dir: tempfile::TempDir,
}

impl Station {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let credentials = Database::open_credentials(
            &swr_config::Database::default(),
            &dir.path().join("credentials"),
            DatabaseOptions {
                read_connections: 1,
                ..DatabaseOptions::default()
            },
            &threads,
            EventBus::new(),
        );
        let auth = Authenticator::start_with_options(
            credentials.clone(),
            AuthOptions::new(FAST),
            &threads,
        )
        .unwrap();
        let admin = auth
            .create_user("admin", Role::Admin, Password::new(PASSWORD.into()))
            .await
            .unwrap()
            .id;
        auth.refresh().await.unwrap();
        let database = Database::open_config(
            &swr_config::Database::default(),
            &dir.path().join("data"),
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
        let platform = Platform::from_description(
            PlatformDescription::from_identification(
                PlatformInfo::new(None, None, "x86_64", None),
                OsFamily::Linux,
            ),
            &ProfileOverrides::new(),
        );
        let catalog = Catalog::from_sources([("example.json", EXAMPLE)]);
        let context = ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            platform,
            SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            EventBus::new(),
        )
        .with_auth(auth.clone())
        .with_rate_limits(RateLimits::disabled())
        .with_config(ConfigServices::new(
            Arc::new(ConfigManager::new(Settings::default(), EventBus::new())),
            None,
        ))
        .with_satellites(Arc::new(SatelliteManager::new(catalog)))
        .with_images(index.clone(), database.clone())
        .with_receptions(database.clone(), EventBus::new())
        .with_alerts(database.clone(), EventBus::<AlertEvent>::new())
        .with_quality(
            database.clone(),
            swr_monitor::QualityStore::new(dir.path().join("metrics")),
        );
        Self {
            app: router(context),
            index,
            store,
            database,
            auth,
            credentials,
            threads,
            admin,
            _dir: dir,
        }
    }

    async fn token(&self, scopes: &[&str]) -> String {
        self.auth
            .create_api_token(
                self.admin,
                Password::new(PASSWORD.into()),
                NewToken {
                    name: "test".to_owned(),
                    scopes: scopes.iter().map(|s| (*s).to_owned()).collect(),
                    expires_in_days: None,
                },
            )
            .await
            .unwrap()
            .token
            .expose()
            .to_owned()
    }

    async fn everything(&self) -> String {
        self.token(&[
            "status:read",
            "satellites:read",
            "receptions:read",
            "products:read",
            "products:download",
            "quality:read",
            "alerts:read",
        ])
        .await
    }

    async fn request(&self, path: &str, headers: &[(&str, &str)]) -> Reply {
        let mut request = Request::builder()
            .method(Method::GET)
            .uri(path)
            .header(header::HOST, HOST);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::empty()).unwrap();
        let peer: SocketAddr = "192.0.2.1:50000".parse().unwrap();
        request.extensions_mut().insert(ConnectInfo(peer));
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let bytes = axum::body::to_bytes(body, 1 << 22).await.unwrap().to_vec();
        Reply {
            status: parts.status,
            headers: parts.headers,
            bytes,
        }
    }

    async fn get(&self, token: &str, path: &str) -> Reply {
        self.request(path, &[("authorization", &format!("Bearer {token}"))])
            .await
    }

    async fn get_with(&self, token: &str, path: &str, extra: (&str, &str)) -> Reply {
        self.request(
            path,
            &[("authorization", &format!("Bearer {token}")), extra],
        )
        .await
    }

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

    /// Receptions, products, alerts and quality of the stations of these tests: invented data.
    async fn fill(&self) {
        let db = &self.database;
        let open = |id: &str, second: u64, kind| NewReception {
            id: id.to_owned(),
            instance: "main".to_owned(),
            started: at(second),
            satellite: Some(SAT.to_owned()),
            satellite_version: Some(2),
            plugin: "goes-hrit".to_owned(),
            plugin_version: Some("0.1.0".to_owned()),
            pipeline: "hrit".to_owned(),
            pipeline_version: Some("1.0.0".to_owned()),
            source_kind: kind,
            source_id: "rtlsdr:sn:SERIAL-1234".to_owned(),
            source_model: Some("RTL2838".to_owned()),
            source_serial: Some("SERIAL-1234".to_owned()),
            frequency_hz: Some(1_694_100_000),
            sample_rate_hz: Some(2_400_000),
            pass: None,
        };
        receptions::open_blocking(db, &open("a", 0, SourceKind::Device)).unwrap();
        self.offer(product("one.png", 1, "C13", "a", GRADIENT));
        self.offer(product("two.png", 2, "C02", "a", GRADIENT));
        self.offer(StoredProduct {
            kind: "emwin-text".to_owned(),
            bytes: b"TEXT".to_vec(),
            record: "format=swr-product-record/1\nstatus=complete\n".to_owned(),
            ..product("w.txt", 3, "C13", "a", b"")
        });
        wait("indexed", || self.index.status().indexed == 3);
        let stats = Statistics {
            packets_received: Some(120),
            packets_lost: Some(2),
            decoding_errors: Some(1),
            files_reconstructed: Some(4),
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
        receptions::open_blocking(db, &open("b", 1_000, SourceKind::Device)).unwrap();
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
                ..open("c", 2_000, SourceKind::Playback)
            },
        )
        .unwrap();

        let alert = |id: &str, source: &str, raised: u64| AlertUpdate {
            id: id.to_owned(),
            rule: "receiver-lost".to_owned(),
            source: source.to_owned(),
            condition: "active".to_owned(),
            threshold: Some(80.5),
            severity: "critical".to_owned(),
            subjects: vec!["simulated:sn:SERIAL-1234".to_owned(), "10.0.0.7".to_owned()],
            subject_count: 2,
            value: Some(81.0),
            occurrences: 0,
            since: at(raised - 5),
            raised: at(raised),
            step: Step::Raised,
        };
        let updates = [
            alert("1-1", "device.disconnected", 100),
            alert("1-2", "security.lockout", 200),
            alert("1-3", "device.disconnected", 300),
            alert("1-4", "storage.low", 400),
        ];
        alerts::record_blocking(db, &updates, Bounds::default(), at(400)).unwrap();
        let mut ended = alert("1-3", "device.disconnected", 300);
        ended.step = Step::Ended(AlertState::Resolved, at(350));
        alerts::record_blocking(db, &[ended], Bounds::default(), at(450)).unwrap();
        alerts::acknowledge(db, "1-1", "secret-operator", at(500))
            .await
            .unwrap();

        let now = i64::try_from(
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs()
                / 60,
        )
        .unwrap();
        let rows = (0..10)
            .map(|m| MinuteAggregate {
                name: "reception.sample_loss".to_owned(),
                minute: now - 10 + m,
                min: Some(1.0),
                max: Some(3.0),
                mean: Some(2.0),
                last: Some(2.5),
                samples: 60,
                unavailable: 0,
            })
            .collect();
        insert_minutes_blocking(db, rows).unwrap();
    }

    fn stop(self) {
        assert!(self.index.shutdown());
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.auth.shutdown(Duration::from_secs(5));
        let _ = self.credentials.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn at(second: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(BASE + second)
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(240);
    while !done() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn product(name: &str, minute: u64, channel: &str, reception: &str, bytes: &[u8]) -> StoredProduct {
    let time = BASE + minute * 60;
    let stamp = swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(time));
    StoredProduct {
        plugin: "goes-hrit".to_owned(),
        satellite: Some(SAT.to_owned()),
        kind: "image-abi".to_owned(),
        name: name.to_owned(),
        bytes: bytes.to_vec(),
        record: format!(
            "format=swr-product-record/1\nstatus=complete\nimage.channel={channel}\n\
             image.region=Full Disk\nimage.time_utc={stamp}\nimage.format=png\n"
        ),
        received: UNIX_EPOCH + Duration::from_secs(time + 5),
        product_time: Some(UNIX_EPOCH + Duration::from_secs(time)),
        reception: Some(reception.to_owned()),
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

/// Walks a collection to its end, `limit` items at a time.
async fn walk(station: &Station, token: &str, path: &str, limit: u32) -> Vec<String> {
    let mut all = Vec::new();
    let mut cursor: Option<String> = None;
    let separator = if path.contains('?') { '&' } else { '?' };
    for _ in 0..50 {
        let mut url = format!("{path}{separator}limit={limit}");
        if let Some(cursor) = &cursor {
            url = format!("{url}&cursor={cursor}");
        }
        let reply = station.get(token, &url).await;
        assert_eq!(reply.status, StatusCode::OK, "{url}: {}", reply.text());
        let body = reply.json();
        assert!(body["items"].as_array().unwrap().len() <= limit as usize);
        all.extend(ids(&body));
        match body["nextCursor"].as_str() {
            Some(next) => cursor = Some(next.to_owned()),
            None => return all,
        }
    }
    panic!("the cursor never ended: {path}");
}

// ---- the routes and their scopes ---------------------------------------------------------------

fn concrete(path: &str) -> String {
    path.replace("{id}", "zz")
}

#[tokio::test]
async fn every_route_asks_for_its_scope_and_refuses_a_session_and_no_credential() {
    let station = Station::new().await;
    let everything = station.everything().await;
    let cookie = station
        .auth
        .sign_in(
            "admin",
            Password::new(PASSWORD.into()),
            &swr_auth::ClientInfo::new("192.0.2.9", None),
        )
        .await
        .unwrap();
    let cookie = format!("swr_session={}", cookie.token.expose());
    let table = external_routes();
    let entries = table.table().entries();
    assert_eq!(entries.len(), 17, "the first version has 17 routes");
    // A user holds at most 10 live tokens: one for each scope, made when first needed.
    let mut tokens: BTreeMap<&str, String> = BTreeMap::new();
    for decl in entries {
        let path = concrete(decl.path);
        assert_eq!(decl.method, "GET");
        // Nothing: 401 with the challenge. A session alone: the same.
        for headers in [vec![], vec![("cookie", cookie.as_str())]] {
            let reply = station.request(&path, &headers).await;
            assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{path}");
            assert_eq!(reply.code(), "auth.not_authenticated", "{path}");
            assert_eq!(reply.headers[header::WWW_AUTHENTICATE], "Bearer");
        }
        // The event stream never ends: tests/external_events.rs reads it frame by frame.
        if decl.path == swr_api::EVENTS_PATH {
            continue;
        }
        // A token with the scope reaches the handler (whatever it answers there).
        let reply = station.get(&everything, &path).await;
        assert!(
            ![401, 403].contains(&reply.status.as_u16()),
            "{path}: {}",
            reply.text()
        );
        // A token with another scope is refused, and the answer names the scope.
        let TokenAccess::Scope(scope) = decl.token.unwrap() else {
            continue;
        };
        let other = if scope.name() == "status:read" {
            "alerts:read"
        } else {
            "status:read"
        };
        if !tokens.contains_key(other) {
            tokens.insert(other, station.token(&[other]).await);
        }
        let reply = station.get(&tokens[other], &path).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{path}");
        assert_eq!(reply.code(), "auth.scope_missing");
        assert!(reply.text().contains(scope.name()), "{}", reply.text());
        // And a token with this scope alone is enough.
        if !tokens.contains_key(scope.name()) {
            tokens.insert(scope.name(), station.token(&[scope.name()]).await);
        }
        let reply = station.get(&tokens[scope.name()], &path).await;
        assert!(![401, 403].contains(&reply.status.as_u16()), "{path}");
    }
    // Only the download is heavy.
    for decl in entries {
        let expected = if decl.path.ends_with("/download") {
            RateClass::Heavy
        } else {
            RateClass::Read
        };
        assert_eq!(decl.class, expected, "{}", decl.path);
    }
    station.stop();
}

#[tokio::test]
async fn the_documented_table_lists_the_routes_and_their_scopes() {
    let doc = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../docs/security/authorization.md"
    ))
    .unwrap();
    let routes = external_routes();
    let entries = routes.table().entries();
    for decl in entries {
        let row = format!(
            "| `{}` | `{}` | {} |",
            decl.path,
            decl.token.unwrap().name(),
            if decl.class == RateClass::Heavy {
                "heavy"
            } else {
                "read"
            }
        );
        assert!(doc.contains(&row), "missing from authorization.md: {row}");
    }
    let rows = doc
        .lines()
        .filter(|line| line.starts_with("| `/api/external/"))
        .count();
    assert_eq!(rows, entries.len(), "a documented route does not exist");
}

#[tokio::test]
async fn the_token_and_the_status_say_only_what_they_should() {
    let station = Station::new().await;
    let token = station.token(&["status:read", "alerts:read"]).await;
    let reply = station.get(&token, "/api/external/v1/token").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["name"], "test");
    assert_eq!(
        body["scopes"],
        serde_json::json!(["status:read", "alerts:read"])
    );
    assert!(body["expiresAt"].as_str().unwrap().ends_with('Z'));
    assert!(!reply.text().contains(&token));

    let reply = station.get(&token, "/api/external/v1/status").await;
    let body = reply.json();
    assert_eq!(body["state"]["state"], "Running");
    assert_eq!(body["version"], "0.1.0");
    for field in ["startedAt", "now"] {
        assert!(body[field].as_str().unwrap().ends_with('Z'), "{field}");
    }
    assert!(body["uptimeSeconds"].is_u64());
    // Nothing of the hardware, the system or the build.
    let keys: BTreeSet<&str> = body
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from(["state", "version", "startedAt", "uptimeSeconds", "now"])
    );
    let reply = station.get(&token, "/api/external/v1/status?x=1").await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.code(), "external.invalid_query");
    station.stop();
}

#[tokio::test]
async fn satellites_are_listed_and_read_with_the_frequency_in_effect() {
    let station = Station::new().await;
    let token = station.everything().await;
    let reply = station.get(&token, "/api/external/v1/satellites").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(ids(&body), [SAT]);
    assert!(body["nextCursor"].is_null());
    let item = &body["items"][0];
    assert_eq!(item["orbitType"], "geostationary");
    assert!(item["longitudeDeg"].is_f64());
    assert_eq!(item["selected"], false);
    assert!(item["transmissions"][0]["frequencyHz"].is_u64());
    assert!(item["transmissions"][0]["polarization"].is_string());
    // What the profile keeps as its own (sources, versions, notes) is not here.
    for hidden in [
        "profile",
        "source",
        "verifiedOn",
        "pointingNotes",
        "noradId",
        "plugin",
    ] {
        assert!(!reply.text().contains(hidden), "{hidden}");
    }
    let one = station
        .get(&token, &format!("/api/external/v1/satellites/{SAT}"))
        .await;
    assert_eq!(one.json(), *item);
    let missing = station
        .get(&token, "/api/external/v1/satellites/nope")
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert_eq!(missing.code(), "external.not_found");
    station.stop();
}

#[tokio::test]
async fn receptions_are_paged_filtered_and_leave_out_the_source() {
    let station = Station::new().await;
    station.fill().await;
    let token = station.everything().await;
    let reply = station.get(&token, "/api/external/v1/receptions").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(ids(&body), ["c", "b", "a"], "newest first");
    for word in PRIVATE {
        assert!(!reply.text().contains(word), "{word}");
    }
    let a = body["items"][2].clone();
    assert_eq!(a["endReason"], "stopped");
    assert_eq!(a["playback"], false);
    assert_eq!(a["packetsReceived"], 120);
    assert_eq!(a["quality"]["indicator"], "mer_db");
    assert_eq!(a["productCount"], 3);
    assert_eq!(body["items"][0]["playback"], true);
    assert_eq!(body["items"][0]["inProgress"], true);
    assert!(body["items"][0]["endedAt"].is_null());
    assert!(
        body["items"][1]["packetsReceived"].is_null(),
        "unavailable is null, not zero"
    );

    // The detail is the same item.
    let one = station.get(&token, "/api/external/v1/receptions/a").await;
    assert_eq!(one.json(), a);
    // Paging to the end, one at a time.
    assert_eq!(
        walk(&station, &token, "/api/external/v1/receptions", 1).await,
        ["c", "b", "a"]
    );
    // Filters.
    let filtered = |query: &str| format!("/api/external/v1/receptions?{query}");
    let reply = station.get(&token, &filtered("satellite=other")).await;
    assert!(ids(&reply.json()).is_empty());
    let from = swr_storage::layout::utc_timestamp(at(900));
    let to = swr_storage::layout::utc_timestamp(at(1_500));
    let reply = station
        .get(&token, &filtered(&format!("from={from}&to={to}")))
        .await;
    assert_eq!(ids(&reply.json()), ["b"]);
    // Not found, malformed identifier, invalid queries.
    for path in [
        "/api/external/v1/receptions/none",
        "/api/external/v1/receptions/a%20b",
    ] {
        let reply = station.get(&token, path).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(reply.code(), "external.not_found");
    }
    for query in [
        "limit=0",
        "limit=201",
        "limit=x",
        "cursor=1",
        "cursor=c-1",
        "from=2023-11-14",
        "from=2023-11-14T22:13:20Z&to=2023-11-14T22:13:20Z",
        "sort=start",
        "offset=1",
        "pipeline=hrit",
        "limit=1&limit=2",
    ] {
        let reply = station.get(&token, &filtered(query)).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{query}");
        assert!(
            ["external.invalid_query"].contains(&reply.code().as_str()),
            "{query}: {}",
            reply.text()
        );
    }
    station.stop();
}

#[tokio::test]
async fn products_are_listed_filtered_paged_and_read_with_only_the_allowed_fields() {
    let station = Station::new().await;
    station.fill().await;
    let token = station.everything().await;
    let base = "/api/external/v1/products";
    let reply = station.get(&token, base).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["items"].as_array().unwrap().len(), 3);
    for word in PRIVATE {
        assert!(!reply.text().contains(word), "{word}");
    }
    let first = body["items"][0].clone();
    let keys: BTreeSet<&str> = first
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(
        keys,
        BTreeSet::from([
            "id",
            "satellite",
            "channel",
            "region",
            "type",
            "title",
            "format",
            "media",
            "status",
            "time",
            "timeFromReception",
            "indexedAt",
            "receptionId",
            "relayedVia",
            "derivedFrom",
            "rule",
            "widthPx",
            "heightPx",
            "sizeBytes",
            "sha256"
        ])
    );
    assert_eq!(
        first["media"], "other",
        "the text of the third minute is the newest"
    );
    assert_eq!(first["receptionId"], "a");
    assert_eq!(first["sha256"].as_str().unwrap().len(), 64);
    // The detail is the item of the list.
    let id = first["id"].as_str().unwrap();
    let one = station.get(&token, &format!("{base}/{id}")).await;
    assert_eq!(one.json(), first);
    // Paging to the end, and the filters.
    assert_eq!(walk(&station, &token, base, 1).await, ids(&body));
    let query = |q: &str| format!("{base}?{q}");
    for (q, count) in [
        ("media=image", 2),
        ("media=other", 1),
        ("channel=C13", 1),
        ("channel=C13&channel=C02", 2),
        ("channel=c13", 0),
        ("status=complete", 3),
        ("status=incomplete", 0),
        ("receptionId=a", 3),
        ("receptionId=b", 0),
        ("satellite=example-geo-1&type=image-abi", 2),
        ("region=Full%20Disk&media=image", 2),
    ] {
        let reply = station.get(&token, &query(q)).await;
        assert_eq!(reply.status, StatusCode::OK, "{q}: {}", reply.text());
        assert_eq!(ids(&reply.json()).len(), count, "{q}");
    }
    let from = swr_storage::layout::utc_timestamp(UNIX_EPOCH + Duration::from_secs(BASE + 90));
    let reply = station.get(&token, &query(&format!("from={from}"))).await;
    assert_eq!(ids(&reply.json()).len(), 2);
    // Invalid queries and identifiers.
    for q in [
        "media=video",
        "status=done",
        "receptionId=a%2Fb",
        "limit=0",
        "limit=500",
        "cursor=o5",
        "sort=time",
        "order=asc",
        "offset=1",
        "group=date",
        "format=png",
        "rule=x",
        "from=yesterday",
        "channel=",
        "channel=a%00b",
        "media=image&media=other",
        "x=1",
    ] {
        let reply = station.get(&token, &query(q)).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{q}");
        assert_eq!(reply.code(), "external.invalid_query", "{q}");
    }
    for path in [
        format!("{base}/{}", "0".repeat(32)),
        format!("{base}/not-an-id"),
        format!("{base}/{}/thumbnail", "0".repeat(32)),
        format!("{base}/..%2f..%2fetc/preview"),
        format!("{base}/{}/download", "0".repeat(32)),
    ] {
        let reply = station.get(&token, &path).await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
        assert_eq!(reply.code(), "external.not_found", "{path}");
    }
    station.stop();
}

#[tokio::test]
async fn the_latest_products_name_one_satellite() {
    let station = Station::new().await;
    station.fill().await;
    let token = station.everything().await;
    let base = "/api/external/v1/products/latest";
    let reply = station
        .get(&token, &format!("{base}?satellite={SAT}"))
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["items"].as_array().unwrap().len(), 2);
    assert!(body["items"][0]["time"].as_str().unwrap().ends_with('Z'));
    for q in [
        "",
        "?satellite=",
        "?satellite=a&satellite=b",
        "?x=1",
        "?limit=1",
    ] {
        let reply = station.get(&token, &format!("{base}{q}")).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{q}");
    }
    let reply = station
        .get(&token, &format!("{base}?satellite=nobody"))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.code(), "external.not_found");
    station.stop();
}

#[tokio::test]
async fn the_images_and_the_file_have_validators_ranges_and_their_own_scope() {
    let station = Station::new().await;
    station.fill().await;
    let token = station.everything().await;
    let reply = station
        .get(&token, "/api/external/v1/products?media=image&limit=1")
        .await;
    let item = reply.json()["items"][0].clone();
    let id = item["id"].as_str().unwrap().to_owned();
    let base = format!("/api/external/v1/products/{id}");

    for (kind, content_type) in [("thumbnail", "image/png"), ("preview", "image/jpeg")] {
        let path = format!("{base}/{kind}");
        let deadline = Instant::now() + Duration::from_secs(240);
        let mut reply = station.get(&token, &path).await;
        while reply.status == StatusCode::SERVICE_UNAVAILABLE {
            assert!(reply.headers.contains_key(header::RETRY_AFTER));
            assert!(Instant::now() < deadline, "the {kind} never came");
            tokio::time::sleep(Duration::from_millis(20)).await;
            reply = station.get(&token, &path).await;
        }
        assert_eq!(reply.status, StatusCode::OK, "{kind}: {}", reply.text());
        assert_eq!(reply.headers[header::CONTENT_TYPE], content_type);
        let etag = reply.headers[header::ETAG].to_str().unwrap().to_owned();
        assert!(!reply.bytes.is_empty());
        // The validator: a matching tag, a list, a stale one.
        let same = station
            .get_with(&token, &path, ("if-none-match", &etag))
            .await;
        assert_eq!(same.status, StatusCode::NOT_MODIFIED, "{kind}");
        assert!(same.bytes.is_empty());
        assert_eq!(same.headers[header::ETAG], etag.as_str());
        let listed = station
            .get_with(&token, &path, ("if-none-match", &format!("\"x\", {etag}")))
            .await;
        assert_eq!(listed.status, StatusCode::NOT_MODIFIED);
        let stale = station
            .get_with(&token, &path, ("if-none-match", "\"stale\""))
            .await;
        assert_eq!(stale.status, StatusCode::OK);
        // The token without the scope is refused before anything is read.
        let narrow = station.token(&["alerts:read"]).await;
        assert_eq!(
            station.get(&narrow, &path).await.status,
            StatusCode::FORBIDDEN
        );
    }

    // The file: byte for byte (its hash is the one of the product), with the range and the tag.
    let path = format!("{base}/download");
    let reply = station.get(&token, &path).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        swr_storage::files::checksum_of(&reply.bytes),
        item["sha256"]
    );
    assert_eq!(
        reply.bytes.len() as u64,
        item["sizeBytes"].as_u64().unwrap()
    );
    assert_eq!(reply.headers[header::ACCEPT_RANGES], "bytes");
    let etag = reply.headers[header::ETAG].to_str().unwrap().to_owned();
    let size = reply.bytes.len();
    let part = station
        .get_with(&token, &path, ("range", "bytes=2-9"))
        .await;
    assert_eq!(part.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(
        part.headers[header::CONTENT_RANGE],
        format!("bytes 2-9/{size}").as_str()
    );
    assert_eq!(part.bytes, reply.bytes[2..10]);
    let beyond = station
        .get_with(&token, &path, ("range", &format!("bytes={size}-")))
        .await;
    assert_eq!(beyond.status, StatusCode::RANGE_NOT_SATISFIABLE);
    let same = station
        .get_with(&token, &path, ("if-none-match", &etag))
        .await;
    assert_eq!(same.status, StatusCode::NOT_MODIFIED);
    // No parameter, and the scope of the read does not open the file.
    assert_eq!(
        station.get(&token, &format!("{path}?name=x")).await.status,
        StatusCode::BAD_REQUEST
    );
    let reader = station.token(&["products:read"]).await;
    let reply = station.get(&reader, &path).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert!(reply.text().contains("products:download"));
    station.stop();
}

#[tokio::test]
async fn quality_names_and_series_are_read_with_null_for_what_is_unavailable() {
    let station = Station::new().await;
    station.fill().await;
    let token = station.everything().await;
    let reply = station
        .get(&token, "/api/external/v1/quality/measurements")
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert!(body["keepDays"].is_u64());
    assert_eq!(body["items"][0]["name"], "reception.sample_loss");
    assert!(
        body["items"][0]["lastStoredAt"]
            .as_str()
            .unwrap()
            .ends_with('Z')
    );
    let reply = station
        .get(
            &token,
            "/api/external/v1/quality/series?names=reception.sample_loss&maxPoints=10",
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["series"][0]["name"], "reception.sample_loss");
    let point = &body["series"][0]["points"][0];
    assert!(point["time"].as_str().unwrap().ends_with('Z'));
    assert_eq!(point["mean"], 2.0);
    assert!(point.get("unavailable").is_some());
    for q in [
        "",
        "names=A",
        "names=a&maxPoints=9",
        "names=a&maxPoints=2001",
        "names=a&from=x",
        "names=a&other=1",
        "names=a&names=b",
    ] {
        let reply = station
            .get(&token, &format!("/api/external/v1/quality/series?{q}"))
            .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{q}");
        assert_eq!(reply.code(), "external.invalid_query");
    }
    station.stop();
}

#[tokio::test]
async fn alerts_are_the_active_ones_without_subjects_nor_security_sources() {
    let station = Station::new().await;
    station.fill().await;
    let token = station.everything().await;
    let reply = station.get(&token, "/api/external/v1/alerts").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    // Active: 1-4 and 1-1. 1-3 is resolved and 1-2 is a security alert.
    assert_eq!(ids(&body), ["1-4", "1-1"]);
    for word in PRIVATE
        .iter()
        .chain(&["subjects", "acknowledgedBy", "security."])
    {
        assert!(!reply.text().contains(word), "{word}");
    }
    let acknowledged = &body["items"][1];
    assert_eq!(acknowledged["acknowledged"], true);
    assert_eq!(acknowledged["subjectCount"], 2);
    assert_eq!(body["items"][0]["acknowledged"], false);
    assert_eq!(
        walk(&station, &token, "/api/external/v1/alerts", 1).await,
        ["1-4", "1-1"]
    );
    // An ended alert is read by its identifier; a security one is not there at all.
    let ended = station.get(&token, "/api/external/v1/alerts/1-3").await;
    assert_eq!(ended.status, StatusCode::OK);
    assert_eq!(ended.json()["state"], "resolved");
    assert!(ended.json()["endedAt"].is_string());
    let security = station.get(&token, "/api/external/v1/alerts/1-2").await;
    assert_eq!(security.status, StatusCode::NOT_FOUND);
    assert_eq!(security.code(), "external.not_found");
    let absent = station.get(&token, "/api/external/v1/alerts/9-9").await;
    assert_eq!(absent.status, StatusCode::NOT_FOUND);
    for q in [
        "state=resolved",
        "limit=0",
        "cursor=x",
        "source=security.lockout",
    ] {
        let reply = station
            .get(&token, &format!("/api/external/v1/alerts?{q}"))
            .await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{q}");
    }
    station.stop();
}

#[tokio::test]
async fn hostile_queries_never_reach_a_server_error_nor_a_private_word() {
    let station = Station::new().await;
    station.fill().await;
    let token = station.everything().await;
    let long = "a".repeat(5_000);
    let hostile = [
        String::new(),
        "?".to_owned(),
        "?&&&".to_owned(),
        "?=".to_owned(),
        "?a".to_owned(),
        "?limit=%".to_owned(),
        "?limit=%zz".to_owned(),
        "?cursor=%00".to_owned(),
        "?satellite=%ff%fe".to_owned(),
        format!("?satellite={long}"),
        format!("?{long}=1"),
        format!("?{}", "satellite=a&".repeat(30)),
        "?names=%27%3B%20DROP%20TABLE%20alerts%3B--".to_owned(),
        "?channel=C13%27%20OR%201%3D1--".to_owned(),
        "?from=9999-99-99T99:99:99Z".to_owned(),
        "?limit=-1".to_owned(),
        "?limit=99999999999999999999".to_owned(),
        "?cursor=cffffffffff".to_owned(),
        "?media=image%00".to_owned(),
        "?receptionId=../../etc/passwd".to_owned(),
    ];
    let routes = external_routes();
    for decl in routes.table().entries() {
        if decl.path == swr_api::EVENTS_PATH
            || decl.path.ends_with("/download")
            || decl.path.ends_with("/thumbnail")
            || decl.path.ends_with("/preview")
        {
            continue;
        }
        for query in &hostile {
            let path = format!("{}{query}", concrete(decl.path));
            let reply = station.get(&token, &path).await;
            let status = reply.status.as_u16();
            assert!(
                [200, 400, 404, 414, 431].contains(&status),
                "{}: {status} {}",
                &path[..path.len().min(100)],
                reply.text()
            );
            for word in PRIVATE {
                assert!(!reply.text().contains(word), "{word}");
            }
        }
    }
    station.stop();
}

// ---- the contract ------------------------------------------------------------------------------

/// The paths of a JSON value and the types found at each, `null` aside (an optional field is `null`
/// in some answers and has its type in others).
fn shape(value: &Value, path: &str, out: &mut BTreeMap<String, BTreeSet<&'static str>>) {
    let kind = match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    };
    out.entry(path.to_owned()).or_default().insert(kind);
    match value {
        Value::Object(map) => {
            for (key, inner) in map {
                shape(inner, &format!("{path}.{key}"), out);
            }
        }
        Value::Array(items) => {
            for inner in items {
                shape(inner, &format!("{path}[]"), out);
            }
        }
        _ => {}
    }
}

fn shape_of(value: &Value) -> BTreeMap<String, BTreeSet<&'static str>> {
    let mut out = BTreeMap::new();
    shape(value, "$", &mut out);
    for kinds in out.values_mut() {
        // An integer is a number for a reader that does not tell them apart.
        if kinds.contains("integer") && kinds.contains("number") {
            kinds.remove("integer");
        }
    }
    out
}

/// Compares an answer with the sample of the contract: the same fields (none removed, renamed or
/// added without the sample being written again) and the same types.
fn assert_contract(name: &str, answer: &Value) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/api/external-v1")
        .join(format!("{name}.json"));
    if std::env::var_os("SWR_UPDATE_SAMPLES").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut text = serde_json::to_string_pretty(answer).unwrap();
        text.push('\n');
        std::fs::write(&path, text).unwrap();
    }
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("no contract sample {name}: run with SWR_UPDATE_SAMPLES=1"));
    let sample: Value = serde_json::from_str(&text).unwrap();
    let (sample, answer) = (shape_of(&sample), shape_of(answer));
    let removed: Vec<&String> = sample.keys().filter(|k| !answer.contains_key(*k)).collect();
    let added: Vec<&String> = answer.keys().filter(|k| !sample.contains_key(*k)).collect();
    assert!(
        removed.is_empty(),
        "{name}: fields removed or renamed: {removed:?}"
    );
    assert!(
        added.is_empty(),
        "{name}: fields added; write the sample again if it is deliberate: {added:?}"
    );
    for (path, kinds) in &sample {
        let wanted: BTreeSet<_> = kinds.iter().filter(|k| **k != "null").collect();
        let found: BTreeSet<_> = answer[path].iter().filter(|k| **k != "null").collect();
        if !wanted.is_empty() && !found.is_empty() {
            assert_eq!(wanted, found, "{name}: the type of {path} changed");
        }
    }
}

#[tokio::test]
async fn the_answers_keep_the_contract_of_their_samples() {
    let station = Station::new().await;
    station.fill().await;
    let token = station.everything().await;
    let first_product = {
        let reply = station
            .get(&token, "/api/external/v1/products?media=image&limit=1")
            .await;
        reply.json()["items"][0]["id"].as_str().unwrap().to_owned()
    };
    let routes = [
        ("token", "/api/external/v1/token".to_owned()),
        ("status", "/api/external/v1/status".to_owned()),
        ("satellites", "/api/external/v1/satellites".to_owned()),
        ("satellite", format!("/api/external/v1/satellites/{SAT}")),
        ("receptions", "/api/external/v1/receptions".to_owned()),
        ("reception", "/api/external/v1/receptions/a".to_owned()),
        ("products", "/api/external/v1/products".to_owned()),
        (
            "product",
            format!("/api/external/v1/products/{first_product}"),
        ),
        (
            "products-latest",
            format!("/api/external/v1/products/latest?satellite={SAT}"),
        ),
        (
            "quality-measurements",
            "/api/external/v1/quality/measurements".to_owned(),
        ),
        (
            "quality-series",
            "/api/external/v1/quality/series?names=reception.sample_loss&maxPoints=10".to_owned(),
        ),
        ("alerts", "/api/external/v1/alerts".to_owned()),
        ("alert", "/api/external/v1/alerts/1-1".to_owned()),
    ];
    for (name, path) in routes {
        let reply = station.get(&token, &path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}: {}", reply.text());
        assert_eq!(
            reply.headers[header::CONTENT_TYPE],
            "application/json; charset=utf-8"
        );
        assert_contract(name, &reply.json());
    }
    // The error of the contract.
    let reply = station
        .get(&token, "/api/external/v1/receptions?limit=0")
        .await;
    assert_contract("error-invalid-query", &reply.json());
    let reply = station.get(&token, "/api/external/v1/alerts/1-2").await;
    assert_contract("error-not-found", &reply.json());
    station.stop();
}

#[test]
fn the_contract_check_fails_when_a_field_is_removed_renamed_or_changes_type() {
    let sample = serde_json::json!({"items": [{"id": "a", "size": 1, "note": null}], "next": null});
    let check = |answer: Value| {
        let (sample, answer) = (shape_of(&sample), shape_of(&answer));
        let same_fields = sample.keys().eq(answer.keys());
        let same_types = sample.iter().all(|(path, kinds)| {
            let wanted: BTreeSet<_> = kinds.iter().filter(|k| **k != "null").collect();
            let found: BTreeSet<_> = answer
                .get(path)
                .map(|k| k.iter().filter(|k| **k != "null").collect())
                .unwrap_or_default();
            wanted.is_empty() || found.is_empty() || wanted == found
        });
        same_fields && same_types
    };
    assert!(check(
        serde_json::json!({"items": [{"id": "b", "size": 2, "note": "x"}], "next": "c"})
    ));
    assert!(!check(
        serde_json::json!({"items": [{"id": "b", "note": null}], "next": null})
    ));
    assert!(!check(
        serde_json::json!({"items": [{"id": "b", "bytes": 2, "note": null}], "next": null})
    ));
    assert!(!check(
        serde_json::json!({"items": [{"id": "b", "size": "2", "note": null}], "next": null})
    ));
    assert!(!check(
        serde_json::json!({"items": [{"id": "b", "size": 2, "note": null, "serial": "x"}], "next": null})
    ));
}

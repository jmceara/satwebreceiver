// SPDX-License-Identifier: GPL-3.0-or-later

//! The retention resources (task 171): a policy is saved disabled, is enabled only with the
//! digest of its preview, cannot be enabled by saving the configuration section, runs on demand
//! only when enabled and with the digest of its preview, is disabled again when what it selects
//! changes, and its runs are listed; the preview lists exactly what the run removes and changes
//! nothing.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]
// Scenario tests read top to bottom; fixtures build text and numbers directly.
#![allow(clippy::too_many_lines)]

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, SystemStatus, router};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::Area;
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::files::{self, FileReference};
use swr_storage::index::{self, IndexEntry, Media, ReceptionStatus};
use swr_storage::retention::{
    CompactRefusal, Compacted, Compactor, PolicySet, Retention, RetentionOptions,
};
use tower::ServiceExt;

/// A compactor that turns every file into five octets: the contract of the resources does not
/// depend on a real encoder (the storage and image tests use the real one).
struct Shrinker;

impl Compactor for Shrinker {
    fn compact(&self, _original: Vec<u8>) -> Result<Compacted, CompactRefusal> {
        Ok(Compacted {
            bytes: b"small".to_vec(),
            pixel_checksum: "pixels".to_owned(),
            depth: 8,
            format: "webp",
        })
    }

    fn pixel_checksum(&self, _stored: Vec<u8>, _depth: u8) -> Result<String, CompactRefusal> {
        Ok("pixels".to_owned())
    }
}

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

struct Station {
    _dir: tempfile::TempDir,
    root: PathBuf,
    database: Database,
    manager: Arc<ConfigManager>,
    retention: Retention,
    app: Router,
    _threads: ThreadManager,
}

impl Drop for Station {
    fn drop(&mut self) {
        let _ = self.retention.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
    }
}

fn base() -> ApiContext {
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

fn station() -> Station {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let threads = ThreadManager::new();
    let database = Database::open_config(
        &swr_config::Database::default(),
        &root,
        DatabaseOptions::default(),
        &threads,
        EventBus::new(),
    );
    // A file with `retentionPolicies: {}` (the default has the composite policies, task 431).
    let mut settings = Settings::default();
    settings.storage.retention_policies.clear();
    let manager = Arc::new(ConfigManager::new(settings, EventBus::new()));
    let source = Arc::clone(&manager);
    let directories_root = root.clone();
    let retention = Retention::start(
        database.clone(),
        RetentionOptions {
            directories: Arc::new(move |area: Area| directories_root.join(area.name())),
            policies: Arc::new(move || {
                PolicySet::from_storage(&source.snapshot().settings().storage)
            }),
            busy: Arc::new(|| false),
            removed: EventBus::new(),
            events: EventBus::new(),
            compactor: Some(Arc::new(Shrinker)),
        },
        &threads,
    )
    .unwrap();
    let app = router(
        base()
            .with_config(ConfigServices::new(Arc::clone(&manager), None))
            .with_retention(retention.clone())
            .with_product_types(vec![
                swr_api::ProductTypeInfo {
                    product_type: "image-abi".to_owned(),
                    image: true,
                },
                swr_api::ProductTypeInfo {
                    product_type: "emwin-text".to_owned(),
                    image: false,
                },
            ]),
    );
    Station {
        _dir: dir,
        root,
        database,
        manager,
        retention,
        app,
        _threads: threads,
    }
}

impl Station {
    fn put(&self, name: &str, age_days: u64) -> String {
        let path = format!("goes-19/2026/11/01/image/{name}");
        let file = self.root.join("products").join(&path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, b"0123456789").unwrap();
        let now = SystemTime::now();
        let reference = FileReference {
            area: Area::Products,
            path,
            size: 10,
            checksum: files::checksum_of(b"0123456789"),
            layout_version: 1,
            satellite: Some("goes-19".to_owned()),
            plugin: "goes-hrit".to_owned(),
            product_type: "image".to_owned(),
            product_time: now - Duration::from_secs(86_400 * age_days),
            time_from_reception: false,
            stored_at: now - Duration::from_hours(24),
            reception: None,
            parent_id: None,
        };
        files::record_blocking(&self.database, &reference).unwrap();
        reference.id()
    }

    /// A product image the compaction can take: the file, its reference and its index row.
    fn put_image(&self, name: &str, age_days: u64) -> String {
        let id = self.put(name, age_days);
        let now = SystemTime::now();
        index::upsert_blocking(
            &self.database,
            &IndexEntry {
                id: id.clone(),
                satellite: Some("goes-19".to_owned()),
                channel: None,
                region: None,
                product_type: "image".to_owned(),
                format: Some("png".to_owned()),
                status: ReceptionStatus::Complete,
                media: Media::Image,
                product_time: now - Duration::from_secs(86_400 * age_days),
                time_from_reception: false,
                width: Some(4),
                height: Some(4),
                bit_depth: Some(8),
                reception: None,
                indexed_at: now,
                rule: None,
                title: None,
            },
        )
        .unwrap();
        id
    }

    fn references(&self) -> BTreeSet<String> {
        swr_storage::index::references_after_blocking(&self.database, "", 1000)
            .unwrap()
            .into_iter()
            .map(|(id, _, _)| id)
            .collect()
    }

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
        let mut builder = Request::builder()
            .method(method.clone())
            .uri(path)
            .header(header::HOST, "localhost:8787");
        if method != Method::GET {
            builder = builder.header(header::ORIGIN, "http://localhost:8787");
        }
        if let Some(tag) = path
            .starts_with("/api/v1/config/sections")
            .then(|| format!("\"{}\"", self.manager.snapshot().revision()))
        {
            builder = builder.header(header::IF_MATCH, tag);
        }
        let request = match body {
            Some(value) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(value.to_string()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        };
        let response = self.app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .unwrap();
        (
            status,
            serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        )
    }
}

const POLICY: &str = "/api/v1/storage/retention/policies/old-images";

#[tokio::test(flavor = "multi_thread")]
async fn a_policy_is_saved_disabled_previewed_enabled_with_its_digest_and_run() {
    let station = station();
    let old: Vec<String> = (0..3)
        .map(|i| station.put(&format!("old{i}.png"), 40 + i))
        .collect();
    let recent = station.put("recent.png", 1);

    let (status, body) = station
        .send(Method::GET, "/api/v1/storage/retention", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "Stopped", "no policy: nothing runs");
    assert_eq!(body["policies"], json!([]));

    // Saving: always disabled when new; the flag is not part of a save.
    let definition = json!({ "name": "Old images", "area": "products", "maxAgeDays": 30 });
    let (status, body) = station
        .send(Method::PUT, POLICY, Some(definition.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], false);
    let digest = body["digest"].as_str().unwrap().to_owned();
    let (status, _) = station
        .send(
            Method::PUT,
            POLICY,
            Some(json!({ "name": "x", "area": "all", "maxFiles": 1, "enabled": true })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    // An invalid policy is refused at its field.
    let (status, body) = station
        .send(
            Method::PUT,
            "/api/v1/storage/retention/policies/bad",
            Some(json!({ "name": "B", "area": "all", "maxFiles": 0 })),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"]["fields"][0]["field"],
        "storage.retentionPolicies.bad.maxFiles"
    );

    // The preview: oldest first, real sizes, changes nothing.
    let before = station.references();
    let (status, preview) = station
        .send(Method::GET, &format!("{POLICY}/preview?limit=2"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(preview["count"], 3);
    assert_eq!(preview["totalBytes"], 30);
    assert_eq!(preview["digest"], digest.as_str());
    assert_eq!(preview["items"].as_array().unwrap().len(), 2);
    assert_eq!(preview["items"][0]["id"], old[2].as_str());
    assert_eq!(preview["items"][0]["sizeOnDiskBytes"], 10);
    assert_eq!(preview["nextCursor"], "2");
    assert_eq!(station.references(), before);

    // Not enabled by saving the section, nor without the digest of the preview; not run while
    // disabled.
    let mut storage = station.manager.snapshot().settings().storage.clone();
    storage
        .retention_policies
        .get_mut("old-images")
        .unwrap()
        .enabled = true;
    let (status, body) = station
        .send(
            Method::PUT,
            "/api/v1/config/sections/storage",
            Some(serde_json::to_value(&storage).unwrap()),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(
        body["error"]["fields"][0]["code"],
        "config.retention_enable_requires_preview"
    );
    let (status, body) = station
        .send(
            Method::POST,
            &format!("{POLICY}/run"),
            Some(json!({ "digest": digest })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "storage.retention_policy_disabled");
    let (status, body) = station
        .send(
            Method::POST,
            &format!("{POLICY}/enable"),
            Some(json!({ "digest": "0000" })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "storage.retention_preview_outdated");
    let (status, body) = station
        .send(
            Method::POST,
            &format!("{POLICY}/enable"),
            Some(json!({ "digest": digest })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], true);
    // Renaming keeps it enabled; changing what it selects disables it again.
    let renamed = json!({ "name": "Old pictures", "area": "products", "maxAgeDays": 30 });
    let (_, body) = station.send(Method::PUT, POLICY, Some(renamed)).await;
    assert_eq!(body["enabled"], true);
    let (status, body) = station
        .send(Method::GET, "/api/v1/storage/retention", None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["state"], "Available");

    // Run now: exactly the previewed files go.
    let (status, _) = station
        .send(
            Method::POST,
            &format!("{POLICY}/run"),
            Some(json!({ "digest": digest })),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let deadline = Instant::now() + Duration::from_secs(240);
    let runs = loop {
        let (_, runs) = station
            .send(Method::GET, "/api/v1/storage/retention/runs", None)
            .await;
        if runs["items"][0]["outcome"].is_string() {
            break runs;
        }
        assert!(Instant::now() < deadline, "the run did not end");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(runs["total"], 1);
    assert_eq!(runs["items"][0]["outcome"], "completed");
    assert_eq!(runs["items"][0]["filesRemoved"], 3);
    assert_eq!(runs["items"][0]["bytesReleased"], 30);
    assert_eq!(runs["items"][0]["trigger"], "manual");
    assert_eq!(station.references(), BTreeSet::from([recent]));

    let (_, body) = station
        .send(
            Method::PUT,
            POLICY,
            Some(json!({ "name": "Old", "area": "products", "maxAgeDays": 60 })),
        )
        .await;
    assert_eq!(
        body["enabled"], false,
        "a changed selection needs a new preview"
    );
    let (status, _) = station
        .send(Method::POST, &format!("{POLICY}/disable"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = station.send(Method::DELETE, POLICY, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, body) = station.send(Method::DELETE, POLICY, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "storage.retention_policy_unknown");
    let (status, _) = station
        .send(Method::GET, "/api/v1/storage/retention/runs?limit=0", None)
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn without_the_retention_the_resources_are_not_implemented() {
    let app = router(base());
    let request = Request::builder()
        .uri("/api/v1/storage/retention")
        .header(header::HOST, "localhost:8787")
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_compaction_policy_is_validated_previewed_with_an_estimate_and_run() {
    const COMPACT: &str = "/api/v1/storage/retention/policies/compact-old";
    let station = station();
    let old: Vec<String> = (0..2)
        .map(|i| station.put_image(&format!("old{i}.png"), 40 + i))
        .collect();
    let recent = station.put_image("recent.png", 1);

    // By age on the products area only: anything else is refused at its field.
    for (definition, field) in [
        (
            json!({ "name": "C", "action": "compactLossless", "area": "all", "maxAgeDays": 30 }),
            "storage.retentionPolicies.compact-old.area",
        ),
        (
            json!({ "name": "C", "action": "compactLossless", "area": "products", "maxFiles": 3 }),
            "storage.retentionPolicies.compact-old.maxFiles",
        ),
        (
            json!({ "name": "C", "action": "shred", "area": "products", "maxAgeDays": 30 }),
            "storage.retentionPolicies.compact-old.action",
        ),
    ] {
        let (status, body) = station.send(Method::PUT, COMPACT, Some(definition)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
        assert_eq!(body["error"]["fields"][0]["field"], field);
    }
    let definition = json!({
        "name": "Compact old images", "action": "compactLossless", "area": "products",
        "productType": "image", "maxAgeDays": 30
    });
    let (status, body) = station.send(Method::PUT, COMPACT, Some(definition)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (body["enabled"].clone(), body["action"].clone()),
        (json!(false), json!("compactLossless"))
    );
    let digest = body["digest"].as_str().unwrap().to_owned();

    // The preview: the two old images, with the estimate of encoding them (nothing is written).
    let before = station.references();
    let (status, preview) = station
        .send(Method::GET, &format!("{COMPACT}/preview"), None)
        .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["count"], 2);
    assert_eq!(preview["totalBytes"], 20);
    assert_eq!(preview["estimate"]["samples"], 2);
    assert_eq!(preview["estimate"]["sampleBytesBefore"], 20);
    assert_eq!(
        preview["estimate"]["sampleBytesAfter"], 10,
        "five octets each"
    );
    assert_eq!(preview["estimate"]["savingBytes"], 10);
    assert_eq!(preview["items"][0]["id"], old[1].as_str());
    assert_eq!(
        std::fs::read(
            station
                .root
                .join("products/goes-19/2026/11/01/image/old0.png")
        )
        .unwrap(),
        b"0123456789",
        "the preview writes nothing"
    );
    assert_eq!(station.references(), before);
    let (status, _) = station
        .send(
            Method::PUT,
            POLICY,
            Some(json!({ "name": "Old", "area": "products", "maxAgeDays": 30 })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, delete_preview) = station
        .send(Method::GET, &format!("{POLICY}/preview"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        delete_preview["estimate"],
        Value::Null,
        "only a compaction has an estimate"
    );

    let (status, _) = station
        .send(
            Method::POST,
            &format!("{COMPACT}/enable"),
            Some(json!({ "digest": digest })),
        )
        .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = station
        .send(
            Method::POST,
            &format!("{COMPACT}/run"),
            Some(json!({ "digest": digest })),
        )
        .await;
    assert_eq!(status, StatusCode::ACCEPTED);
    let deadline = Instant::now() + Duration::from_secs(240);
    let runs = loop {
        let (_, runs) = station
            .send(Method::GET, "/api/v1/storage/retention/runs", None)
            .await;
        if runs["items"][0]["outcome"].is_string() {
            break runs;
        }
        assert!(Instant::now() < deadline, "the run did not end");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let run = &runs["items"][0];
    assert_eq!(run["action"], "compactLossless");
    assert_eq!(run["outcome"], "completed");
    assert_eq!(run["filesRemoved"], 2, "files compacted");
    assert_eq!(run["bytesReleased"], 10, "bytes saved");
    assert_eq!(run["filesSkipped"], 0);
    assert_eq!(run["errors"], 0);
    // Every file is still referenced; the old ones are the new content, the recent one untouched.
    let mut expected: BTreeSet<String> = old.iter().cloned().collect();
    expected.insert(recent);
    assert_eq!(station.references(), expected);
    assert_eq!(
        std::fs::read(
            station
                .root
                .join("products/goes-19/2026/11/01/image/old1.png")
        )
        .unwrap(),
        b"small"
    );
    let (_, status_body) = station
        .send(Method::GET, "/api/v1/storage/retention", None)
        .await;
    assert_eq!(status_body["compactionVerifyFailed"], 0);
}

/// Task 257: the policy has sets, a status, an age with a unit and its own schedule; the shape
/// before it is still accepted and is written back in the new one.
#[tokio::test(flavor = "multi_thread")]
async fn a_policy_has_sets_a_unit_age_and_a_schedule_and_the_old_shape_is_still_accepted() {
    let station = station();
    let old_images = station.put("old.png", 40);

    let new_shape = json!({
        "name": "Text and DCS", "area": "products",
        "satellites": ["goes-19", "goes-18"], "productTypes": ["emwin-text", "unhandled-dcs"],
        "statuses": [], "maxAge": { "value": 12, "unit": "hours" },
        "schedule": { "every": 30, "unit": "minutes" }
    });
    let (status, body) = station
        .send(Method::PUT, POLICY, Some(new_shape.clone()))
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["satellites"], json!(["goes-18", "goes-19"]));
    assert_eq!(body["productTypes"], json!(["emwin-text", "unhandled-dcs"]));
    assert_eq!(body["maxAge"], json!({ "value": 12, "unit": "hours" }));
    assert_eq!(body["schedule"], json!({ "every": 30, "unit": "minutes" }));
    assert_eq!(body["enabled"], false);
    assert!(body.get("maxAgeDays").is_none() && body.get("satellite").is_none());

    // Enable it through its preview, as always.
    let (_, preview) = station
        .send(Method::GET, &format!("{POLICY}/preview"), None)
        .await;
    let digest = preview["digest"].as_str().unwrap().to_owned();
    let (status, body) = station
        .send(
            Method::POST,
            &format!("{POLICY}/enable"),
            Some(json!({ "digest": digest })),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], true);

    // Only the schedule and the name changed: what it selects did not, so it stays enabled.
    let rescheduled = json!({
        "name": "Text and DCS, often", "area": "products",
        "satellites": ["goes-19", "goes-18"], "productTypes": ["unhandled-dcs", "emwin-text"],
        "maxAge": { "value": 12, "unit": "hours" }, "schedule": { "every": 1, "unit": "hours" }
    });
    let (status, body) = station.send(Method::PUT, POLICY, Some(rescheduled)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], true, "the schedule is not what it selects");
    assert_eq!(body["schedule"], json!({ "every": 1, "unit": "hours" }));

    // A change of status is a change of what it selects: disabled again.
    let with_status = json!({
        "name": "Text and DCS", "area": "products",
        "satellites": ["goes-19", "goes-18"], "productTypes": ["unhandled-dcs", "emwin-text"],
        "statuses": ["incomplete"], "maxAge": { "value": 12, "unit": "hours" }
    });
    let (status, body) = station.send(Method::PUT, POLICY, Some(with_status)).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["enabled"], false);
    assert!(
        body.get("schedule").is_none(),
        "a policy without a schedule has none"
    );

    // The shape before task 257 is accepted and written back in the new one.
    let old_shape = json!({
        "name": "Old", "area": "products", "satellite": "goes-19", "productType": "image",
        "maxAgeDays": 30
    });
    let (status, body) = station
        .send(
            Method::PUT,
            "/api/v1/storage/retention/policies/legacy",
            Some(old_shape),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["satellites"], json!(["goes-19"]));
    assert_eq!(body["productTypes"], json!(["image"]));
    assert_eq!(body["maxAge"], json!({ "value": 30, "unit": "days" }));
    assert!(body.get("maxAgeDays").is_none());
    let (_, preview) = station
        .send(
            Method::GET,
            "/api/v1/storage/retention/policies/legacy/preview",
            None,
        )
        .await;
    assert_eq!(preview["items"][0]["id"], old_images.as_str());

    // The bounds are the server's, at their field.
    for (entry, field) in [
        (
            json!({ "name": "B", "area": "all", "maxAge": { "value": 4, "unit": "minutes" } }),
            "storage.retentionPolicies.bad.maxAge",
        ),
        (
            json!({ "name": "B", "area": "all", "maxFiles": 1,
                    "schedule": { "every": 53, "unit": "weeks" } }),
            "storage.retentionPolicies.bad.schedule",
        ),
        (
            json!({ "name": "B", "area": "all", "maxFiles": 1, "statuses": ["in_progress"] }),
            "storage.retentionPolicies.bad.statuses",
        ),
    ] {
        let (status, body) = station
            .send(
                Method::PUT,
                "/api/v1/storage/retention/policies/bad",
                Some(entry),
            )
            .await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}");
        assert_eq!(body["error"]["fields"][0]["field"], field);
    }
}

/// Task 257: the form lists the types in the store and the types the plugin can deliver, grouped,
/// and never a type that cannot exist.
#[tokio::test(flavor = "multi_thread")]
async fn the_product_types_are_those_of_the_store_and_the_plugin() {
    let station = station();
    station.put_image("a.png", 3);
    station.put_image("b.png", 3);
    let (status, body) = station
        .send(Method::GET, "/api/v1/storage/retention/product-types", None)
        .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let items = body["items"].as_array().unwrap();
    let find = |name: &str| {
        items
            .iter()
            .find(|item| item["productType"] == name)
            .cloned()
    };
    // In the store, the index knows it as an image, and the plugin does not deliver it.
    let stored = find("image").unwrap();
    assert_eq!(
        (
            stored["count"].clone(),
            stored["group"].clone(),
            stored["deliverable"].clone()
        ),
        (json!(2), json!("images"), json!(false))
    );
    // Deliverable and not stored: offered with a count of zero, in its group.
    let text = find("emwin-text").unwrap();
    assert_eq!(
        (
            text["count"].clone(),
            text["group"].clone(),
            text["deliverable"].clone()
        ),
        (json!(0), json!("other"), json!(true))
    );
    assert_eq!(find("image-abi").unwrap()["group"], "images");
    assert!(find("not-a-type").is_none());
    let names: Vec<&str> = items
        .iter()
        .map(|item| item["productType"].as_str().unwrap())
        .collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    assert_eq!(names, sorted, "listed by name");
}

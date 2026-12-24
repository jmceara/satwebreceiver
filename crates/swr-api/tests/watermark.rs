// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests of the watermark editor resources (task 396, ADR-043): the preview of a draft on a
//! sample, the upload of the logo and its reading.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use base64::Engine as _;
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, Asset, AssetSource, ConfigServices, SystemStatus,
    WATERMARK_LOGO_PATH, WATERMARK_LOGO_UPLOAD_PATH, WATERMARK_PREVIEW_PATH, router,
};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_image_proc::Image;
use swr_storage::{ProductStore, StoreOptions};
use tower::ServiceExt;

const PNG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

struct Bench {
    dir: tempfile::TempDir,
    _threads: ThreadManager,
    _store: ProductStore,
    app: Router,
}

fn bench() -> Bench {
    let dir = tempfile::tempdir().unwrap();
    let threads = ThreadManager::new();
    let store =
        ProductStore::start_at(dir.path().join("products"), StoreOptions::new(64), &threads)
            .unwrap();
    let platform = Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "x86_64", None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    );
    let manager = Arc::new(ConfigManager::new(Settings::default(), EventBus::new()));
    let context = ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform,
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
    .with_rate_limits(swr_api::RateLimits::disabled())
    .with_config(ConfigServices::new(manager, None))
    .with_storage(store.clone(), dir.path().to_path_buf());
    Bench {
        dir,
        _threads: threads,
        _store: store,
        app: router(context),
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
}

async fn send(
    app: &Router,
    method: Method,
    path: &str,
    content_type: Option<&str>,
    body: Vec<u8>,
) -> Reply {
    let mut builder = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8787");
    if method != Method::GET {
        builder = builder.header(header::ORIGIN, "http://localhost:8787");
    }
    if let Some(content_type) = content_type {
        builder = builder.header(header::CONTENT_TYPE, content_type);
    }
    let response = app
        .clone()
        .oneshot(builder.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    Reply {
        status: parts.status,
        headers: parts.headers,
        bytes: axum::body::to_bytes(body, 8 << 20).await.unwrap().to_vec(),
    }
}

async fn preview(app: &Router, body: &Value) -> Reply {
    send(
        app,
        Method::POST,
        WATERMARK_PREVIEW_PATH,
        Some("application/json"),
        body.to_string().into_bytes(),
    )
    .await
}

async fn upload(app: &Router, content_type: &str, body: Vec<u8>) -> Reply {
    send(
        app,
        Method::POST,
        WATERMARK_LOGO_UPLOAD_PATH,
        Some(content_type),
        body,
    )
    .await
}

fn red_png(width: u32, height: u32) -> Vec<u8> {
    let samples = (0..width * height)
        .flat_map(|_| [255_u16, 0, 0, 255])
        .collect();
    swr_image::enhance::png::encode(&Image::new_color(width, height, 4, samples).unwrap(), None)
}

fn draft() -> Value {
    json!({
        "watermark": {
            "scope": "off",
            "text": { "content": "{station} {time}", "colour": "#ffffff", "opacity": 1.0 },
            "placement": { "x": 0.1, "y": 0.1, "width": 0.8, "height": 0.2 }
        },
        "shape": "16:9",
        "width": 480
    })
}

#[tokio::test]
async fn the_preview_draws_the_draft_on_each_shape_whatever_the_scope() {
    let bench = bench();
    for (shape, size) in [
        ("1:1", (400, 400)),
        ("16:9", (400, 225)),
        ("4:3", (400, 300)),
    ] {
        let mut body = draft();
        body["shape"] = json!(shape);
        body["width"] = json!(400);
        let reply = preview(&bench.app, &body).await;
        assert_eq!(reply.status, StatusCode::OK, "{shape}");
        let json = reply.json();
        assert_eq!(
            (
                json["width"].as_u64().unwrap(),
                json["height"].as_u64().unwrap()
            ),
            (size.0, size.1)
        );
        assert_eq!(json["mediaType"], "image/png");
        let png = base64::engine::general_purpose::STANDARD
            .decode(json["image"].as_str().unwrap())
            .unwrap();
        assert_eq!(png[..8], PNG);
        let bounds = &json["bounds"];
        assert!(bounds["width"].as_u64().unwrap() > 0 && bounds["height"].as_u64().unwrap() > 0);
        assert!(bounds["x"].as_u64().unwrap() + bounds["width"].as_u64().unwrap() <= size.0);
    }
    // The width is optional.
    let mut body = draft();
    body.as_object_mut().unwrap().remove("width");
    let json = preview(&bench.app, &body).await.json();
    assert_eq!(json["width"], 960);
    // Nothing was stored: the preview is not a save.
    assert!(!bench.dir.path().join("watermark").exists());
}

#[tokio::test]
async fn a_draft_the_rules_refuse_answers_with_the_field_problems_of_the_save() {
    let bench = bench();
    let problem = |reply: &Reply| -> Vec<String> {
        reply.json()["error"]["fields"]
            .as_array()
            .map(|fields| {
                fields
                    .iter()
                    .map(|f| f["field"].as_str().unwrap().to_owned())
                    .collect()
            })
            .unwrap_or_default()
    };
    let mut body = draft();
    body["watermark"]["text"]["colour"] = json!("white");
    let reply = preview(&bench.app, &body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(problem(&reply).contains(&"images.watermark.text.colour".to_owned()));

    // A mark that is on needs its text, even when the draft says the scope is off.
    let mut body = draft();
    body["watermark"]["text"]["content"] = json!("");
    let reply = preview(&bench.app, &body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(problem(&reply).contains(&"images.watermark.text.content".to_owned()));

    // A logo mode without a logo, and a logo that is not on this station.
    let mut body = draft();
    body["watermark"]["mode"] = json!("logo");
    assert_eq!(
        preview(&bench.app, &body).await.status,
        StatusCode::BAD_REQUEST
    );
    body["watermark"]["logo"] = json!({ "file": "logo-0123456789abcdef.png" });
    let reply = preview(&bench.app, &body).await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert!(problem(&reply).contains(&"images.watermark.logo.file".to_owned()));

    let mut body = draft();
    body["shape"] = json!("2:1");
    assert_eq!(
        preview(&bench.app, &body).await.status,
        StatusCode::BAD_REQUEST
    );
    for width in [10, 5000] {
        let mut body = draft();
        body["width"] = json!(width);
        assert_eq!(
            preview(&bench.app, &body).await.status,
            StatusCode::BAD_REQUEST,
            "{width}"
        );
    }
    let mut body = draft();
    body["extra"] = json!(1);
    assert_eq!(
        preview(&bench.app, &body).await.status,
        StatusCode::BAD_REQUEST
    );
    let mut body = draft();
    body["watermark"]["bogus"] = json!(1);
    assert_eq!(
        preview(&bench.app, &body).await.status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_logo_is_checked_stored_as_a_plain_png_and_read_back() {
    let bench = bench();
    let png = red_png(24, 12);
    let reply = upload(&bench.app, "image/png", png.clone()).await;
    assert_eq!(reply.status, StatusCode::OK);
    let json = reply.json();
    let file = json["file"].as_str().unwrap().to_owned();
    assert!(swr_config::is_watermark_logo_name(&file));
    assert_eq!(
        (json["width"].as_u64(), json["height"].as_u64()),
        (Some(24), Some(12))
    );
    // The same picture, the same name.
    let again = upload(&bench.app, "application/octet-stream", png).await;
    assert_eq!(again.json()["file"], file.as_str());

    let path = WATERMARK_LOGO_PATH.replace("{name}", &file);
    let read = send(&bench.app, Method::GET, &path, None, Vec::new()).await;
    assert_eq!(read.status, StatusCode::OK);
    assert_eq!(read.headers[header::CONTENT_TYPE], "image/png");
    assert_eq!(read.bytes[..8], PNG);
    // Another name is never a path.
    for name in [
        "logo-0123456789abcdef.png",
        "..%2Fconfig.json",
        "logo.png",
        "x",
    ] {
        let path = WATERMARK_LOGO_PATH.replace("{name}", name);
        let missing = send(&bench.app, Method::GET, &path, None, Vec::new()).await;
        assert_eq!(missing.status, StatusCode::NOT_FOUND, "{name}");
    }

    // The preview uses it, in the two modes that draw a logo.
    let mut body = draft();
    body["watermark"]["mode"] = json!("textAndLogo");
    body["watermark"]["logo"] = json!({ "file": file });
    assert_eq!(preview(&bench.app, &body).await.status, StatusCode::OK);
    body["watermark"]["mode"] = json!("logo");
    assert_eq!(preview(&bench.app, &body).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_picture_that_is_not_a_logo_is_refused_and_nothing_is_stored() {
    let bench = bench();
    let refused = |reply: &Reply, status: StatusCode| {
        assert_eq!(
            reply.status,
            status,
            "{}",
            String::from_utf8_lossy(&reply.bytes)
        );
    };
    refused(
        &upload(
            &bench.app,
            "image/png",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
        )
        .await,
        StatusCode::BAD_REQUEST,
    );
    refused(
        &upload(&bench.app, "image/png", red_png(24, 12)[..40].to_vec()).await,
        StatusCode::BAD_REQUEST,
    );
    refused(
        &upload(&bench.app, "image/svg+xml", b"<svg/>".to_vec()).await,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
    );
    refused(
        &upload(&bench.app, "application/json", b"{}".to_vec()).await,
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
    );
    refused(
        &upload(&bench.app, "image/png", Vec::new()).await,
        StatusCode::BAD_REQUEST,
    );
    refused(
        &upload(&bench.app, "image/png", vec![0; 2 * 1024 * 1024 + 1]).await,
        StatusCode::PAYLOAD_TOO_LARGE,
    );
    // 2049 pixels wide.
    refused(
        &upload(&bench.app, "image/png", red_png(2049, 1)).await,
        StatusCode::BAD_REQUEST,
    );
    let stored = std::fs::read_dir(bench.dir.path().join("watermark")).map_or(0, Iterator::count);
    assert_eq!(stored, 0);
}

#[tokio::test]
async fn the_directory_keeps_a_bounded_number_of_logos() {
    let bench = bench();
    for width in 1..=20 {
        let reply = upload(&bench.app, "image/png", red_png(width, 2)).await;
        assert_eq!(reply.status, StatusCode::OK);
    }
    let stored = std::fs::read_dir(bench.dir.path().join("watermark"))
        .unwrap()
        .count();
    assert!(stored <= swr_image::watermark::MAX_STORED_LOGOS, "{stored}");
}

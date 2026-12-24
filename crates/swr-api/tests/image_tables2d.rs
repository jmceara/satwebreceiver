// SPDX-License-Identifier: GPL-3.0-or-later

//! The two-dimensional false colour tables (task 105) through the API: the built-in tables with their
//! credits, the import of a PNG table and curve with its refusals, the listing and the removal.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, Response, StatusCode, header};
use serde_json::{Value, json};
use swr_api::{AccessPolicy, ApiContext, Asset, AssetSource, SystemStatus, router};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, StandardState, ThreadManager,
};
use swr_storage::db::{Database, DatabaseOptions};
use swr_storage::{ProductStore, StoreOptions};
use tower::ServiceExt;

const TABLES: &str = "/api/v1/image-tables-2d";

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

struct Station {
    dir: tempfile::TempDir,
    threads: ThreadManager,
    store: ProductStore,
    database: Database,
    app: Router,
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
    let store = ProductStore::start_at(
        dir.path().join("products"),
        StoreOptions {
            database: Some(database.clone()),
            ..StoreOptions::new(64)
        },
        &threads,
    )
    .unwrap();
    let app = router(context().with_storage(store.clone(), dir.path().to_path_buf()));
    Station {
        dir,
        threads,
        store,
        database,
        app,
    }
}

impl Station {
    fn stop(self) {
        let _ = self.store.shutdown(Duration::from_secs(5));
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for k in 0..4 {
            if k <= chunk.len() {
                out.push(char::from(A[((n >> (18 - 6 * k)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

fn colour_png(width: u32, height: u32) -> Vec<u8> {
    let cells = (0..width * height * 3)
        .map(|i| u16::try_from(i % 256).unwrap())
        .collect();
    let image = swr_image_proc::Image::new_color(width, height, 3, cells).unwrap();
    swr_image::enhance::png::encode_with(&image, "k", Some("v"))
}

fn curve_png() -> Vec<u8> {
    let image = swr_image_proc::Image::new(256, 1, 8, (0..256_u16).collect()).unwrap();
    swr_image::enhance::png::encode_with(&image, "k", Some("v"))
}

async fn send(app: &Router, method: Method, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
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
    let response: Response<Body> = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    )
}

#[tokio::test(flavor = "multi_thread")]
async fn the_built_in_tables_are_listed_with_their_credit() {
    let station = station();
    let (status, body) = send(&station.app, Method::GET, TABLES, None).await;
    assert_eq!(status, StatusCode::OK);
    let ids: Vec<&str> = body["builtin"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "wxstar",
            "wxstar-sat20",
            "usradioguy",
            "usradioguy-night",
            "usradioguy-natural",
            "usradioguy-day-night",
            "himawari9",
            "himawari9-night",
            "split-window"
        ]
    );
    // Task 380: the Himawari-9 tables name a curve for the rows and one for the columns, and every table of
    // the USRadioguy edition credits its authors and the repository.
    let tables = body["builtin"].as_array().unwrap();
    let find = |id: &str| tables.iter().find(|t| t["id"] == id).unwrap();
    assert_eq!(find("himawari9")["curve"], "himawari9-vs");
    assert_eq!(find("himawari9")["columnCurve"], "himawari9-ir");
    assert_eq!(find("wxstar")["columnCurve"], "");
    for id in [
        "usradioguy-night",
        "usradioguy-natural",
        "himawari9",
        "himawari9-night",
    ] {
        let credit = &find(id)["credit"];
        assert!(
            credit["author"]
                .as_str()
                .unwrap()
                .contains("Carl Reinemann")
        );
        assert!(
            credit["author"]
                .as_str()
                .unwrap()
                .contains("Pieter Noordhuis")
        );
        assert!(credit["license"].as_str().unwrap().contains("BSD-2-Clause"));
        assert_eq!(credit["url"], "https://github.com/creinemann/goestools");
    }
    for table in body["builtin"].as_array().unwrap() {
        assert!(
            table["credit"]["author"].as_str().unwrap().len() > 3,
            "{table}"
        );
        assert!(
            table["credit"]["url"]
                .as_str()
                .unwrap()
                .starts_with("https://")
        );
    }
    assert_eq!(body["imported"], json!([]));
    station.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_table_is_imported_listed_replaced_and_removed_and_a_bad_one_is_refused() {
    let station = station();
    let good = json!({"id": "my-table", "title": "My table",
        "tablePngBase64": base64(&colour_png(256, 256)), "curvePngBase64": base64(&curve_png())});
    let (status, body) = send(&station.app, Method::POST, TABLES, Some(good.clone())).await;
    assert_eq!(
        (status, body["id"].as_str(), body["hasCurve"].as_bool()),
        (StatusCode::CREATED, Some("my-table"), Some(true))
    );
    assert!(
        station
            .dir
            .path()
            .join("image-tables-2d/my-table.rgb")
            .is_file()
    );

    let (_, list) = send(&station.app, Method::GET, TABLES, None).await;
    assert_eq!(list["imported"][0]["id"], "my-table");

    // The same identifier again is a conflict unless it is replaced; a built-in one never.
    let (status, body) = send(&station.app, Method::POST, TABLES, Some(good.clone())).await;
    assert_eq!(status, StatusCode::CONFLICT, "{body}");
    let mut again = good.clone();
    again["replace"] = json!(true);
    assert_eq!(
        send(&station.app, Method::POST, TABLES, Some(again))
            .await
            .0,
        StatusCode::CREATED
    );
    let mut builtin = good.clone();
    builtin["id"] = json!("wxstar");
    builtin["replace"] = json!(true);
    assert_eq!(
        send(&station.app, Method::POST, TABLES, Some(builtin))
            .await
            .0,
        StatusCode::CONFLICT
    );

    // A refusal names the field and stores nothing.
    for (patch, field) in [
        (
            json!({"tablePngBase64": base64(&colour_png(255, 256))}),
            "tablePngBase64",
        ),
        (
            json!({"tablePngBase64": base64(b"not a png")}),
            "tablePngBase64",
        ),
        (json!({"tablePngBase64": "***"}), "tablePngBase64"),
        (
            json!({"curvePngBase64": base64(&colour_png(256, 256))}),
            "curvePngBase64",
        ),
        (json!({"id": "Bad Id"}), "id"),
        (json!({"title": " "}), "title"),
    ] {
        let mut request = json!({"id": "other", "title": "t",
            "tablePngBase64": base64(&colour_png(256, 256))});
        for (key, value) in patch.as_object().unwrap() {
            request[key] = value.clone();
        }
        let (status, body) = send(&station.app, Method::POST, TABLES, Some(request)).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{field}: {body}");
        assert!(body.to_string().contains(field), "{field}: {body}");
    }
    assert!(
        !station
            .dir
            .path()
            .join("image-tables-2d/other.rgb")
            .exists()
    );

    let uri = format!("{TABLES}/my-table");
    assert_eq!(
        send(&station.app, Method::DELETE, &uri, None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        send(&station.app, Method::DELETE, &uri, None).await.0,
        StatusCode::NOT_FOUND
    );
    station.stop();
}

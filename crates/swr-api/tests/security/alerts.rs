// SPDX-License-Identifier: GPL-3.0-or-later

//! The alert resources (task 315) behind authentication: every endpoint against every role, the
//! filters and the paging, the acknowledgment (who and when, idempotent, a stranger's identifier)
//! and that no answer carries a secret. The endpoint matrix (`matrix.rs`) covers the same routes
//! for the callers without a session.

use std::time::{Duration, SystemTime};

use axum::http::{Method, StatusCode};
use serde_json::Value;
use swr_core::{EventBus, ThreadManager};
use swr_storage::alerts::{self, AlertState, AlertUpdate, Bounds, Step};
use swr_storage::db::{Database, DatabaseOptions};

use crate::common::{PASSWORD, Station, call, parse};

fn update(id: &str, rule: &str, source: &str, severity: &str, age: u64, step: Step) -> AlertUpdate {
    let raised = SystemTime::now() - Duration::from_secs(age);
    AlertUpdate {
        id: id.to_owned(),
        rule: rule.to_owned(),
        source: source.to_owned(),
        condition: "active".to_owned(),
        threshold: None,
        severity: severity.to_owned(),
        subjects: vec!["rtlsdr:one".to_owned()],
        subject_count: 1,
        value: None,
        occurrences: 0,
        since: raised,
        raised,
        step,
    }
}

struct Fixture {
    station: Station,
    database: Database,
    threads: ThreadManager,
    _dir: tempfile::TempDir,
}

impl Fixture {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        let now = SystemTime::now();
        alerts::record_blocking(
            &database,
            &[
                update("r1-1", "lost", "device.disconnected", "critical", 300, Step::Raised),
                update("r1-2", "pipe", "pipeline.error", "warning", 200, Step::Raised),
                update(
                    "r1-2",
                    "pipe",
                    "pipeline.error",
                    "warning",
                    200,
                    Step::Ended(AlertState::Resolved, now - Duration::from_secs(100)),
                ),
                update("r1-3", "config", "configuration.changed", "information", 100, Step::Raised),
                update(
                    "r1-3",
                    "config",
                    "configuration.changed",
                    "information",
                    100,
                    Step::Ended(AlertState::Withdrawn, now - Duration::from_secs(50)),
                ),
            ],
            Bounds::default(),
            now,
        )
        .unwrap();
        let handle = database.clone();
        let station = Station::start_with(move |context| context.with_alerts(handle, EventBus::new())).await;
        Self {
            station,
            database,
            threads,
            _dir: dir,
        }
    }

    async fn get(&self, cookie: Option<&str>, path: &str) -> (StatusCode, Value) {
        let reply = call(&self.station.app, Method::GET, path, None, cookie).await;
        (reply.status, parse(&reply))
    }

    async fn post(&self, cookie: Option<&str>, path: &str) -> (StatusCode, Value) {
        let reply = call(&self.station.app, Method::POST, path, Some("{}".to_owned()), cookie).await;
        (reply.status, parse(&reply))
    }

    fn stop(self) {
        drop(self.station);
        let _ = self.database.shutdown(Duration::from_secs(5));
        let _ = self.threads.shutdown(Duration::from_secs(5));
    }
}

const READS: [&str; 4] = [
    "/api/v1/alerts",
    "/api/v1/alerts/rules",
    "/api/v1/alerts/count",
    "/api/v1/alerts/r1-1",
];

#[tokio::test(flavor = "multi_thread")]
async fn every_endpoint_obeys_its_permission_for_every_role() {
    let f = Fixture::start().await;
    let s = &f.station;
    for path in READS {
        // Reading needs `alerts.view`: every role has it; nobody without a session does.
        assert_eq!(f.get(None, path).await.0, StatusCode::UNAUTHORIZED, "{path}");
        for cookie in [&s.viewer, &s.operator, &s.admin] {
            assert_eq!(f.get(Some(cookie), path).await.0, StatusCode::OK, "{path}");
        }
    }
    // Acknowledging needs `alerts.acknowledge`: the operator and the administrator.
    let ack = "/api/v1/alerts/r1-1/acknowledge";
    assert_eq!(f.post(None, ack).await.0, StatusCode::UNAUTHORIZED);
    let (status, body) = f.post(Some(&s.viewer), ack).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["error"]["code"], "auth.forbidden");
    assert_eq!(f.post(Some(&s.operator), ack).await.0, StatusCode::OK);
    assert_eq!(f.post(Some(&s.admin), ack).await.0, StatusCode::OK);
    f.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn the_history_filters_and_pages() {
    let f = Fixture::start().await;
    let v = f.station.viewer.clone();
    let ids = |body: &Value| -> Vec<String> {
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["id"].as_str().unwrap().to_owned())
            .collect()
    };
    let (_, all) = f.get(Some(&v), "/api/v1/alerts").await;
    assert_eq!(all["total"], 3);
    // Last raised first.
    assert_eq!(ids(&all), ["r1-3", "r1-2", "r1-1"]);
    for (query, expected) in [
        ("state=active", vec!["r1-1"]),
        ("state=resolved", vec!["r1-2"]),
        ("state=withdrawn", vec!["r1-3"]),
        ("severity=critical", vec!["r1-1"]),
        ("source=pipeline.error", vec!["r1-2"]),
        ("rule=config", vec!["r1-3"]),
        ("acknowledged=true", vec![]),
        ("acknowledged=false", vec!["r1-3", "r1-2", "r1-1"]),
    ] {
        let (status, body) = f.get(Some(&v), &format!("/api/v1/alerts?{query}")).await;
        assert_eq!(status, StatusCode::OK, "{query}");
        assert_eq!(ids(&body), expected, "{query}");
        assert_eq!(body["total"], expected.len(), "{query}");
    }
    let (_, page) = f.get(Some(&v), "/api/v1/alerts?limit=1&offset=1").await;
    assert_eq!(ids(&page), ["r1-2"]);
    assert_eq!((page["total"].as_u64(), page["limit"].as_u64(), page["offset"].as_u64()), (Some(3), Some(1), Some(1)));
    for bad in ["limit=0", "limit=501", "state=gone", "severity=loud", "source=x", "from=now", "unknown=1"] {
        let (status, body) = f.get(Some(&v), &format!("/api/v1/alerts?{bad}")).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{bad}");
        assert_eq!(body["error"]["code"], "alert.invalid_query", "{bad}");
    }
    let (_, count) = f.get(Some(&v), "/api/v1/alerts/count").await;
    assert_eq!(count["active"], 1);
    f.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn acknowledgment_records_who_and_when_and_is_idempotent() {
    let f = Fixture::start().await;
    let (operator, admin) = (f.station.operator.clone(), f.station.admin.clone());
    let ack = "/api/v1/alerts/r1-1/acknowledge";
    let (status, first) = f.post(Some(&operator), ack).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(first["changed"], true);
    assert_eq!(first["alert"]["acknowledged"]["by"], "operator");
    let at = first["alert"]["acknowledged"]["at"].clone();
    assert!(at.as_str().unwrap().ends_with('Z'));
    // A second acknowledgment, by another user, changes nothing: the first stays.
    let (status, second) = f.post(Some(&admin), ack).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(second["changed"], false);
    assert_eq!(second["alert"]["acknowledged"]["by"], "operator");
    assert_eq!(second["alert"]["acknowledged"]["at"], at);
    // An ended alert can be acknowledged too; the history shows it.
    assert_eq!(f.post(Some(&operator), "/api/v1/alerts/r1-2/acknowledge").await.0, StatusCode::OK);
    let (_, body) = f.get(Some(&operator), "/api/v1/alerts?acknowledged=true").await;
    assert_eq!(body["total"], 2);
    let (status, body) = f.post(Some(&operator), "/api/v1/alerts/nothing/acknowledge").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "alert.not_found");
    let (status, body) = f.post(Some(&operator), "/api/v1/alerts/a.b/acknowledge").await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "alert.invalid_identifier");
    f.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_show_the_configuration_and_that_every_source_is_read() {
    let f = Fixture::start().await;
    let (status, body) = f.get(Some(&f.station.viewer.clone()), "/api/v1/alerts/rules").await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert!(!items.is_empty());
    let status_of = |source: &str| {
        items
            .iter()
            .find(|r| r["source"] == source)
            .map(|r| r["status"].as_str().unwrap().to_owned())
    };
    assert_eq!(status_of("device.disconnected").as_deref(), Some("available"));
    // Every source is read since task 314.
    assert_eq!(status_of("system.temperature").as_deref(), Some("available"));
    assert!(body["noise"]["repeatIntervalMinutes"].is_number());
    assert!(body["revision"].is_number());
    f.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn no_answer_carries_a_secret() {
    let f = Fixture::start().await;
    let o = f.station.operator.clone();
    let mut texts = Vec::new();
    for path in READS {
        texts.push(call(&f.station.app, Method::GET, path, None, Some(&o)).await);
    }
    texts.push(call(&f.station.app, Method::POST, "/api/v1/alerts/r1-1/acknowledge", Some("{}".into()), Some(&o)).await);
    for reply in texts {
        let text = String::from_utf8_lossy(&reply.body).to_lowercase();
        assert!(!text.contains(&PASSWORD.to_lowercase()));
        for word in ["password", "secret", "token", "swr_session"] {
            assert!(!text.contains(word), "{word}");
        }
    }
    f.stop();
}

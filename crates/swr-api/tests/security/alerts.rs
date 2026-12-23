// SPDX-License-Identifier: GPL-3.0-or-later

//! The alert resources (task 315) behind authentication: every endpoint against every role, the
//! filters and the paging, the acknowledgment (who and when, idempotent, a stranger's identifier)
//! and that no answer carries a secret. The endpoint matrix (`matrix.rs`) covers the same routes
//! for the callers without a session.

use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use axum::http::{Method, StatusCode};
use serde_json::Value;
use swr_alert::delivery::{Channel, ChannelStatus, DeliveryError, Outcome};
use swr_api::{AlertDelivery, TestRefused};
use swr_auth::AuthError;
use swr_core::{EventBus, Sensitive, ThreadManager};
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

/// Channels without a network: a test fails with a status, and the secret is kept to be seen.
#[derive(Default)]
struct Channels {
    secret: Mutex<Option<String>>,
    unconfigured: Mutex<bool>,
}

impl AlertDelivery for Channels {
    fn status(&self, _: Channel) -> ChannelStatus {
        ChannelStatus {
            configured: true,
            secret_set: Some(self.secret.lock().unwrap().is_some()),
            failed: 2,
            ..ChannelStatus::default()
        }
    }

    fn test(&self, _: Channel) -> Result<Outcome, TestRefused> {
        if *self.unconfigured.lock().unwrap() {
            return Err(TestRefused::NotConfigured);
        }
        Ok(Outcome {
            at: SystemTime::now(),
            attempts: 1,
            test: true,
            error: Some(DeliveryError::ServerFailed(503)),
        })
    }

    fn set_secret(&self, _: Channel, secret: Option<Sensitive<String>>) -> Result<(), AuthError> {
        *self.secret.lock().unwrap() = secret.map(|s| s.expose().clone());
        Ok(())
    }
}

struct Fixture {
    station: Station,
    channels: Arc<Channels>,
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
                update(
                    "r1-1",
                    "lost",
                    "device.disconnected",
                    "critical",
                    300,
                    Step::Raised,
                ),
                update(
                    "r1-2",
                    "pipe",
                    "pipeline.error",
                    "warning",
                    200,
                    Step::Raised,
                ),
                update(
                    "r1-2",
                    "pipe",
                    "pipeline.error",
                    "warning",
                    200,
                    Step::Ended(AlertState::Resolved, now - Duration::from_secs(100)),
                ),
                update(
                    "r1-3",
                    "config",
                    "configuration.changed",
                    "information",
                    100,
                    Step::Raised,
                ),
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
        let channels = Arc::new(Channels::default());
        let delivery = Arc::clone(&channels);
        let station = Station::start_with(move |context| {
            context
                .with_alerts(handle, EventBus::new())
                .with_alert_delivery(delivery)
        })
        .await;
        Self {
            station,
            channels,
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
        let reply = call(
            &self.station.app,
            Method::POST,
            path,
            Some("{}".to_owned()),
            cookie,
        )
        .await;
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
        assert_eq!(
            f.get(None, path).await.0,
            StatusCode::UNAUTHORIZED,
            "{path}"
        );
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
    assert_eq!(
        (
            page["total"].as_u64(),
            page["limit"].as_u64(),
            page["offset"].as_u64()
        ),
        (Some(3), Some(1), Some(1))
    );
    for bad in [
        "limit=0",
        "limit=501",
        "state=gone",
        "severity=loud",
        "source=x",
        "from=now",
        "unknown=1",
    ] {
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
    assert_eq!(
        f.post(Some(&operator), "/api/v1/alerts/r1-2/acknowledge")
            .await
            .0,
        StatusCode::OK
    );
    let (_, body) = f
        .get(Some(&operator), "/api/v1/alerts?acknowledged=true")
        .await;
    assert_eq!(body["total"], 2);
    let (status, body) = f
        .post(Some(&operator), "/api/v1/alerts/nothing/acknowledge")
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "alert.not_found");
    let (status, body) = f
        .post(Some(&operator), "/api/v1/alerts/a.b/acknowledge")
        .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(body["error"]["code"], "alert.invalid_identifier");
    f.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_show_the_configuration_and_that_every_source_is_read() {
    let f = Fixture::start().await;
    let (status, body) = f
        .get(Some(&f.station.viewer.clone()), "/api/v1/alerts/rules")
        .await;
    assert_eq!(status, StatusCode::OK);
    let items = body["items"].as_array().unwrap();
    assert!(!items.is_empty());
    let status_of = |source: &str| {
        items
            .iter()
            .find(|r| r["source"] == source)
            .map(|r| r["status"].as_str().unwrap().to_owned())
    };
    assert_eq!(
        status_of("device.disconnected").as_deref(),
        Some("available")
    );
    // Every source is read since task 314.
    assert_eq!(
        status_of("system.temperature").as_deref(),
        Some("available")
    );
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
    texts.push(
        call(
            &f.station.app,
            Method::POST,
            "/api/v1/alerts/r1-1/acknowledge",
            Some("{}".into()),
            Some(&o),
        )
        .await,
    );
    for reply in texts {
        let text = String::from_utf8_lossy(&reply.body).to_lowercase();
        assert!(!text.contains(&PASSWORD.to_lowercase()));
        for word in ["password", "secret", "token", "swr_session"] {
            assert!(!text.contains(word), "{word}");
        }
    }
    f.stop();
}

const CHANNELS: &str = "/api/v1/alerts/channels";

#[tokio::test(flavor = "multi_thread")]
async fn the_channels_are_for_the_administrator_and_the_secret_is_write_only() {
    const SECRET: &str = "Bearer canary-channel-77ab";
    let f = Fixture::start().await;
    let s = &f.station;
    let secret_path = format!("{CHANNELS}/webhook/secret");
    let test_path = format!("{CHANNELS}/webhook/test");
    let body = serde_json::json!({ "secret": SECRET }).to_string();
    for (cookie, expected) in [
        (None, StatusCode::UNAUTHORIZED),
        (Some(s.viewer.as_str()), StatusCode::FORBIDDEN),
        (Some(s.operator.as_str()), StatusCode::FORBIDDEN),
    ] {
        for (method, path) in [
            (Method::GET, CHANNELS),
            (Method::POST, test_path.as_str()),
            (Method::PUT, secret_path.as_str()),
            (Method::DELETE, secret_path.as_str()),
        ] {
            let sent = (method != Method::GET).then(|| body.clone());
            let reply = call(&s.app, method.clone(), path, sent, cookie).await;
            assert_eq!(reply.status, expected, "{method} {path}");
        }
    }
    assert!(f.channels.secret.lock().unwrap().is_none());

    let admin = Some(s.admin.as_str());
    let reply = call(&s.app, Method::PUT, &secret_path, Some(body), admin).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        parse(&reply),
        serde_json::json!({ "channel": "webhook", "secretSet": true })
    );
    assert_eq!(f.channels.secret.lock().unwrap().as_deref(), Some(SECRET));
    let list = call(&s.app, Method::GET, CHANNELS, None, admin).await;
    assert_eq!(list.status, StatusCode::OK);
    let item = parse(&list)["items"][0].clone();
    assert_eq!(
        (&item["secretSet"], &item["failed"]),
        (&true.into(), &2.into())
    );
    assert!(!list.text().contains("canary-channel"));

    // A refused secret is not repeated, and the one before stays.
    for bad in ["", " canary-channel-x", "canary-channel\r\nHost: x"] {
        let body = serde_json::json!({ "secret": bad }).to_string();
        let reply = call(&s.app, Method::PUT, &secret_path, Some(body), admin).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(parse(&reply)["error"]["code"], "alert.invalid_secret");
        assert!(!reply.text().contains("canary-channel"));
    }
    assert_eq!(f.channels.secret.lock().unwrap().as_deref(), Some(SECRET));
    let reply = call(&s.app, Method::DELETE, &secret_path, None, admin).await;
    assert_eq!(parse(&reply)["secretSet"], false);
    assert!(f.channels.secret.lock().unwrap().is_none());

    // The change is in the security log, without the secret.
    let logs = crate::common::logging();
    let entries = format!("{:?}", logs.handle.buffer().latest(500));
    assert!(entries.contains("the secret of an alert channel was set"));
    assert!(!entries.contains("canary-channel"));
    f.stop();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_test_answers_how_it_ended_and_an_unknown_channel_is_not_found() {
    let f = Fixture::start().await;
    let admin = f.station.admin.clone();
    let path = format!("{CHANNELS}/webhook/test");
    let (status, body) = f.post(Some(&admin), &path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        (&body["delivered"], &body["test"]),
        (&false.into(), &true.into())
    );
    assert_eq!(
        (&body["error"], &body["status"]),
        (&"server_failed".into(), &503.into())
    );
    *f.channels.unconfigured.lock().unwrap() = true;
    let (status, body) = f.post(Some(&admin), &path).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["error"]["code"], "alert.channel_not_configured");
    let (status, body) = f
        .post(Some(&admin), &format!("{CHANNELS}/pigeon/test"))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(body["error"]["code"], "alert.channel_not_found");
    f.stop();
}

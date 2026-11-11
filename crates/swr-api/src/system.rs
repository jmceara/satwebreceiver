// SPDX-License-Identifier: GPL-3.0-or-later

//! The shared context of the handlers and the system information endpoint
//! (`GET /api/v1/system/info`).

use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant, SystemTime};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_core::{BuildInfo, PlatformInfo, StandardState};

use crate::access::AccessPolicy;
use crate::assets::AssetSource;
use crate::limits::ApiLimits;
use crate::response::json_response;

/// Source of the time elapsed since the application started. Monotonic, so a change of the wall
/// clock never shows as a negative or jumping uptime.
pub trait Clock: Send + Sync {
    /// Time elapsed since the application started.
    fn uptime(&self) -> Duration;
}

/// The real clock: counts from the moment it is created.
#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    started: Instant,
}

impl SystemClock {
    /// A clock that starts counting now.
    #[must_use]
    pub fn start() -> Self {
        Self {
            started: Instant::now(),
        }
    }
}

impl Clock for SystemClock {
    fn uptime(&self) -> Duration {
        self.started.elapsed()
    }
}

/// The state of the system as the API reports it, shared with the code that changes it.
///
/// Only the state of the system as a whole lives here; modules report their own states.
#[derive(Debug, Clone)]
pub struct SystemStatus {
    inner: Arc<RwLock<StatusValue>>,
}

#[derive(Debug, Clone)]
struct StatusValue {
    state: StandardState,
    since: SystemTime,
}

impl SystemStatus {
    /// A status in `state` since `since`.
    #[must_use]
    pub fn new(state: StandardState, since: SystemTime) -> Self {
        Self {
            inner: Arc::new(RwLock::new(StatusValue { state, since })),
        }
    }

    /// Changes the state; `since` is the moment of the change.
    pub fn set(&self, state: StandardState, since: SystemTime) {
        if let Ok(mut value) = self.inner.write() {
            *value = StatusValue { state, since };
        }
    }

    /// The current state and the moment it was entered.
    #[must_use]
    pub fn get(&self) -> (StandardState, SystemTime) {
        self.inner.read().map_or_else(
            |poisoned| {
                let value = poisoned.into_inner();
                (value.state.clone(), value.since)
            },
            |value| (value.state.clone(), value.since),
        )
    }
}

/// Everything the handlers need. Cheap to clone.
#[derive(Clone)]
pub struct ApiContext {
    inner: Arc<Inner>,
}

#[derive(Clone)]
struct Inner {
    build: BuildInfo,
    platform: PlatformInfo,
    status: SystemStatus,
    clock: Arc<dyn Clock>,
    started_at: SystemTime,
    assets: Arc<dyn AssetSource>,
    access: AccessPolicy,
    limits: ApiLimits,
}

impl ApiContext {
    /// Creates the context. `platform` is read once at startup
    /// ([`PlatformInfo::detect`]); handlers never read the operating system.
    #[must_use]
    pub fn new(
        build: BuildInfo,
        platform: PlatformInfo,
        status: SystemStatus,
        started_at: SystemTime,
        assets: Arc<dyn AssetSource>,
        access: AccessPolicy,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                build,
                platform,
                status,
                clock: Arc::new(SystemClock::start()),
                started_at,
                assets,
                access,
                limits: ApiLimits::default(),
            }),
        }
    }

    /// The same context with another clock (tests).
    #[must_use]
    pub fn with_clock(self, clock: Arc<dyn Clock>) -> Self {
        self.rebuild(|inner| inner.clock = clock)
    }

    /// The same context with other limits.
    #[must_use]
    pub fn with_limits(self, limits: ApiLimits) -> Self {
        self.rebuild(|inner| inner.limits = limits)
    }

    fn rebuild(self, change: impl FnOnce(&mut Inner)) -> Self {
        let mut inner = (*self.inner).clone();
        change(&mut inner);
        Self {
            inner: Arc::new(inner),
        }
    }

    /// The state of the system.
    #[must_use]
    pub fn status(&self) -> &SystemStatus {
        &self.inner.status
    }

    pub(crate) fn limits(&self) -> &ApiLimits {
        &self.inner.limits
    }

    pub(crate) fn access(&self) -> &AccessPolicy {
        &self.inner.access
    }

    pub(crate) fn assets(&self) -> &dyn AssetSource {
        self.inner.assets.as_ref()
    }
}

/// Formats a time as RFC 3339 in UTC with millisecond precision and a `Z`
/// (`2026-11-10T14:03:07.120Z`).
#[must_use]
pub fn format_time(time: SystemTime) -> String {
    let moment = time::OffsetDateTime::from(time);
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        moment.year(),
        u8::from(moment.month()),
        moment.day(),
        moment.hour(),
        moment.minute(),
        moment.second(),
        moment.millisecond()
    )
}

/// Body of `GET /api/v1/system/info`. Values that cannot be determined are `null`.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemInfo {
    name: &'static str,
    version: &'static str,
    build: BuildBody,
    state: StateBody,
    start_time: String,
    uptime_seconds: u64,
    os: OsBody,
    architecture: &'static str,
    hardware_model: Option<String>,
}

#[derive(Debug, Serialize)]
struct BuildBody {
    number: u64,
    revision: &'static str,
    kind: &'static str,
}

#[derive(Debug, Serialize)]
struct StateBody {
    state: &'static str,
    reason: Option<ReasonBody>,
    since: String,
}

#[derive(Debug, Serialize)]
struct ReasonBody {
    code: String,
    message: String,
}

#[derive(Debug, Serialize)]
struct OsBody {
    name: Option<String>,
    version: Option<String>,
}

impl ApiContext {
    /// The system information at this moment.
    #[must_use]
    pub fn system_info(&self) -> SystemInfo {
        let inner = &*self.inner;
        let (state, since) = inner.status.get();
        SystemInfo {
            name: swr_core::APP_NAME,
            version: inner.build.semver(),
            build: BuildBody {
                number: inner.build.build(),
                revision: inner.build.revision(),
                kind: inner.build.kind().name(),
            },
            state: StateBody {
                state: state.name(),
                reason: state.reason().map(|reason| ReasonBody {
                    code: reason.code().to_owned(),
                    message: reason.message().to_owned(),
                }),
                since: format_time(since),
            },
            start_time: format_time(inner.started_at),
            uptime_seconds: inner.clock.uptime().as_secs(),
            os: OsBody {
                name: inner.platform.os_name().map(str::to_owned),
                version: inner.platform.os_version().map(str::to_owned),
            },
            architecture: inner.platform.architecture(),
            hardware_model: inner.platform.hardware_model().map(str::to_owned),
        }
    }
}

/// `GET /api/v1/system/info`: public while authentication does not exist.
pub(crate) async fn system_info(State(context): State<ApiContext>) -> Response {
    json_response(StatusCode::OK, &context.system_info())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::UNIX_EPOCH;

    #[test]
    fn times_are_rfc_3339_utc_with_milliseconds() {
        assert_eq!(format_time(UNIX_EPOCH), "1970-01-01T00:00:00.000Z");
        let time = UNIX_EPOCH + Duration::from_millis(1_762_783_387_120);
        assert_eq!(format_time(time), "2025-11-10T14:03:07.120Z");
        let sub_millisecond = UNIX_EPOCH + Duration::new(1, 999_999);
        assert_eq!(format_time(sub_millisecond), "1970-01-01T00:00:01.000Z");
    }

    #[test]
    fn status_can_be_changed_and_read_back() {
        let status = SystemStatus::new(StandardState::Initializing, UNIX_EPOCH);
        assert_eq!(status.get().0, StandardState::Initializing);
        let later = UNIX_EPOCH + Duration::from_secs(5);
        status.set(StandardState::Running, later);
        assert_eq!(status.get(), (StandardState::Running, later));
    }

    #[test]
    fn system_clock_counts_from_creation() {
        let clock = SystemClock::start();
        std::thread::sleep(Duration::from_millis(20));
        assert!(clock.uptime() >= Duration::from_millis(20));
    }
}

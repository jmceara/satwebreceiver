// SPDX-License-Identifier: GPL-3.0-or-later

//! The SDR device resources (task 204): the detected devices and their capabilities, the
//! operator's rescan and the `sdr.devices` channel. Read-only apart from the rescan and the
//! capability probe, which open nothing that is in use; the detail, the status and the commands
//! of a device (connect, disconnect, settings) are task 159 (`control`, `status`).
//!
//! Everything that can wait for a driver or a device runs in the blocking pool, never on a
//! runtime worker, and never on an acquisition thread: the answers come from the snapshot the
//! device manager keeps and from its worker queues.

pub(crate) mod body;
mod control;
mod live;
mod publish;
mod quality;
mod remote;
mod rescan;
mod spectrum;
mod status;

use std::time::{Duration, SystemTime};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_device::{ConnectionError, ConnectionManager, DeviceId, Lifecycle};

use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

use body::{CapabilitiesAnswer, ListBody, ListSources, Source, list_body};
pub use control::{
    SDR_CONNECT_PATH, SDR_DEVICE_PATH, SDR_DISCONNECT_PATH, SDR_SETTINGS_PATH, SDR_STATUS_PATH,
};
pub(crate) use control::{connect, detail, disconnect, settings, status as status_get};
pub(crate) use publish::publish;
pub use quality::SDR_SIGNAL_QUALITY_PATH;
pub(crate) use quality::{delete as quality_delete, get as quality_get, put as quality_put};
pub use remote::SDR_REMOTE_TEST_PATH;
pub(crate) use remote::test as remote_test;
pub use rescan::DEFAULT_MIN_RESCAN_INTERVAL;
use rescan::RescanGuard;
pub use spectrum::SDR_SPECTRUM_PATH;
pub(crate) use spectrum::{get as spectrum_get, put as spectrum_put};
pub use status::live_setting_values;
pub(crate) use status::publish as publish_status;

/// Path of the device list.
pub const SDR_DEVICES_PATH: &str = "/api/v1/sdr/devices";
/// Path of the operator's rescan.
pub const SDR_RESCAN_PATH: &str = "/api/v1/sdr/devices/rescan";
/// Path of the capabilities of one device, with its identifier in the middle segment.
pub const SDR_CAPABILITIES_PATH: &str = "/api/v1/sdr/devices/{id}/capabilities";
/// Path of the capability probe of one device, with its identifier in the middle segment.
pub const SDR_PROBE_PATH: &str = "/api/v1/sdr/devices/{id}/probe";

/// Longest identifier accepted in a path, in bytes (the limit of a configuration key).
const MAX_ID: usize = 256;

/// What the SDR resources serve: connection management (which holds the device manager) and the
/// guard of the operator's rescan. Cheap to clone.
#[derive(Clone, Debug)]
pub struct SdrServices {
    connections: ConnectionManager,
    rescan: RescanGuard,
}

impl SdrServices {
    /// The resources over this connection management, with the default rescan interval.
    #[must_use]
    pub fn new(connections: ConnectionManager) -> Self {
        Self {
            connections,
            rescan: RescanGuard::new(DEFAULT_MIN_RESCAN_INTERVAL),
        }
    }

    /// The same with another shortest interval between two rescans of the operator.
    #[must_use]
    pub fn with_min_rescan_interval(mut self, interval: Duration) -> Self {
        self.rescan = RescanGuard::new(interval);
        self
    }

    pub(crate) fn connections(&self) -> &ConnectionManager {
        &self.connections
    }
}

fn services(context: &ApiContext) -> Result<&SdrServices, ApiFailure> {
    context
        .sdr()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

fn failure(error: ConnectionError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::from(error))
}

fn internal<E>(_: E) -> ApiFailure {
    ApiFailure::api(ApiError::Internal)
}

/// The gain the device `id` reports as applied, as compact JSON (`settings.gain` of its status);
/// `None` without the services, for an identifier that is not well formed, or while the device is
/// not open or was never configured. Read from the last status snapshot: never waits for the
/// device.
pub(crate) fn applied_gain(context: &ApiContext, id: &str) -> Option<String> {
    let id = (id.len() <= MAX_ID)
        .then(|| DeviceId::parse(id))
        .flatten()?;
    status::applied_gain(context.sdr()?.connections(), &id)
}

/// The identifier of a path segment. A syntactically invalid identifier names no device.
fn device_id(text: &str) -> Result<DeviceId, ApiFailure> {
    (text.len() <= MAX_ID)
        .then(|| DeviceId::parse(text))
        .flatten()
        .ok_or_else(|| failure(ConnectionError::NotListed))
}

/// The list as it is now.
pub(crate) fn current_list(context: &ApiContext, services: &SdrServices) -> ListBody {
    let connections = services.connections();
    let list = connections.devices().list();
    let configured = context.configured_devices();
    let pipelines = context
        .pipelines()
        .map(swr_pipeline::InstanceManager::views)
        .unwrap_or_default();
    list_body(
        &list,
        connections.devices().settings().scan_interval.as_secs(),
        &ListSources {
            connections,
            configured: &configured,
            pipelines: &pipelines,
        },
    )
}

/// `GET /api/v1/sdr/devices`: the detected devices with their availability, and the configured
/// devices that are not detected, marked `disconnected`. Reads the snapshot of the device manager:
/// it never waits for a scan or a device.
pub(crate) async fn list(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let body = tokio::task::spawn_blocking(move || current_list(&context, &services))
        .await
        .map_err(internal)?;
    Ok(json_response(StatusCode::OK, &body))
}

/// A device the answer can be about: detected, or configured.
fn known(context: &ApiContext, services: &SdrServices, id: &DeviceId) -> bool {
    services.connections().devices().list().device(id).is_some()
        || context.configured_devices().contains_key(id.as_str())
}

/// The capabilities of a device from where they are: the open device, else the last read.
fn read_capabilities(connections: &ConnectionManager, id: &DeviceId) -> CapabilitiesAnswer {
    let open = connections
        .state(id)
        .is_some_and(|s| matches!(s.lifecycle, Lifecycle::Connected | Lifecycle::Streaming));
    if open {
        // The open device answers through its worker; when it does not, what was last read is
        // still the best known (and is labeled as such).
        if let Ok(live) = connections.capabilities(id) {
            return CapabilitiesAnswer::new(id, Source::Live, Some((&live, SystemTime::now())));
        }
    }
    match connections.cached_capabilities(id) {
        Some(cached) => CapabilitiesAnswer::new(
            id,
            Source::LastKnown,
            Some((&cached.capabilities, cached.observed_at)),
        ),
        None => CapabilitiesAnswer::new(id, Source::Unknown, None),
    }
}

/// `GET /api/v1/sdr/devices/{id}/capabilities`: exactly what the driver reported, from the open
/// device (`live`), or from the last time it was read (`lastKnown`); `unknown` with
/// `capabilities: null` when it never was. Never opens a device: `POST …/probe` reads a free one.
/// `404 device.not_listed` for a device that is neither detected nor configured.
pub(crate) async fn capabilities(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let id = device_id(&id)?;
    if !known(&context, &services, &id) {
        return Err(failure(ConnectionError::NotListed));
    }
    let answer =
        tokio::task::spawn_blocking(move || read_capabilities(services.connections(), &id))
            .await
            .map_err(internal)?;
    Ok(json_response(StatusCode::OK, &answer))
}

/// `POST /api/v1/sdr/devices/{id}/probe`: reads the capabilities of a detected device that nobody
/// owns by opening it briefly (nothing stored for it is applied, nothing is persisted), then
/// answers as the capability resource does, with `source: "probed"`. A device that is open is not
/// probed: it answers from the open device. Errors: `404 device.not_listed` (not detected), the
/// device's own (`sdr.device_busy`, `sdr.permission_denied`, `device.limit_reached`, …).
pub(crate) async fn probe(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let id = device_id(&id)?;
    let answer = tokio::task::spawn_blocking(move || {
        let connections = services.connections();
        if connections
            .state(&id)
            .is_some_and(|s| s.lifecycle.is_owned())
        {
            return Ok(read_capabilities(connections, &id));
        }
        let probed = connections.probe_capabilities(&id)?;
        Ok(CapabilitiesAnswer::new(
            &id,
            Source::Probed,
            Some((&probed.capabilities, probed.observed_at)),
        ))
    })
    .await
    .map_err(internal)?
    .map_err(failure)?;
    Ok(json_response(StatusCode::OK, &answer))
}

/// What a rescan changed, with the list after it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RescanBody {
    scan: ScanBody,
    #[serde(flatten)]
    list: ListBody,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScanBody {
    added: usize,
    removed: usize,
    changed: usize,
    /// Drivers whose scan was postponed because one of their units streams: their devices are
    /// shown as last seen, and a device plugged in meanwhile appears after the stream ends.
    postponed_drivers: Vec<&'static str>,
}

/// `POST /api/v1/sdr/devices/rescan`: scans now and answers with the list. Never disturbs a device
/// in use: the device manager opens nothing and postpones the scan of a driver whose enumeration
/// is not safe while one of its units streams. Errors: `409 api.rescan_in_progress` while another
/// rescan runs, `429 api.rescan_rate_limited` (with `retryAfterSeconds`) within the shortest
/// interval after the last one.
pub(crate) async fn rescan(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let permit = services.rescan.begin().map_err(ApiFailure::from)?;
    let body = tokio::task::spawn_blocking(move || {
        // The permit is held for the scan, and released (with the time of the last one) after.
        let _permit = permit;
        let report = services.connections().devices().scan_now();
        let list = current_list(&context, &services);
        let postponed_drivers = services
            .connections()
            .devices()
            .list()
            .drivers
            .iter()
            .filter(|driver| driver.scan_postponed)
            .map(|driver| driver.id.as_str())
            .collect();
        RescanBody {
            scan: ScanBody {
                added: report.added,
                removed: report.removed,
                changed: report.changed,
                postponed_drivers,
            },
            list,
        }
    })
    .await
    .map_err(internal)?;
    Ok(json_response(StatusCode::OK, &body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_malformed_identifier_names_no_device() {
        for text in [
            "",
            "nonsense",
            "airspy:serial:x",
            "airspy:sn:",
            "airspy:sn:a b",
        ] {
            let failure = device_id(text).unwrap_err();
            assert_eq!(failure.error().code(), "device.not_listed", "{text}");
        }
        assert!(device_id("airspy:sn:A74068C82F6B6D5F").is_ok());
        assert!(device_id(&format!("airspy:sn:{}", "a".repeat(300))).is_err());
    }
}

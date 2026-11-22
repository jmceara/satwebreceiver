// SPDX-License-Identifier: GPL-3.0-or-later

//! Remote SDR sources in the API (task 283, ADR-034): what the device list and the status say of a
//! source served over the network, and the "test connection" action.
//!
//! The configuration of the sources is `sdr.remoteSources`, written through the configuration
//! facade like any other section (validation messages by path, the administrator's permission);
//! this module adds only what is read from the device manager and the one action that makes the
//! server open an outbound connection on request. The action opens a source that is written in
//! the configuration, once, with that source's timeouts, and holds one of the
//! `sdr.maxConnectedDevices` places while it lasts: it never connects to an address the request
//! carries.

use std::time::Instant;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_device::{
    ConnectionError, ConnectionManager, DeviceEntry, DeviceId, Lifecycle, RemoteIdentity,
    RemoteSource,
};

use super::body::{ListSources, ReasonBody, mask_serial};
use super::{failure, internal, services};
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the connection test of one configured remote source, with its identifier (the `id` of
/// the source in `sdr.remoteSources`) in the middle segment.
pub const SDR_REMOTE_TEST_PATH: &str = "/api/v1/sdr/remote-sources/{id}/test";

/// The receiver behind a server as its driver reported it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerBody {
    manufacturer: String,
    model: String,
    /// Masked like every serial the API shows.
    serial: Option<String>,
}

impl From<&RemoteIdentity> for ServerBody {
    fn from(identity: &RemoteIdentity) -> Self {
        Self {
            manufacturer: identity.manufacturer.clone(),
            model: identity.model.clone(),
            serial: identity.serial.as_deref().map(mask_serial),
        }
    }
}

/// What the list says of a remote source: where it is, the state of its driver, why the last
/// attempt failed and, while it reconnects, which attempt and when the next one is.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteBody {
    /// Identifier of the source in `sdr.remoteSources`.
    source_id: String,
    name: String,
    /// `rtltcp` or `spyserver`.
    protocol: &'static str,
    host: String,
    port: u16,
    /// The standard state of the source's driver in this build: `Available`, or `Unsupported` /
    /// `Not Implemented` (the source is listed but cannot be opened).
    driver_state: &'static str,
    driver_reason: Option<ReasonBody>,
    /// Why the last attempt to reach the server failed; `null` before any attempt and after one
    /// that answered.
    unreachable: Option<ReasonBody>,
    /// The receiver the server served the last time it answered; `null` before the first answer.
    server: Option<ServerBody>,
    /// The reconnection attempts since the source was lost; 0 when it is not reconnecting.
    attempt: u32,
    /// Milliseconds until the next reconnection attempt, at the time of the answer; `null` when
    /// the source is not waiting for one.
    next_attempt_in_ms: Option<u64>,
}

fn millis(left: std::time::Duration) -> u64 {
    u64::try_from(left.as_millis()).unwrap_or(u64::MAX)
}

/// The remote part of a list entry, `None` for a device on USB, a file or the simulator.
pub(crate) fn remote_body(sources: &ListSources<'_>, entry: &DeviceEntry) -> Option<RemoteBody> {
    let listing = entry.remote.as_ref()?;
    let source = sources.connections.devices().remote_source(&entry.id)?;
    Some(RemoteBody {
        source_id: listing.source_id.clone(),
        name: listing.name.clone(),
        protocol: source.driver.as_str(),
        host: source.endpoint.host.clone(),
        port: source.endpoint.port,
        driver_state: listing.driver_state.name(),
        driver_reason: listing
            .driver_state
            .reason()
            .map(|r| ReasonBody::new(r.code(), r.message())),
        unreachable: listing
            .unreachable
            .as_ref()
            .map(|r| ReasonBody::new(r.code(), r.message())),
        server: sources
            .configured
            .get(entry.id.as_str())
            .and_then(|device| device.remote_identity.as_ref())
            .map(|stored| ServerBody::from(&RemoteIdentity::from_config(stored))),
        attempt: sources
            .connections
            .status(&entry.id)
            .map_or(0, |snapshot| snapshot.reconnect_attempts),
        next_attempt_in_ms: sources.connections.next_attempt_in(&entry.id).map(millis),
    })
}

/// What the status says of a remote source.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RemoteStatusBody {
    /// Milliseconds until the next reconnection attempt; `null` when none is waited for.
    next_attempt_in_ms: Option<u64>,
    /// Bytes per second received from the server (the samples per second of the stream times the
    /// bytes of a sample of its format); `null` while nothing is received or the rate is not yet
    /// measured. Measured on the station's side of the link, never an estimate.
    received_bytes_per_second: Option<f64>,
}

/// The remote part of the status of `id`; `None` unless it is a configured remote source.
pub(crate) fn remote_status(
    connections: &ConnectionManager,
    id: &DeviceId,
    received_bytes_per_second: Option<f64>,
) -> Option<RemoteStatusBody> {
    connections.devices().remote_source(id)?;
    Some(RemoteStatusBody {
        next_attempt_in_ms: connections.next_attempt_in(id).map(millis),
        received_bytes_per_second,
    })
}

/// The answer of the connection test. A server that cannot be reached is an answer (`ok: false`
/// with the reason), not an error of the request.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TestBody {
    source_id: String,
    protocol: &'static str,
    host: String,
    port: u16,
    ok: bool,
    /// Milliseconds the attempt took.
    elapsed_ms: u64,
    /// The receiver behind the server (`ok` only): for `rtl_tcp` the tuner type and gain count of
    /// the greeting, for `SpyServer` the device type and serial.
    server: Option<ServerBody>,
    /// Why the attempt failed (`ok: false` only); the code is the driver's.
    reason: Option<ReasonBody>,
}

fn source_of(connections: &ConnectionManager, source_id: &str) -> Option<RemoteSource> {
    connections
        .devices()
        .remote_sources()
        .into_iter()
        .find(|source| source.source_id == source_id)
}

fn run(
    connections: &ConnectionManager,
    source: &RemoteSource,
) -> Result<TestBody, ConnectionError> {
    let id = source.device_id();
    if connections
        .state(&id)
        .is_some_and(|state| state.lifecycle.is_owned() || state.lifecycle == Lifecycle::Connecting)
    {
        // The source is in use: a test would disturb it, and its state already says how it is.
        return Err(ConnectionError::AlreadyConnected);
    }
    let started = Instant::now();
    let outcome = connections.probe_capabilities(&id);
    let mut body = TestBody {
        source_id: source.source_id.clone(),
        protocol: source.driver.as_str(),
        host: source.endpoint.host.clone(),
        port: source.endpoint.port,
        ok: false,
        elapsed_ms: millis(started.elapsed()),
        server: None,
        reason: None,
    };
    match outcome {
        Ok(read) => {
            body.ok = true;
            body.server = read.identity.as_ref().map(ServerBody::from);
        }
        Err(ConnectionError::Driver(error)) => {
            body.reason = Some(ReasonBody::new(error.code(), &error.to_string()));
        }
        Err(
            error @ (ConnectionError::NotResponding { .. } | ConnectionError::ReconnectingAfter(_)),
        ) => {
            body.reason = Some(ReasonBody::new(error.code(), &error.to_string()));
        }
        Err(other) => return Err(other),
    }
    Ok(body)
}

/// `POST /api/v1/sdr/remote-sources/{id}/test`: opens the configured source once with its own
/// timeouts, reads what the server greets with and closes the connection; nothing stored for the
/// source is applied and nothing is persisted. Administrator only (the permission of the
/// configuration write) and rate limited as the other heavy actions. Errors: `404
/// device.not_listed` (no such source in the configuration), `409 device.already_connected` (the
/// source is in use: its state already says how it is), `409 device.limit_reached` (the test
/// holds one of the `sdr.maxConnectedDevices` places while it lasts).
pub(crate) async fn test(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?.clone();
    let body = tokio::task::spawn_blocking(move || {
        let connections = services.connections();
        let source = source_of(connections, &id).ok_or(ConnectionError::NotListed)?;
        run(connections, &source)
    })
    .await
    .map_err(internal)?
    .map_err(failure)?;
    Ok(json_response(StatusCode::OK, &body))
}

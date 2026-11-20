// SPDX-License-Identifier: GPL-3.0-or-later

//! The WebSocket endpoint `GET /api/v1/ws`: channels and subscriptions, a bounded queue per
//! client, validation of every incoming message and the limits of
//! `docs/architecture/api-conventions.md#limits-and-closing`.
//!
//! This module is the only place that knows the WebSocket protocol. Producers publish to the
//! event bus of `swr-core`; the [`Hub`] forwards to the clients.

mod channels;
mod connection;
mod constellation;
mod hub;
mod logs;
mod monitor;
mod protocol;
mod queue;
mod spectrum;
mod stats;
mod status;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::{Extension, State};
use swr_auth::{PermissionSet, Principal, Subject};
use axum::response::{IntoResponse, Response};

use crate::error::ApiError;
use crate::response::{ApiFailure, RequestId};
use crate::system::ApiContext;

pub use channels::{
    ANIMATION_EXPORT_CHANNEL, CONSTELLATION_CHANNEL, ChannelRegistry, ChannelSpec, DropPolicy, LOGS_CHANNEL,
    MONITOR_CHANNEL,
    PIPELINES_CHANNEL, PRODUCTS_CHANNEL, RECEPTIONS_CHANNEL, SDR_DEVICES_CHANNEL,
    SDR_STATUS_CHANNEL, SPECTRUM_CHANNEL, SYSTEM_STATUS_CHANNEL, is_valid_channel_name,
};
pub(crate) use constellation::publish_constellation;
pub use constellation::{
    CONSTELLATION_FULL_SCALE, CONSTELLATION_INTERVAL, CONSTELLATION_MAX_MESSAGE_BYTES,
    CONSTELLATION_MAX_POINTS, ConstellationFrame, ConstellationSource, encode_constellation,
};
pub use hub::Hub;
pub(crate) use monitor::publish_monitor;
pub use protocol::{
    ClientMessage, FieldProblem, MAX_ID_CHARS, Rejected, WS_ERROR_CODES, WsError,
    parse_client_message,
};
pub use spectrum::{
    BINARY_FORMAT_VERSION, BINARY_FORMAT_VERSION_1, BINARY_FORMAT_VERSION_2, BINARY_HEADER_LEN,
    BinaryHeader, DEFAULT_WIDTH, DecodedSpectrum, FLAG_DISCONTINUITY, FLAG_QUALITY, FrameError,
    MAX_WIDTH, MIN_WIDTH, SPECTRUM_FRAME_KIND, SPECTRUM_HEADER_LEN, SPECTRUM_HEADER_LEN_1,
    SPECTRUM_HEADER_LEN_2, SpectrumParams, SpectrumStats, decode_message, encode_payload,
    parse_params, stride_for,
};
pub use stats::WsStats;
pub(crate) use status::publish_system_status;

use connection::{Connection, WsSubject};
use hub::Refusal;

/// Path of the WebSocket endpoint.
pub const WS_PATH: &str = "/api/v1/ws";

/// Largest amount of outgoing data the transport buffers for one client before a write fails.
const MAX_WRITE_BUFFER_BYTES: usize = 1024 * 1024;

/// The handshake. Origin, `Host` and the session were checked by the layers of the router; here
/// come the subject of the subscriptions, the connection limit and the upgrade.
pub(crate) async fn upgrade(
    State(context): State<ApiContext>,
    Extension(request_id): Extension<RequestId>,
    principal: Option<Extension<Principal>>,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, ApiFailure> {
    // The authorization layer refused the handshake without a valid session while
    // authentication is active; what remains is the subject each subscription is checked against.
    let subject = match principal {
        Some(Extension(principal)) => WsSubject {
            granted: principal.role.permissions(),
            user: Some(principal.name),
        },
        None => WsSubject {
            granted: if crate::authorization::active(&context) {
                PermissionSet::EMPTY
            } else {
                Subject::Unrestricted.granted()
            },
            user: None,
        },
    };
    let upgrade = upgrade.map_err(|_| ApiFailure::api(ApiError::WebSocketHandshakeInvalid))?;
    let hub = context.hub().clone();
    let client = hub.admit().map_err(|refusal| {
        match refusal {
            Refusal::ConnectionLimit => swr_logging::network!(
                info,
                request_id = request_id.as_str(),
                limit = hub.limits().max_connections,
                "websocket refused: connection limit reached"
            ),
            Refusal::ShuttingDown => swr_logging::network!(
                info,
                request_id = request_id.as_str(),
                "websocket refused: the application is stopping"
            ),
        }
        ApiFailure::api(ApiError::WebSocketConnectionLimit)
    })?;
    let limits = *hub.limits();
    let counters = hub.counters().clone();
    let shutdown = hub.shutdown_signal();
    Ok(upgrade
        // The transport refuses a frame or a message over the limit before reading it.
        .max_message_size(limits.max_message_bytes)
        .max_frame_size(limits.max_message_bytes)
        .max_write_buffer_size(MAX_WRITE_BUFFER_BYTES)
        .on_upgrade(move |socket| {
            Connection::new(socket, client, subject, limits, request_id, shutdown, counters).run()
        })
        .into_response())
}


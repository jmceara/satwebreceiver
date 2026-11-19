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
mod monitor;
mod protocol;
mod queue;
mod spectrum;
mod stats;
mod status;

use axum::extract::ws::WebSocketUpgrade;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::{Extension, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};

use crate::error::ApiError;
use crate::response::{ApiFailure, RequestId};
use crate::system::ApiContext;

pub use channels::{
    ANIMATION_EXPORT_CHANNEL, CONSTELLATION_CHANNEL, ChannelRegistry, ChannelSpec, DropPolicy, MONITOR_CHANNEL,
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

use connection::Connection;
use hub::Refusal;

/// Path of the WebSocket endpoint.
pub const WS_PATH: &str = "/api/v1/ws";

/// Largest amount of outgoing data the transport buffers for one client before a write fails.
const MAX_WRITE_BUFFER_BYTES: usize = 1024 * 1024;

/// The handshake. Origin and `Host` were checked by the layers of the router; here come the
/// authentication step (task 120), the connection limit and the upgrade.
pub(crate) async fn upgrade(
    State(context): State<ApiContext>,
    Extension(request_id): Extension<RequestId>,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Result<Response, ApiFailure> {
    authorize_handshake(&context, &headers)?;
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
            Connection::new(socket, client, limits, request_id, shutdown, counters).run()
        })
        .into_response())
}

/// The place of the authentication step: task 120 validates the session cookie here, before the
/// upgrade, and answers `401`/`403` without changing the message protocol. Until the
/// authentication tasks exist every endpoint is public
/// ([authentication.md](../../../../docs/security/authentication.md)).
#[allow(clippy::unnecessary_wraps, clippy::needless_pass_by_value)]
fn authorize_handshake(_context: &ApiContext, _headers: &HeaderMap) -> Result<(), ApiFailure> {
    Ok(())
}

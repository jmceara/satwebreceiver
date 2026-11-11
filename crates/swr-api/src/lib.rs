// SPDX-License-Identifier: GPL-3.0-or-later

//! Web API (layer 4).
//!
//! Exclusive resource: the HTTP listener (the WebSocket endpoint is added by task 025).
//!
//! The only crate that knows HTTP. Delivered: the server and its lifecycle, the API conventions
//! (`/api/v1`, error format, request identifiers), request limits, security headers and
//! host/origin checks, the system information endpoint, and the web interface embedded in the
//! binary.

mod access;
mod assets;
mod error;
mod json;
mod limits;
mod middleware;
mod response;
mod router;
mod server;
mod system;

pub use access::{AccessPolicy, ListenPlan, UNAUTHENTICATED_REMOTE_REASON, client_allowed, plan};
pub use assets::{Asset, AssetSource, EmbeddedAssets};
pub use error::{ApiError, ERROR_CODES, status_for_class};
pub use json::JsonBody;
pub use limits::{
    ApiLimits, DEFAULT_MAX_BODY_BYTES, DEFAULT_MAX_HEADER_BYTES, DEFAULT_REQUEST_TIMEOUT,
};
pub use response::{ApiFailure, RequestId};
pub use router::{SYSTEM_INFO_PATH, router};
pub use server::ApiServer;
pub use system::{ApiContext, Clock, SystemClock, SystemInfo, SystemStatus, format_time};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-api", "Web API", 4, StandardState::Available)
}

#[cfg(test)]
mod tests;

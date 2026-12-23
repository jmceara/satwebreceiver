// SPDX-License-Identifier: GPL-3.0-or-later

//! The storage status resource (task 087): the state of the product store with its reason, the
//! data root, the free space against the limit and the counters. Read-only; it answers from
//! memory and never touches the disk or the database.

use std::path::PathBuf;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Serialize;
use swr_storage::{LAYOUT_VERSION, ProductStore};

use crate::error::ApiError;
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the storage status.
pub const STORAGE_STATUS_PATH: &str = "/api/v1/storage/status";

/// The product store and the data root the status describes.
#[derive(Clone)]
pub(crate) struct StorageServices {
    pub(crate) store: ProductStore,
    pub(crate) data_dir: PathBuf,
}

#[derive(Debug, Serialize)]
struct ReasonBody {
    code: String,
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SpaceBody {
    /// Octets free at the last measurement; `null` when the volume cannot be measured.
    free_bytes: Option<u64>,
    /// The minimum; 0 means the guard is off.
    min_free_bytes: u64,
    /// `unknown`, `ok`, `low` or `exhausted`.
    level: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CountersBody {
    stored: u64,
    stored_bytes: u64,
    duplicates: u64,
    renamed: u64,
    not_stored: u64,
    rejected: u64,
    abandoned: u64,
    referenced: u64,
    unreferenced: u64,
    failed_attempts: u64,
    orphans_removed: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct QueueBody {
    queued: usize,
    capacity: usize,
    queued_bytes: u64,
    max_queued_bytes: usize,
    refused: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusBody {
    state: &'static str,
    reason: Option<ReasonBody>,
    layout_version: u32,
    /// The products directory relative to the data directory: no absolute server path is ever
    /// sent (task 119).
    products_directory: String,
    space: SpaceBody,
    counters: CountersBody,
    queue: QueueBody,
    last_stored: Option<String>,
}

/// `path` relative to `base` with `/` separators; the last component alone when it is not
/// inside `base` (the configuration refuses that, so it only guards).
fn relative_to(base: &std::path::Path, path: &std::path::Path) -> String {
    let inside = path.strip_prefix(base).ok();
    let shown =
        inside.unwrap_or_else(|| std::path::Path::new(path.file_name().unwrap_or_default()));
    shown
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

/// `GET /api/v1/storage/status`.
pub(crate) async fn status(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let services = context
        .storage()
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))?;
    let status = services.store.status();
    let state = services.store.state();
    let body = StatusBody {
        state: state.name(),
        reason: state.reason().map(|reason| ReasonBody {
            code: reason.code().to_owned(),
            message: reason.message().to_owned(),
        }),
        layout_version: LAYOUT_VERSION,
        products_directory: relative_to(&services.data_dir, &services.store.directory()),
        space: SpaceBody {
            free_bytes: status.free_bytes,
            min_free_bytes: status.min_free_bytes,
            level: status.space.name(),
        },
        counters: CountersBody {
            stored: status.written,
            stored_bytes: status.bytes,
            duplicates: status.duplicates,
            renamed: status.renamed,
            not_stored: status.not_stored,
            rejected: status.rejected,
            abandoned: status.abandoned,
            referenced: status.referenced,
            unreferenced: status.unreferenced,
            failed_attempts: status.failed_attempts,
            orphans_removed: status.orphans_removed,
        },
        queue: QueueBody {
            queued: status.queued,
            capacity: status.capacity,
            queued_bytes: status.queued_octets,
            max_queued_bytes: status.max_queued_octets,
            refused: status.refused,
        },
        last_stored: status.last_written.map(format_time),
    };
    Ok(json_response(StatusCode::OK, &body))
}

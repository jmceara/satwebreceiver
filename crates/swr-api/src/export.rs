// SPDX-License-Identifier: GPL-3.0-or-later

//! The export resources (task 095): the list of what can be downloaded for a product, the download
//! of its original (byte-identical to the stored file) and the download of a derived version.
//!
//! A file is addressed by the product identifier and, for a derived version, the version identifier
//! only; the server resolves them to the stored reference. The answer is streamed in fixed-size
//! chunks, supports one byte range, and carries headers the server sets: an attachment disposition
//! with a sanitized name, a content type fixed per format, `nosniff` and the stored checksum.
//! The number of downloads at once is bounded; a download never delays a product write, because it
//! only reads. Each download that starts from the first octet is logged and appended to the history
//! of the product.

use std::io;
use std::time::SystemTime;

use axum::body::{Body, Bytes};
use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use swr_core::ErrorClass;
use swr_image::export::{self as image_export, Export, ExportError};
use swr_storage::index::{IndexedProduct, ReceptionStatus};
use swr_storage::read::Window;

use crate::error::ApiError;
use crate::products::{ImageServices, database_failure, find, invalid, parameters, services};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};

/// Path of the list of the exports of a product.
pub const PRODUCT_EXPORTS_PATH: &str = "/api/v1/products/{id}/exports";
/// Path of the download of the original of a product.
pub const PRODUCT_DOWNLOAD_PATH: &str = "/api/v1/products/{id}/download";
/// Path of the download of a derived version of a product.
pub const PRODUCT_VERSION_DOWNLOAD_PATH: &str = "/api/v1/products/{id}/exports/{version}/download";

/// Most downloads that run at once; one more is refused with `429 image.too_many_downloads`.
pub(crate) const MAX_DOWNLOADS: usize = 4;
/// What a client that was refused for the limit is told to wait, in seconds.
const RETRY_SECONDS: u32 = 2;

/// How a file is delivered: to the signed-in operator (the default, written in the history of the
/// product) or to a visitor of the public gallery (task 392: no history, no checksum or version
/// header, the name the gallery chose, and the short public cache age).
pub(crate) enum Delivery {
    /// The operator's download.
    Private,
    /// The public gallery's file.
    Public {
        /// The name of the file a visitor gets.
        name: String,
        /// `attachment` when a visitor saves it, `inline` when the page plays it.
        attachment: bool,
        /// How long a cache may keep it, in seconds.
        max_age: u32,
    },
}

fn failure(code: &'static str, class: ErrorClass, message: &'static str) -> ApiFailure {
    ApiFailure::from(swr_core::Error::new("image", code, class, message))
}

fn no_version() -> ApiFailure {
    failure(
        "image.version_not_found",
        ErrorClass::NotFound,
        "This product has no such version.",
    )
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct OriginalBody {
    /// The name the download is offered under.
    file_name: String,
    format: Option<String>,
    size_bytes: u64,
    checksum: String,
    checksum_algorithm: &'static str,
    /// The reception status; a product that is not `complete` is downloaded as stored.
    status: &'static str,
    /// Whether the product is not complete (the file is what was received).
    incomplete: bool,
    /// Whether the file is on disk now; `false` says the index and the disk disagree.
    available: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct DerivedBody {
    id: String,
    kind: String,
    format: Option<String>,
    width_px: Option<u32>,
    height_px: Option<u32>,
    size_bytes: u64,
    created_at: String,
    file_name: String,
    checksum: Option<String>,
    checksum_algorithm: Option<&'static str>,
    available: bool,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportsBody {
    original: OriginalBody,
    derived: Vec<DerivedBody>,
}

fn blocking_failed<T>(_: T) -> ApiFailure {
    ApiFailure::api(ApiError::Internal)
}

/// `GET /api/v1/products/{id}/exports`: the original and the derived versions of a product, each
/// with its download name, format, size and, where the store holds one, its checksum. A derived
/// version is the display rendition (once it exists) or a stored file whose parent is the original.
/// No parameter is accepted. No file is read beyond its first octets.
pub(crate) async fn list(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiFailure> {
    if !parameters(raw.as_deref())?.is_empty() {
        return Err(invalid(vec![(
            "query",
            "image.unknown_parameter",
            "The exports take no parameter.",
        )]));
    }
    let product = find(&context, &id).await?;
    let services = services(&context)?;
    let stored = swr_storage::files::derived_of(&services.database, &id)
        .await
        .map_err(database_failure)?;
    let index = services.index.clone();
    let for_index = product.clone();
    let (original_available, derived) = tokio::task::spawn_blocking(move || {
        let available = index.open_original(&for_index).is_ok();
        let mut derived: Vec<image_export::DerivedVersion> = Vec::new();
        derived.extend(index.display_version(&for_index));
        derived.extend(
            stored
                .iter()
                .map(|(file_id, reference)| index.describe_stored(file_id, reference)),
        );
        (available, derived)
    })
    .await
    .map_err(blocking_failed)?;
    let entry = &product.entry;
    let format = entry.format.clone();
    Ok(json_response(
        StatusCode::OK,
        &ExportsBody {
            original: OriginalBody {
                file_name: image_export::file_name(
                    entry,
                    &image_export::label_of(&product),
                    format.as_deref(),
                ),
                format,
                size_bytes: product.size,
                checksum: product.checksum.clone(),
                checksum_algorithm: swr_storage::files::CHECKSUM_ALGORITHM,
                status: entry.status.name(),
                incomplete: !matches!(
                    entry.status,
                    ReceptionStatus::Complete | ReceptionStatus::Reduced
                ),
                available: original_available,
            },
            derived: derived
                .into_iter()
                .map(|version| DerivedBody {
                    file_name: image_export::file_name(
                        entry,
                        &format!("derived-{}", version.kind),
                        version.format.as_deref(),
                    ),
                    checksum_algorithm: version
                        .checksum
                        .is_some()
                        .then_some(swr_storage::files::CHECKSUM_ALGORITHM),
                    id: version.id,
                    kind: version.kind,
                    format: version.format,
                    width_px: version.width,
                    height_px: version.height,
                    size_bytes: version.size,
                    created_at: format_time(version.created_at),
                    checksum: version.checksum,
                    available: version.available,
                })
                .collect(),
        },
    ))
}

/// `GET /api/v1/products/{id}/download`: the original of a product, as it was stored. Supports one
/// `Range` of bytes (`206`), `If-None-Match` (`304`) and `HEAD`. No parameter is accepted.
pub(crate) async fn download_original(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let product = find(&context, &id).await?;
    let marked = crate::watermark::export_mark(&context)?;
    let services = services(&context)?.clone();
    let permit = permit(&services)?;
    let index = services.index.clone();
    let for_index = product.clone();
    let opened = tokio::task::spawn_blocking(move || match marked {
        // The scope covers the exports: the marked copy, never the original (task 397).
        Some((mark, quality)) => match index.open_marked_original(&for_index, &mark, quality) {
            Ok(export) => Ok(Ok(export)),
            Err(swr_image::watermark::DownloadError::Open(error)) => Ok(Err(error)),
            Err(swr_image::watermark::DownloadError::Mark(error)) => Err(error),
        },
        None => Ok(index.open_original(&for_index)),
    })
    .await
    .map_err(blocking_failed)?
    .map_err(|error| crate::watermark::download_failure(&error))?;
    let export =
        opened.map_err(|error| export_failure(error, &id, &image_export::label_of(&product)))?;
    respond(
        &services,
        &product,
        &id,
        export,
        &method,
        &headers,
        permit,
        &Delivery::Private,
    )
}

/// `GET /api/v1/products/{id}/exports/{version}/download`: a derived version of a product. The
/// version must belong to the product: the identifier of another product's version is
/// `404 image.version_not_found`.
pub(crate) async fn download_version(
    State(context): State<ApiContext>,
    Path((id, version)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
    method: Method,
    headers: HeaderMap,
) -> Result<Response, ApiFailure> {
    no_parameters(raw.as_deref())?;
    let product = find(&context, &id).await?;
    if !image_export::is_version_id(&version) {
        return Err(failure(
            "image.invalid_identifier",
            ErrorClass::InvalidInput,
            "The version identifier is not valid.",
        ));
    }
    let services = services(&context)?.clone();
    let reference = if version == image_export::DISPLAY_VERSION {
        None
    } else {
        let stored = swr_storage::files::derived_of(&services.database, &id)
            .await
            .map_err(database_failure)?;
        Some(
            stored
                .into_iter()
                .find(|(file_id, _)| *file_id == version)
                .map(|(_, reference)| reference)
                .ok_or_else(no_version)?,
        )
    };
    let marked = crate::watermark::export_mark(&context)?;
    let permit = permit(&services)?;
    let index = services.index.clone();
    let for_index = product.clone();
    let wanted = version.clone();
    let opened = tokio::task::spawn_blocking(move || {
        let Some((mark, quality)) = marked else {
            return Ok(match reference {
                Some(reference) => index.open_stored_version(&for_index, &reference),
                None => index.open_display(&for_index),
            });
        };
        // The scope covers the exports: the marked copy of the version, never the version (task 397).
        let (source, label) = match &reference {
            Some(reference) => (
                index.version_path(reference.area, &reference.path),
                format!("derived-{}", reference.product_type),
            ),
            None => (
                swr_storage::cache::display_path(&index.cache_directory(), &for_index.entry.id, 0)
                    .ok_or(swr_image::watermark::MarkError::Unreadable)?,
                format!("derived-{}", image_export::DISPLAY_KIND),
            ),
        };
        match index.open_marked_version(&for_index, &wanted, &source, &label, &mark, quality) {
            Ok(export) => Ok(Ok(export)),
            Err(swr_image::watermark::DownloadError::Open(error)) => Ok(Err(error)),
            Err(swr_image::watermark::DownloadError::Mark(error)) => Err(error),
        }
    })
    .await
    .map_err(blocking_failed)?
    .map_err(|error| crate::watermark::download_failure(&error))?;
    let label = format!("derived:{version}");
    let export = opened.map_err(|error| export_failure(error, &id, &label))?;
    respond(
        &services,
        &product,
        &id,
        export,
        &method,
        &headers,
        permit,
        &Delivery::Private,
    )
}

fn no_parameters(raw: Option<&str>) -> Result<(), ApiFailure> {
    if parameters(raw)?.is_empty() {
        Ok(())
    } else {
        Err(invalid(vec![(
            "query",
            "image.unknown_parameter",
            "A download takes no parameter.",
        )]))
    }
}

pub(crate) fn permit(
    services: &ImageServices,
) -> Result<tokio::sync::OwnedSemaphorePermit, ApiFailure> {
    services.downloads.clone().try_acquire_owned().map_err(|_| {
        ApiFailure::from(
            swr_core::Error::new(
                "image",
                "image.too_many_downloads",
                ErrorClass::ResourceLimitExceeded,
                "Too many downloads are running. Try again in a moment.",
            )
            .with_retry_after_seconds(RETRY_SECONDS),
        )
    })
}

/// The failure of an export that could not open its file. A missing file is a `Storage` log entry
/// and a safe message; nothing is regenerated for an original.
fn export_failure(error: ExportError, id: &str, label: &str) -> ApiFailure {
    match error {
        ExportError::NoSuchVersion => no_version(),
        ExportError::Missing => {
            swr_logging::storage!(
                warn,
                product = id,
                version = label,
                "the file of a stored reference is missing; the index and the disk disagree"
            );
            failure(
                "image.file_missing",
                ErrorClass::NotFound,
                "The stored file is missing. Re-index the products to refresh the index.",
            )
        }
        ExportError::Unreadable => {
            swr_logging::storage!(
                warn,
                product = id,
                version = label,
                "a stored file cannot be read"
            );
            failure(
                "image.file_unreadable",
                ErrorClass::Internal,
                "The stored file cannot be read.",
            )
        }
    }
}

/// What a `Range` header asks for.
#[derive(Debug, PartialEq, Eq)]
enum RangeRequest {
    /// The whole file (no range, or one the server ignores).
    Whole,
    /// `length` octets from `start`.
    Part { start: u64, length: u64 },
    /// A range that starts after the end.
    Unsatisfiable,
}

/// Reads a `Range: bytes=…` header for a file of `size` octets. One range is served; several, an
/// unknown unit and a malformed range are ignored (the whole file is sent), as the standard allows.
fn parse_range(value: Option<&str>, size: u64) -> RangeRequest {
    let Some(spec) = value.and_then(|v| v.trim().strip_prefix("bytes=")) else {
        return RangeRequest::Whole;
    };
    if spec.contains(',') {
        return RangeRequest::Whole;
    }
    let Some((first, last)) = spec.trim().split_once('-') else {
        return RangeRequest::Whole;
    };
    let number = |text: &str| -> Option<u64> {
        (!text.is_empty() && text.bytes().all(|b| b.is_ascii_digit()))
            .then(|| text.parse().ok())
            .flatten()
    };
    let (start, end) = match (number(first), number(last)) {
        (Some(start), Some(end)) if end >= start => (start, Some(end)),
        (Some(start), None) if last.is_empty() => (start, None),
        (None, Some(count)) if first.is_empty() => {
            if count == 0 || size == 0 {
                return RangeRequest::Unsatisfiable;
            }
            (size.saturating_sub(count), None)
        }
        _ => return RangeRequest::Whole,
    };
    if start >= size {
        return RangeRequest::Unsatisfiable;
    }
    let end = end.map_or(size - 1, |end| end.min(size - 1));
    RangeRequest::Part {
        start,
        length: end - start + 1,
    }
}

struct Chunks {
    window: Option<Window>,
    _permit: tokio::sync::OwnedSemaphorePermit,
}

/// The body: one chunk of at most 64 KiB is read at a time, on a thread that may block, and only
/// when the client has taken the previous one, so a slow client holds one chunk and one permit.
fn stream(window: Window, permit: tokio::sync::OwnedSemaphorePermit) -> Body {
    let state = Chunks {
        window: Some(window),
        _permit: permit,
    };
    Body::from_stream(futures_util::stream::unfold(
        state,
        |mut state| async move {
            let mut window = state.window.take()?;
            let read = tokio::task::spawn_blocking(move || {
                let chunk = window.next_chunk();
                (window, chunk)
            })
            .await;
            match read {
                Ok((window, Ok(Some(chunk)))) => {
                    state.window = Some(window);
                    Some((Ok(Bytes::from(chunk)), state))
                }
                Ok((_, Ok(None))) => None,
                Ok((_, Err(error))) => Some((Err(error), state)),
                Err(_) => Some((Err(io::Error::other("the read stopped")), state)),
            }
        },
    ))
}

fn text(value: &str) -> HeaderValue {
    HeaderValue::from_str(value).unwrap_or_else(|_| HeaderValue::from_static(""))
}

/// Whether `If-None-Match` names `etag`.
fn matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value.trim() == "*"
                || value
                    .split(',')
                    .any(|candidate| candidate.trim().trim_start_matches("W/") == etag)
        })
}

/// The headers that tell the operator's download from the public gallery's file.
fn delivery_headers(out: &mut HeaderMap, delivery: &Delivery, file_name: &str, label: &str) {
    match delivery {
        Delivery::Private => {
            out.insert(
                header::CONTENT_DISPOSITION,
                text(&format!("attachment; filename=\"{file_name}\"")),
            );
            out.insert(
                header::CACHE_CONTROL,
                HeaderValue::from_static("private, no-cache"),
            );
            out.insert(HeaderName::from_static("x-export-version"), text(label));
        }
        Delivery::Public {
            name,
            attachment,
            max_age,
        } => {
            let how = if *attachment { "attachment" } else { "inline" };
            out.insert(
                header::CONTENT_DISPOSITION,
                text(&format!("{how}; filename=\"{name}\"")),
            );
            out.insert(
                header::CACHE_CONTROL,
                text(&format!("public, max-age={max_age}")),
            );
        }
    }
}

#[allow(
    clippy::too_many_arguments,
    reason = "one answer, written in one place"
)]
pub(crate) fn respond(
    services: &ImageServices,
    product: &IndexedProduct,
    id: &str,
    export: Export,
    method: &Method,
    headers: &HeaderMap,
    permit: tokio::sync::OwnedSemaphorePermit,
    delivery: &Delivery,
) -> Result<Response, ApiFailure> {
    let size = export.file.size();
    let public = matches!(delivery, Delivery::Public { .. });
    // A public answer carries no checksum, not even as an entity tag.
    let etag = export
        .checksum
        .as_ref()
        .filter(|_| !public)
        .map(|checksum| format!("\"{checksum}\""));
    let mut response = if etag.as_deref().is_some_and(|etag| matches(headers, etag)) {
        let mut response = Response::new(Body::empty());
        *response.status_mut() = StatusCode::NOT_MODIFIED;
        response
    } else {
        let range = if headers.contains_key(header::IF_RANGE) {
            RangeRequest::Whole
        } else {
            parse_range(
                headers.get(header::RANGE).and_then(|v| v.to_str().ok()),
                size,
            )
        };
        let (status, start, length) = match range {
            RangeRequest::Whole => (StatusCode::OK, 0, size),
            RangeRequest::Part { start, length } => (StatusCode::PARTIAL_CONTENT, start, length),
            RangeRequest::Unsatisfiable => {
                let mut refused = failure(
                    "image.range_not_satisfiable",
                    ErrorClass::InvalidInput,
                    "The requested range is outside the file.",
                );
                refused.status = StatusCode::RANGE_NOT_SATISFIABLE;
                let mut response = refused.into_response();
                response
                    .headers_mut()
                    .insert(header::CONTENT_RANGE, text(&format!("bytes */{size}")));
                return Ok(response);
            }
        };
        let head = *method == Method::HEAD;
        let body = if head {
            Body::empty()
        } else {
            let window = export.file.window(start, length).map_err(|_| {
                failure(
                    "image.file_unreadable",
                    ErrorClass::Internal,
                    "The stored file cannot be read.",
                )
            })?;
            // A download that starts at the first octet is an export; the follow-up ranges of the
            // same download are not counted again.
            if start == 0 && !public {
                record(
                    services,
                    product,
                    id,
                    &export.label,
                    length,
                    &export.file_name,
                );
            }
            stream(window, permit)
        };
        let mut response = Response::new(body);
        *response.status_mut() = status;
        let out = response.headers_mut();
        out.insert(header::CONTENT_LENGTH, HeaderValue::from(length));
        if status == StatusCode::PARTIAL_CONTENT {
            out.insert(
                header::CONTENT_RANGE,
                text(&format!("bytes {start}-{}/{size}", start + length - 1)),
            );
        }
        response
    };
    let out = response.headers_mut();
    out.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static(export.content_type),
    );
    out.insert(header::ACCEPT_RANGES, HeaderValue::from_static("bytes"));
    delivery_headers(out, delivery, &export.file_name, &export.label);
    out.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    if let (Some(etag), Some(checksum)) = (etag.as_deref(), export.checksum.as_deref()) {
        out.insert(header::ETAG, text(etag));
        out.insert(HeaderName::from_static("x-checksum-sha256"), text(checksum));
    }
    Ok(response)
}

/// The audit of a download: an `Image` log entry (product and version, no client data) and an
/// `exported` entry in the history of the product, through the contract of task 093.
fn record(
    services: &ImageServices,
    product: &IndexedProduct,
    id: &str,
    label: &str,
    bytes: u64,
    file_name: &str,
) {
    swr_logging::image!(
        info,
        product = id,
        version = label,
        bytes,
        "a product file was exported"
    );
    let detail = serde_json::json!({
        "version": label,
        "sizeBytes": bytes,
        "fileName": file_name,
        "status": product.entry.status.name(),
    });
    if services
        .index
        .append_history(id, SystemTime::now(), "exported", &detail)
        .is_err()
    {
        swr_logging::image!(
            warn,
            product = id,
            "the export could not be added to the history"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_range_is_read_against_the_size() {
        let part = |start, length| RangeRequest::Part { start, length };
        assert_eq!(parse_range(Some("bytes=0-9"), 100), part(0, 10));
        assert_eq!(parse_range(Some("bytes=90-"), 100), part(90, 10));
        assert_eq!(parse_range(Some("bytes=-10"), 100), part(90, 10));
        assert_eq!(parse_range(Some("bytes=-500"), 100), part(0, 100));
        assert_eq!(parse_range(Some("bytes=50-5000"), 100), part(50, 50));
        assert_eq!(
            parse_range(Some("bytes=100-"), 100),
            RangeRequest::Unsatisfiable
        );
        assert_eq!(
            parse_range(Some("bytes=-0"), 100),
            RangeRequest::Unsatisfiable
        );
        assert_eq!(
            parse_range(Some("bytes=0-0"), 0),
            RangeRequest::Unsatisfiable
        );
    }

    #[test]
    fn what_cannot_be_served_as_one_range_is_ignored() {
        for value in [
            None,
            Some("items=0-9"),
            Some("bytes=0-9,20-29"),
            Some("bytes=9-0"),
            Some("bytes=a-b"),
            Some("bytes=-"),
            Some("bytes="),
            Some("bytes=0-9x"),
        ] {
            assert_eq!(parse_range(value, 100), RangeRequest::Whole, "{value:?}");
        }
    }
}

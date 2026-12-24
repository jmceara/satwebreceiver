// SPDX-License-Identifier: GPL-3.0-or-later

//! The resources of the watermark editor (task 396, ADR-043): the preview of a draft on a synthetic
//! sample, drawn by the engine that marks the real files, and the upload and the reading of the logo.
//! All three are for the administrator who changes the configuration; none reads or changes a
//! product, and none changes the configuration: the page's Save does that.

use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::Response;
use base64::Engine as _;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use swr_config::{ConfigError, ValidationReport, is_watermark_logo_name};
use swr_core::{ErrorClass, FieldError};
use swr_image::watermark::{
    LOGO_DIRECTORY, LogoError, MAX_LOGO_BYTES, MAX_PREVIEW_SIDE, Mark, MarkError, SampleShape,
    decode_logo, prune_logos, render_preview, store_logo,
};

use crate::config::{current_document, manager};
use crate::enhance::{blocking_failed, failure};
use crate::error::ApiError;
use crate::json::JsonBody;
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the preview of a draft.
pub const WATERMARK_PREVIEW_PATH: &str = "/api/v1/images/watermark/preview";
/// Path of the upload of the logo (`POST`, the picture as the body).
pub const WATERMARK_LOGO_UPLOAD_PATH: &str = "/api/v1/images/watermark/logo";
/// Path of a stored logo (`GET`).
pub const WATERMARK_LOGO_PATH: &str = "/api/v1/images/watermark/logo/{name}";

/// The paths whose body is a picture, not JSON, and is bounded by its own limit.
pub(crate) const UPLOAD_PATHS: [&str; 1] = [WATERMARK_LOGO_UPLOAD_PATH];

/// Previews drawn at once: the editor asks again at every pause of the mouse, and a Raspberry Pi has few cores. The
/// rest wait their turn, under the limit of the class `write` (a preview is a read of a draft, never a long job).
static PREVIEWS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
/// Width of a preview that does not say.
const DEFAULT_PREVIEW_WIDTH: u32 = 960;
/// Most the upload reads: the limit of the logo, plus one octet to tell a larger file.
const UPLOAD_READ_LIMIT: usize = MAX_LOGO_BYTES + 1;
/// Largest stored logo that is served, in octets.
const MAX_SERVED_BYTES: u64 = 20 * 1024 * 1024;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct PreviewRequest {
    /// The draft: the object `images.watermark`, whole.
    watermark: Value,
    /// `1:1`, `16:9` or `4:3`.
    shape: String,
    /// Longer side of the sample in pixels (160 to 1280); 960 when absent.
    #[serde(default)]
    width: Option<u32>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct Bounds {
    x: u32,
    y: u32,
    width: u32,
    height: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PreviewBody {
    width: u32,
    height: u32,
    media_type: &'static str,
    /// The PNG, in base 64.
    image: String,
    /// Where the mark was drawn, in the pixels of the sample.
    bounds: Bounds,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LogoBody {
    /// The value of `images.watermark.logo.file`.
    file: String,
    width: u32,
    height: u32,
}

fn invalid(field: &str, code: &'static str, message: &str) -> ApiFailure {
    ApiFailure::from(
        failure(code, ErrorClass::InvalidInput, message).with_field(FieldError {
            field: field.to_owned(),
            code,
            message: message.to_owned(),
        }),
    )
}

fn logo_failure(error: LogoError) -> ApiFailure {
    match error {
        LogoError::TooManyBytes => ApiFailure::api(ApiError::BodyTooLarge),
        LogoError::Io => ApiFailure::api(ApiError::Internal),
        other => invalid("logo", "image.watermark_logo_invalid", other.reason()),
    }
}

fn mark_failure(error: &MarkError) -> ApiFailure {
    match error {
        MarkError::Logo(_) => invalid(
            "images.watermark.logo.file",
            "image.watermark_logo_missing",
            "The logo is not stored on this station: upload it again.",
        ),
        MarkError::Settings | MarkError::Watermark(_) => invalid(
            "images.watermark",
            "image.watermark_not_drawable",
            error.reason(),
        ),
        _ => ApiFailure::api(ApiError::Internal),
    }
}

/// The directory of the stored logos.
fn logos(context: &ApiContext) -> Result<std::path::PathBuf, ApiFailure> {
    context
        .storage()
        .map(|storage| storage.data_dir.join(LOGO_DIRECTORY))
        .ok_or_else(|| ApiFailure::api(ApiError::NotImplemented))
}

/// `POST /api/v1/images/watermark/preview`: the sample of the shape, marked as the draft says. The
/// draft is validated by the rules of the configuration, as if its scope were on, so what the editor
/// shows is what a save would accept; a draft the rules refuse answers with the same field problems.
pub(crate) async fn preview(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<PreviewRequest>,
) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let shape = SampleShape::parse(&request.shape).ok_or_else(|| {
        invalid(
            "shape",
            "image.watermark_invalid_preview",
            "The shape is 1:1, 16:9 or 4:3.",
        )
    })?;
    let side = request.width.unwrap_or(DEFAULT_PREVIEW_WIDTH);
    if !(swr_image::watermark::MIN_PREVIEW_SIDE..=MAX_PREVIEW_SIDE).contains(&side) {
        return Err(invalid(
            "width",
            "image.watermark_invalid_preview",
            "The width is 160 to 1280 pixels.",
        ));
    }
    let Value::Object(mut draft) = request.watermark else {
        return Err(ApiFailure::api(ApiError::MalformedBody));
    };
    // The preview draws the mark whatever the scope; the rules of a mark that is on apply.
    draft.insert("scope".to_owned(), Value::String("all".to_owned()));
    let mut document = current_document(manager)?;
    if let Some(images) = document.get_mut("images").and_then(Value::as_object_mut) {
        images.insert("watermark".to_owned(), Value::Object(draft));
    }
    let report = manager.dry_run(&document);
    let mut mine = ValidationReport::new();
    for issue in report.issues() {
        if issue.path.starts_with("images.watermark") {
            mine.push(issue.clone());
        }
    }
    if mine.has_errors() {
        return Err(ApiFailure::from(swr_core::Error::from(
            ConfigError::Validation(mine),
        )));
    }
    let settings = manager
        .candidate_settings(&document)
        .ok_or_else(|| ApiFailure::api(ApiError::MalformedBody))?;
    let directory = logos(&context)?;
    let station = settings.antenna.station.name.clone().unwrap_or_default();
    let _turn = PREVIEWS
        .acquire()
        .await
        .map_err(|_| ApiFailure::api(ApiError::Internal))?;
    let rendered = tokio::task::spawn_blocking(move || {
        let mark = Mark::new(&settings.images.watermark, &station, &directory)?;
        render_preview(&mark, shape, side)
    })
    .await
    .map_err(blocking_failed)?
    .map_err(|error| mark_failure(&error))?;
    let body = PreviewBody {
        width: rendered.width,
        height: rendered.height,
        media_type: "image/png",
        image: base64::engine::general_purpose::STANDARD.encode(&rendered.png),
        bounds: Bounds {
            x: rendered.bounds.0,
            y: rendered.bounds.1,
            width: rendered.bounds.2,
            height: rendered.bounds.3,
        },
    };
    Ok(json_response(StatusCode::OK, &body))
}

/// The declared type of the upload, when it is one a logo can have.
fn picture_type(headers: &HeaderMap) -> bool {
    headers
        .get(header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .map(|value| {
            value
                .split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .is_some_and(|value| {
            matches!(
                value.as_str(),
                "image/png" | "image/jpeg" | "image/webp" | "application/octet-stream"
            )
        })
}

/// `POST /api/v1/images/watermark/logo`: checks the picture (a PNG, a JPEG or a still WebP of at most
/// 2 MiB and 2048 pixels a side, decoded, so a damaged or disguised file is refused), stores it again
/// as a plain PNG named after its content and answers with the name for `images.watermark.logo.file`.
/// Nothing of the uploaded file but its pixels is kept. The configuration is not changed.
pub(crate) async fn upload_logo(
    State(context): State<ApiContext>,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiFailure> {
    if !picture_type(&headers) {
        return Err(ApiFailure::api(ApiError::UnsupportedMediaType));
    }
    let declared = headers
        .get(header::CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<usize>().ok());
    if declared.is_some_and(|length| length > MAX_LOGO_BYTES) {
        return Err(ApiFailure::api(ApiError::BodyTooLarge));
    }
    let directory = logos(&context)?;
    // The configuration is read first: an upload without a station that can keep it is refused.
    manager(&context)?;
    let bytes = axum::body::to_bytes(body, UPLOAD_READ_LIMIT)
        .await
        .map_err(|_| ApiFailure::api(ApiError::BodyTooLarge))?;
    if bytes.is_empty() {
        return Err(ApiFailure::api(ApiError::MalformedBody));
    }
    let kept = current_logo(&context);
    let stored = tokio::task::spawn_blocking(move || {
        let logo = decode_logo(&bytes)?;
        let name = store_logo(&directory, &bytes)?;
        let removed = prune_logos(
            &directory,
            &[name.as_str(), kept.as_deref().unwrap_or_default()],
        );
        Ok::<_, LogoError>((name, logo.size(), removed))
    })
    .await
    .map_err(blocking_failed)?
    .map_err(logo_failure)?;
    let (file, (width, height), removed) = stored;
    swr_logging::image!(
        info,
        file = file.as_str(),
        width,
        height,
        removed,
        "the watermark logo was uploaded"
    );
    Ok(json_response(
        StatusCode::OK,
        &LogoBody {
            file,
            width,
            height,
        },
    ))
}

/// The logo of the configuration now.
fn current_logo(context: &ApiContext) -> Option<String> {
    let manager = manager(context).ok()?;
    let snapshot = manager.snapshot();
    let file = snapshot.settings().images.watermark.logo.file.clone();
    (!file.is_empty()).then_some(file)
}

/// `GET /api/v1/images/watermark/logo/{name}`: the stored logo, a PNG; `404` when this station does
/// not have it (a restored configuration names a file the backup does not carry).
pub(crate) async fn logo(
    State(context): State<ApiContext>,
    Path(name): Path<String>,
) -> Result<Response, ApiFailure> {
    if !is_watermark_logo_name(&name) {
        return Err(ApiFailure::api(ApiError::NotFound));
    }
    let path = logos(&context)?.join(&name);
    let bytes = tokio::task::spawn_blocking(move || {
        let metadata = std::fs::symlink_metadata(&path).ok()?;
        (metadata.is_file() && metadata.len() <= MAX_SERVED_BYTES)
            .then(|| std::fs::read(&path).ok())
            .flatten()
    })
    .await
    .map_err(blocking_failed)?
    .ok_or_else(|| ApiFailure::api(ApiError::NotFound))?;
    let mut response = Response::new(Body::from(bytes));
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    // The name is the checksum of the content: the answer never changes, for the administrator only.
    headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, max-age=3600"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    Ok(response)
}

/// The mark a download carries (task 397, ADR-043): `Some` when the scope covers the exports, with the
/// JPEG quality of the marked copies. A mark that cannot be drawn (the logo is missing) refuses the
/// download: the original is not given in its place.
pub(crate) fn export_mark(
    context: &ApiContext,
) -> Result<Option<(std::sync::Arc<Mark>, u8)>, ApiFailure> {
    let Some(manager) = context.config().manager.as_ref() else {
        return Ok(None);
    };
    let snapshot = manager.snapshot();
    let settings = snapshot.settings();
    if !settings.images.watermark.scope.covers_exports() {
        return Ok(None);
    }
    let station = settings.antenna.station.name.as_deref().unwrap_or_default();
    let directory = logos(context).unwrap_or_default();
    let index = &crate::products::services(context)?.index;
    index
        .mark_for(&settings.images.watermark, station, &directory)
        .map(|mark| Some((mark, settings.images.jpeg_quality)))
        .map_err(|error| download_failure(&error))
}

/// The refusal of a download whose marked copy cannot be made.
pub(crate) fn download_failure(error: &MarkError) -> ApiFailure {
    ApiFailure::from(swr_core::Error::new(
        "image",
        "image.watermark_unavailable",
        swr_core::ErrorClass::TemporarilyUnavailable,
        match error {
            MarkError::Logo(_) => "The watermark logo is missing: the marked copy cannot be made.",
            _ => "The marked copy of this image cannot be made.",
        },
    ))
}

// ---- the marked files: progress, regeneration, cancel (task 397) ---------------------------------

/// The progress of the marked files the public gallery serves.
pub const WATERMARK_STATUS_PATH: &str = "/api/v1/images/watermark/status";
/// Asks for a pass that makes the marked files that are missing or out of date.
pub const WATERMARK_REGENERATE_PATH: &str = "/api/v1/images/watermark/regenerate";
/// Cancels the pass that runs.
pub const WATERMARK_CANCEL_PATH: &str = "/api/v1/images/watermark/cancel";

/// What the marking thread did, as the panel and the system status show it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarkingBody {
    /// `off`, `unavailable`, `scanning`, `working`, `idle` or `cancelled`.
    state: &'static str,
    hash: Option<String>,
    reason: Option<String>,
    /// Published products that have the marked file of the current mark.
    ready: u64,
    /// Published products that do not, yet.
    out_of_date: u64,
    made: u64,
    failed: u64,
    unmarkable: u64,
    dropped: u64,
    cleaned: u64,
    marked_bytes: u64,
    per_minute: u32,
    last_error: Option<String>,
}

impl MarkingBody {
    pub(crate) fn of(status: swr_image::watermark::MarkingStatus) -> Self {
        Self {
            state: status.state.name(),
            hash: status.hash,
            reason: status.reason,
            ready: status.ready,
            out_of_date: status.out_of_date,
            made: status.made,
            failed: status.failed,
            unmarkable: status.unmarkable,
            dropped: status.dropped,
            cleaned: status.cleaned,
            marked_bytes: status.marked_bytes,
            per_minute: status.per_minute,
            last_error: status.last_error,
        }
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StatusBody {
    /// The scope as the configuration says it now.
    scope: &'static str,
    /// Whether the public gallery is on: nothing is made in advance while it is off.
    gallery_enabled: bool,
    #[serde(flatten)]
    marking: MarkingBody,
}

/// `GET /api/v1/images/watermark/status`.
pub(crate) async fn status(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let manager = manager(&context)?;
    let snapshot = manager.snapshot();
    let settings = snapshot.settings();
    let index = &crate::products::services(&context)?.index;
    Ok(json_response(
        StatusCode::OK,
        &StatusBody {
            scope: match settings.images.watermark.scope {
                swr_config::WatermarkScope::Off => "off",
                swr_config::WatermarkScope::PublicGallery => "publicGallery",
                swr_config::WatermarkScope::Exports => "exports",
                swr_config::WatermarkScope::All => "all",
            },
            gallery_enabled: settings.images.public_gallery.enabled,
            marking: MarkingBody::of(index.marking_status()),
        },
    ))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct AskedBody {
    /// Whether there was something to ask: a pass was running or one can start.
    accepted: bool,
}

/// `POST /api/v1/images/watermark/regenerate`: a pass now, also after a cancel.
pub(crate) async fn regenerate(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let index = &crate::products::services(&context)?.index;
    Ok(json_response(
        StatusCode::ACCEPTED,
        &AskedBody {
            accepted: index.regenerate_marks(),
        },
    ))
}

/// `POST /api/v1/images/watermark/cancel`: stops the pass after the product it is making.
pub(crate) async fn cancel(State(context): State<ApiContext>) -> Result<Response, ApiFailure> {
    let index = &crate::products::services(&context)?.index;
    Ok(json_response(
        StatusCode::OK,
        &AskedBody {
            accepted: index.cancel_marking(),
        },
    ))
}

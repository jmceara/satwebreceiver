// SPDX-License-Identifier: GPL-3.0-or-later

//! The animation export resources (task 222): ask for an export of the animation of a series as an
//! animated GIF or an MP4, follow its job, cancel it, and learn what can be exported; and the
//! `animation.export` channel that carries the progress of the jobs.
//!
//! A request names the series (as the series resource of task 221 does) and optionally a subset of
//! its frames; the server resolves the frames itself, so a client never names a file. The export
//! runs as a background job of the Image Manager; the product it makes is an ordinary derived
//! product (type `animation`) that the gallery lists and the export mechanism of task 095 downloads.

use std::time::SystemTime;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::Response;
use serde::{Deserialize, Serialize};
use swr_core::{ChannelEvent, ErrorClass, FieldError, ShutdownSignal};
use swr_image::animation::{CancelOutcome, JobView, MATCH_TOLERANCE, Request, Series, SubmitError};
use swr_image::series::{MAX_RANGE, keep_newest};
use swr_image_proc::animation::job::{DEFAULT_SIDE, FPS, MAX_DWELL_MS, MIN_SIDE};
use swr_image_proc::animation::layout::MAX_PANELS;
use swr_image_proc::animation::transition::{MAX_HOLD_MS, MAX_OUTPUT_FRAMES, TRANSITION_MS};
use swr_image_proc::animation::{Format, Layout, Output, Style};
use swr_storage::index::{self, SeriesKey};

use crate::enhance::{blocking_failed, failure};
use crate::json::JsonBody;
use crate::products::{database_failure, services, text, time_of};
use crate::response::{ApiFailure, json_response};
use crate::system::{ApiContext, format_time};
use crate::ws::ANIMATION_EXPORT_CHANNEL;

/// Path of the export requests (`POST` asks for one).
pub const ANIMATION_EXPORTS_PATH: &str = "/api/v1/animations/exports";
/// Path of one export job (`GET` follows it, `DELETE` cancels it).
pub const ANIMATION_EXPORT_PATH: &str = "/api/v1/animations/exports/{id}";
/// Path of what can be exported.
pub const ANIMATION_CAPABILITIES_PATH: &str = "/api/v1/animations/capabilities";

/// Speed of an export that does not say.
pub(crate) const DEFAULT_FPS: u32 = 8;
/// Hold of the last frame of an export that does not say, in milliseconds.
pub(crate) const DEFAULT_DWELL_MS: u32 = 500;
/// Fewest frames of an animation.
const MIN_FRAMES: usize = 2;
/// Seconds a client is told to wait when the queue is full.
const RETRY_SECONDS: u32 = 30;

// ---- bodies ------------------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SeriesRequest {
    satellite: String,
    product_type: String,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    region: Option<String>,
    #[serde(default)]
    rule: Option<String>,
    from: String,
    to: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct CreateRequest {
    series: SeriesRequest,
    #[serde(default)]
    frame_ids: Option<Vec<String>>,
    #[serde(default)]
    fps: Option<u32>,
    #[serde(default)]
    max_side: Option<u32>,
    #[serde(default)]
    format: Option<String>,
    #[serde(default)]
    dwell_last_ms: Option<u32>,
    #[serde(default)]
    write_times: Option<bool>,
    #[serde(default)]
    utc_offset_minutes: Option<i16>,
}

/// The farthest a local time is from UTC, in minutes (14 hours).
const MAX_OFFSET_MINUTES: u16 = 14 * 60;

#[derive(Debug, Serialize)]
struct ErrorBody {
    code: &'static str,
    message: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct JobBody {
    id: String,
    state: &'static str,
    format: &'static str,
    frames_done: u32,
    frames_total: u32,
    frames_skipped: u32,
    product_id: Option<String>,
    error: Option<ErrorBody>,
    queued_at: String,
    /// The second output, the copy with the watermark (task 395): `notAsked`, `encoding`, `made` or
    /// `failed`.
    marked: &'static str,
    /// Why there is no marked copy (`failed`); the original is stored.
    marked_error: Option<String>,
}

impl From<&JobView> for JobBody {
    fn from(view: &JobView) -> Self {
        Self {
            id: view.id.clone(),
            state: view.state.name(),
            format: view.format.name(),
            frames_done: view.frames_done,
            frames_total: view.frames_total,
            frames_skipped: view.frames_skipped,
            product_id: view.product_id.clone(),
            error: match (view.code, &view.reason) {
                (Some(code), Some(message)) => Some(ErrorBody {
                    code,
                    message: message.clone(),
                }),
                _ => None,
            },
            queued_at: format_time(view.queued_at),
            marked: view.marked.name(),
            marked_error: match &view.marked {
                swr_image::animation::Marked::Failed(reason) => Some(reason.clone()),
                _ => None,
            },
        }
    }
}

// ---- failures ----------------------------------------------------------------------------------

pub(crate) fn invalid_export(field: &str, message: &str) -> ApiFailure {
    ApiFailure::from(
        failure(
            "image.invalid_export",
            ErrorClass::InvalidInput,
            "The export request is not valid.",
        )
        .with_field(FieldError {
            field: field.to_owned(),
            code: "image.invalid_export",
            message: message.to_owned(),
        }),
    )
}

fn not_found() -> ApiFailure {
    ApiFailure::from(failure(
        "image.export_not_found",
        ErrorClass::NotFound,
        "There is no export job with this identifier. Jobs are forgotten when the station restarts.",
    ))
}

pub(crate) fn submit_failure(error: SubmitError) -> ApiFailure {
    match error {
        SubmitError::Busy => ApiFailure::from(
            failure(
                "image.export_busy",
                ErrorClass::ResourceLimitExceeded,
                "An export is running and four more are waiting. Try again when one has ended.",
            )
            .with_retry_after_seconds(RETRY_SECONDS),
        ),
        SubmitError::Stopped => ApiFailure::from(failure(
            "image.export_unavailable",
            ErrorClass::TemporarilyUnavailable,
            "The image manager is stopping.",
        )),
        SubmitError::NoFrames => invalid_export("frameIds", "The export has no frame."),
        SubmitError::Unsupported(reason) => ApiFailure::from(failure(
            "image.export_unsupported",
            ErrorClass::Unsupported,
            format!("MP4 cannot be made: {reason}."),
        )),
        SubmitError::Output(error) => invalid_export(error.field, error.reason),
    }
}

// ---- the request -------------------------------------------------------------------------------

pub(crate) fn text_member(field: &str, value: &str) -> Result<String, ApiFailure> {
    text(value).ok_or_else(|| invalid_export(field, "A filter is plain text of 1 to 128 bytes."))
}

/// An optional member that may be absent, `null` or empty (the products that have none).
pub(crate) fn optional_member(
    field: &str,
    value: Option<&str>,
) -> Result<Option<String>, ApiFailure> {
    match value {
        None | Some("") => Ok(None),
        Some(value) => text_member(field, value).map(Some),
    }
}

pub(crate) fn moment(field: &str, value: &str) -> Result<SystemTime, ApiFailure> {
    time_of(value).ok_or_else(|| {
        invalid_export(
            field,
            "Use an RFC 3339 time in UTC, such as 2026-11-14T12:00:00Z.",
        )
    })
}

/// The series of the request, checked like the series resource checks its query.
fn series_of(request: &SeriesRequest) -> Result<Series, ApiFailure> {
    let from = moment("series.from", &request.from)?;
    let to = moment("series.to", &request.to)?;
    match to.duration_since(from) {
        Ok(span) if span.is_zero() => {
            return Err(invalid_export("series.to", "to must be after from."));
        }
        Ok(span) if span > MAX_RANGE => {
            return Err(invalid_export("series.to", "The range is at most 7 days."));
        }
        Ok(_) => {}
        Err(_) => return Err(invalid_export("series.to", "to must be after from.")),
    }
    Ok(Series {
        satellite: text_member("series.satellite", &request.satellite)?,
        product_type: text_member("series.productType", &request.product_type)?,
        channel: optional_member("series.channel", request.channel.as_deref())?,
        region: optional_member("series.region", request.region.as_deref())?,
        rule: optional_member("series.rule", request.rule.as_deref())?,
        from,
        to,
    })
}

fn output_of(request: &CreateRequest) -> Result<Output, ApiFailure> {
    let format = match request.format.as_deref() {
        None => Format::Gif,
        Some(name) => Format::from_name(name)
            .ok_or_else(|| invalid_export("format", "The format is gif or mp4."))?,
    };
    Ok(Output {
        format,
        fps: request.fps.unwrap_or(DEFAULT_FPS),
        max_side: request.max_side.unwrap_or(DEFAULT_SIDE),
        dwell_last_ms: request.dwell_last_ms.unwrap_or(DEFAULT_DWELL_MS),
    })
}

/// `POST /api/v1/animations/exports`: queues the export of the animation of a series. The frames
/// are the products of the series in the range, at most `images.animationMaxFrames` of them (the
/// newest), or the subset `frameIds` names; the answer is `202` with the job.
pub(crate) async fn create(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<CreateRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let series = series_of(&request.series)?;
    let output = output_of(&request)?;
    let offset = request.utc_offset_minutes.unwrap_or(0);
    if offset.unsigned_abs() > MAX_OFFSET_MINUTES {
        return Err(invalid_export(
            "utcOffsetMinutes",
            "The offset from UTC is from -840 to 840 minutes.",
        ));
    }
    let stamp = (request.write_times == Some(true)).then_some(offset);
    let settings = services.index.animation_settings();
    output
        .validate(settings.preview_max_side)
        .map_err(|e| invalid_export(e.field, e.reason))?;
    let max_frames = context.config().manager.as_ref().map_or_else(
        || swr_config::Images::default().animation_max_frames,
        |manager| manager.snapshot().settings().images.animation_max_frames,
    );
    let key = SeriesKey {
        satellite: series.satellite.clone(),
        product_type: series.product_type.clone(),
        channel: series.channel.clone(),
        region: series.region.clone(),
        rule: series.rule.clone(),
    };
    let rows = index::series(&services.database, &key, series.from, series.to, max_frames)
        .await
        .map_err(database_failure)?;
    let (rows, _) = keep_newest(rows, max_frames as usize);
    let mut frames: Vec<String> = rows.into_iter().map(|row| row.id).collect();
    if let Some(wanted) = &request.frame_ids {
        if wanted.len() > max_frames as usize {
            return Err(invalid_export(
                "frameIds",
                "More frames than an animation takes (images.animationMaxFrames).",
            ));
        }
        if wanted.iter().any(|id| !frames.contains(id)) {
            return Err(invalid_export(
                "frameIds",
                "A frame is not in the series and the range.",
            ));
        }
        // The order of the series, not the order of the request: an animation runs forward in time.
        frames.retain(|id| wanted.contains(id));
    }
    if frames.len() < MIN_FRAMES {
        return Err(invalid_export(
            "series",
            "An animation needs at least two frames; this range has fewer.",
        ));
    }
    let index = services.index.clone();
    let submitted = tokio::task::spawn_blocking(move || {
        index.animation_submit(Request {
            series,
            frames,
            output,
            automatic: false,
            stamp,
        })
    })
    .await
    .map_err(blocking_failed)?;
    let view = submitted.map_err(submit_failure)?;
    Ok(json_response(StatusCode::ACCEPTED, &JobBody::from(&view)))
}

/// `GET /api/v1/animations/exports/{id}`: where a job is.
pub(crate) async fn status(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let view = services.index.animation_job(&id).ok_or_else(not_found)?;
    Ok(json_response(StatusCode::OK, &JobBody::from(&view)))
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CancelBody {
    outcome: &'static str,
    job: JobBody,
}

/// `DELETE /api/v1/animations/exports/{id}`: cancels a job. A waiting job is cancelled at once
/// (`cancelled`); a running one is told to stop and ends at its next frame (`requested`); a job that
/// has ended is left as it is (`finished`).
pub(crate) async fn cancel(
    State(context): State<ApiContext>,
    Path(id): Path<String>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let outcome = services.index.animation_cancel(&id).ok_or_else(not_found)?;
    let view = services.index.animation_job(&id).ok_or_else(not_found)?;
    let outcome = match outcome {
        CancelOutcome::Cancelled => "cancelled",
        CancelOutcome::Requested => "requested",
        CancelOutcome::Finished(_) => "finished",
    };
    Ok(json_response(
        StatusCode::OK,
        &CancelBody {
            outcome,
            job: JobBody::from(&view),
        },
    ))
}

#[derive(Debug, Serialize)]
struct Mp4Body {
    state: &'static str,
    reason: Option<String>,
    encoder: Option<String>,
}

#[derive(Debug, Serialize)]
struct RangeBody {
    min: u32,
    max: u32,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct LimitsBody {
    fps: RangeBody,
    max_side: RangeBody,
    dwell_last_ms: RangeBody,
    default_fps: u32,
    default_max_side: u32,
    default_dwell_last_ms: u32,
    max_frames: u32,
    max_export_bytes: u64,
}

#[derive(Debug, Serialize)]
struct LayoutBody {
    id: &'static str,
    panels: usize,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CompositionBody {
    layouts: Vec<LayoutBody>,
    transition_styles: Vec<&'static str>,
    sheet_formats: Vec<&'static str>,
    max_panels: usize,
    hold_ms: RangeBody,
    transition_ms: RangeBody,
    default_hold_ms: u32,
    default_transition_ms: u32,
    max_side: RangeBody,
    max_output_frames: usize,
    tolerance_seconds: u64,
}

#[derive(Debug, Serialize)]
struct CapabilitiesBody {
    gif: bool,
    mp4: Mp4Body,
    limits: LimitsBody,
    composition: CompositionBody,
}

/// `GET /api/v1/animations/capabilities`: what can be exported. GIF is always available; MP4 is
/// `unsupported` with its reason until a working `ffmpeg` program is configured. The program is
/// probed (`-version`, 5 seconds at most) the first time and when its path changes.
pub(crate) async fn capabilities(
    State(context): State<ApiContext>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let index = services.index.clone();
    let (found, settings) = tokio::task::spawn_blocking(move || {
        (index.animation_capabilities(), index.animation_settings())
    })
    .await
    .map_err(blocking_failed)?;
    let max_frames = context.config().manager.as_ref().map_or_else(
        || swr_config::Images::default().animation_max_frames,
        |manager| manager.snapshot().settings().images.animation_max_frames,
    );
    Ok(json_response(
        StatusCode::OK,
        &CapabilitiesBody {
            gif: found.gif,
            composition: CompositionBody {
                layouts: [Layout::Side, Layout::Grid2x2, Layout::Grid3x3]
                    .into_iter()
                    .map(|layout| LayoutBody {
                        id: layout.name(),
                        panels: layout.capacity(),
                    })
                    .collect(),
                transition_styles: vec![Style::CrossFade.name(), Style::Wipe.name()],
                sheet_formats: vec![Format::Png.name(), Format::Jpeg.name()],
                max_panels: MAX_PANELS,
                hold_ms: RangeBody {
                    min: 0,
                    max: MAX_HOLD_MS,
                },
                transition_ms: RangeBody {
                    min: *TRANSITION_MS.start(),
                    max: *TRANSITION_MS.end(),
                },
                default_hold_ms: crate::compositions::DEFAULT_HOLD_MS,
                default_transition_ms: crate::compositions::DEFAULT_TRANSITION_MS,
                max_side: RangeBody {
                    min: MIN_SIDE,
                    max: settings
                        .preview_max_side
                        .min(settings.composition_max_side)
                        .max(MIN_SIDE),
                },
                max_output_frames: MAX_OUTPUT_FRAMES,
                tolerance_seconds: MATCH_TOLERANCE.as_secs(),
            },
            mp4: Mp4Body {
                state: if found.mp4.available {
                    "available"
                } else {
                    "unsupported"
                },
                reason: found.mp4.reason,
                encoder: found.mp4.encoder,
            },
            limits: LimitsBody {
                fps: RangeBody {
                    min: *FPS.start(),
                    max: *FPS.end(),
                },
                max_side: RangeBody {
                    min: MIN_SIDE,
                    max: settings.preview_max_side.max(MIN_SIDE),
                },
                dwell_last_ms: RangeBody {
                    min: 0,
                    max: MAX_DWELL_MS,
                },
                default_fps: DEFAULT_FPS,
                default_max_side: DEFAULT_SIDE,
                default_dwell_last_ms: DEFAULT_DWELL_MS,
                max_frames,
                max_export_bytes: settings.max_export_bytes,
            },
        },
    ))
}

// ---- the channel -------------------------------------------------------------------------------

/// Publishes `animation.export` until `shutdown` triggers: the job body at every change of state
/// and, while a job runs, at every frame. The channel is lossy and bounded per client
/// (`DropOldest`); the state of a job is always readable with `GET`.
pub(crate) async fn publish(context: ApiContext, shutdown: ShutdownSignal) {
    let Some(services) = context.images().cloned() else {
        return;
    };
    let events = services.index.animation_events().subscribe(64);
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            delivery = events.recv() => {
                let Some(delivery) = delivery else { return };
                if let Ok(data) = serde_json::to_string(&JobBody::from(&delivery.event)) {
                    context.event_bus().publish(ChannelEvent::new(
                        ANIMATION_EXPORT_CHANNEL,
                        SystemTime::now(),
                        data,
                    ));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::{Duration, UNIX_EPOCH};

    use axum::response::IntoResponse;
    use swr_core::{
        BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
        ProfileOverrides, StandardState, ThreadManager,
    };
    use swr_image::ImageIndex;
    use swr_image::animation::State as JobState;
    use swr_image_proc::animation::OutputError;
    use swr_storage::ProductRemoved;
    use swr_storage::db::{Database, DatabaseOptions};

    use super::*;
    use crate::access::AccessPolicy;
    use crate::assets::{Asset, AssetSource};
    use crate::system::SystemStatus;

    struct NoAssets;

    impl AssetSource for NoAssets {
        fn get(&self, _name: &str) -> Option<Asset> {
            None
        }
    }

    #[test]
    fn every_way_a_job_is_not_accepted_has_its_status() {
        let status = |error| submit_failure(error).into_response().status();
        // The fifth waiting job is told to come back later.
        assert_eq!(status(SubmitError::Busy), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(
            status(SubmitError::Stopped),
            StatusCode::SERVICE_UNAVAILABLE
        );
        assert_eq!(status(SubmitError::NoFrames), StatusCode::BAD_REQUEST);
        assert_eq!(
            status(SubmitError::Unsupported("no program".to_owned())),
            StatusCode::UNPROCESSABLE_ENTITY
        );
        assert_eq!(
            status(SubmitError::Output(OutputError {
                field: "fps",
                reason: "x"
            })),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(not_found().into_response().status(), StatusCode::NOT_FOUND);
    }

    #[test]
    fn a_job_is_told_with_its_error_only_when_it_failed() {
        let view = |state, code: Option<&'static str>| JobView {
            id: "7".to_owned(),
            state,
            format: Format::Gif,
            frames_done: 2,
            frames_total: 5,
            frames_skipped: 1,
            product_id: None,
            code,
            reason: code.map(|_| "why".to_owned()),
            queued_at: UNIX_EPOCH,
            marked: swr_image::animation::Marked::NotAsked,
        };
        let running = serde_json::to_value(JobBody::from(&view(JobState::Running, None))).unwrap();
        assert_eq!(running["state"], "running");
        assert_eq!(running["error"], serde_json::Value::Null);
        assert_eq!(
            (
                running["framesDone"].as_u64(),
                running["framesTotal"].as_u64()
            ),
            (Some(2), Some(5))
        );
        let failed = serde_json::to_value(JobBody::from(&view(
            JobState::Failed,
            Some("image.export_failed"),
        )))
        .unwrap();
        assert_eq!(failed["error"]["code"], "image.export_failed");
        assert_eq!(failed["error"]["message"], "why");
        assert_eq!(running["marked"], "notAsked");
        assert_eq!(running["markedError"], serde_json::Value::Null);
        let mut copy = view(JobState::Done, None);
        copy.marked = swr_image::animation::Marked::Failed("too large".to_owned());
        let copy = serde_json::to_value(JobBody::from(&copy)).unwrap();
        assert_eq!(
            (copy["marked"].as_str(), copy["markedError"].as_str()),
            (Some("failed"), Some("too large"))
        );
    }

    #[tokio::test]
    async fn the_progress_of_a_job_is_published_on_the_export_channel() {
        let dir = tempfile::tempdir().unwrap();
        let threads = ThreadManager::new();
        let database = Database::open_config(
            &swr_config::Database::default(),
            dir.path(),
            DatabaseOptions::default(),
            &threads,
            EventBus::new(),
        );
        let root = dir.path().to_path_buf();
        let index = ImageIndex::start(
            database.clone(),
            Arc::new(move |_| root.clone()),
            &EventBus::new(),
            &EventBus::<ProductRemoved>::new(),
            8,
            swr_image::WorkerOptions::fixed(16),
            &threads,
        )
        .unwrap();
        let bus = EventBus::new();
        let context = ApiContext::new(
            BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
            Platform::from_description(
                PlatformDescription::from_identification(
                    PlatformInfo::new(None, None, "x86_64", None),
                    OsFamily::Linux,
                ),
                &ProfileOverrides::new(),
            ),
            SystemStatus::new(StandardState::Running, UNIX_EPOCH),
            UNIX_EPOCH,
            Arc::new(NoAssets),
            AccessPolicy::loopback(),
            bus.clone(),
        )
        .with_images(index.clone(), database.clone());
        let notices = bus.subscribe(16);
        let shutdown = ShutdownSignal::new();
        let task = tokio::spawn(publish(context, shutdown.clone()));
        // The task subscribes when it first runs.
        tokio::time::sleep(Duration::from_millis(50)).await;
        index.animation_events().publish(JobView {
            id: "3".to_owned(),
            state: JobState::Running,
            format: Format::Mp4,
            frames_done: 4,
            frames_total: 10,
            frames_skipped: 0,
            product_id: None,
            code: None,
            reason: None,
            queued_at: UNIX_EPOCH,
            marked: swr_image::animation::Marked::Encoding,
        });
        let delivery = tokio::time::timeout(Duration::from_secs(5), notices.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(delivery.event.channel(), ANIMATION_EXPORT_CHANNEL);
        let data: serde_json::Value = serde_json::from_str(delivery.event.data()).unwrap();
        assert_eq!(data["id"], "3");
        assert_eq!(data["state"], "running");
        assert_eq!(data["format"], "mp4");
        assert_eq!(data["marked"], "encoding");
        assert_eq!(
            (data["framesDone"].as_u64(), data["framesTotal"].as_u64()),
            (Some(4), Some(10))
        );
        shutdown.trigger();
        task.await.unwrap();
        assert!(index.shutdown());
        let _ = database.shutdown(Duration::from_secs(5));
        let _ = threads.shutdown(Duration::from_secs(5));
    }

    #[test]
    fn the_output_defaults_and_unknown_formats() {
        let request = |format: Option<&str>| CreateRequest {
            series: SeriesRequest {
                satellite: "goes-19".to_owned(),
                product_type: "image-abi".to_owned(),
                channel: None,
                region: None,
                rule: None,
                from: "2026-11-14T00:00:00Z".to_owned(),
                to: "2026-11-15T00:00:00Z".to_owned(),
            },
            frame_ids: None,
            fps: None,
            max_side: None,
            format: format.map(str::to_owned),
            dwell_last_ms: None,
            write_times: None,
            utc_offset_minutes: None,
        };
        let output = output_of(&request(None)).unwrap();
        assert_eq!(
            (
                output.format,
                output.fps,
                output.max_side,
                output.dwell_last_ms
            ),
            (Format::Gif, 8, 768, 500)
        );
        assert_eq!(
            output_of(&request(Some("mp4"))).unwrap().format,
            Format::Mp4
        );
        assert!(output_of(&request(Some("webm"))).is_err());
    }
}

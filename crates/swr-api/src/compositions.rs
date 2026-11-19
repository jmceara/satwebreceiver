// SPDX-License-Identifier: GPL-3.0-or-later

//! The comparison resources (task 250): ask for a **multi-panel animation** (2 side by side, 2 x 2 or
//! 3 x 3 product lines over the same range), a **transition animation** between two renditions of the
//! same scans (a cross-fade or a wipe), or a **contact sheet** (one labelled still picture of several
//! renditions of one scan). They are jobs of the same queue as the exports of task 222, followed with
//! `GET /api/v1/animations/exports/{id}` and the `animation.export` channel, and make derived
//! products the gallery lists.
//!
//! A request names product lines (the criteria of a series, as the series resource takes them) or,
//! for a contact sheet, products; the server resolves the frames and checks that a sheet's pictures
//! are renditions of one scan. A client never names a file.

use std::time::{Duration, SystemTime};

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::Response;
use serde::Deserialize;
use swr_image::animation::{
    FrameRef, Line, LineFacts, MATCH_TOLERANCE, Panels, Sheet, SheetPanel, Transition, Work,
};
use swr_image::series::{MAX_RANGE, keep_newest};
use swr_image_proc::animation::job::DEFAULT_SIDE;
use swr_image_proc::animation::layout::MAX_PANELS;
use swr_image_proc::animation::{Format, Layout, Output, Style, Timing};
use swr_storage::index::{self, Media, SeriesKey};

use crate::animations::{
    DEFAULT_DWELL_MS, DEFAULT_FPS, JobBody, invalid_export, moment, optional_member,
    submit_failure, text_member,
};
use crate::enhance::blocking_failed;
use crate::json::JsonBody;
use crate::products::{database_failure, is_valid_id, services};
use crate::response::{ApiFailure, json_response};
use crate::system::ApiContext;

/// Path of the composition requests (`POST` asks for one).
pub const ANIMATION_COMPOSITIONS_PATH: &str = "/api/v1/animations/compositions";

/// Fewest frames of the first line of a panel animation.
const MIN_FRAMES: usize = 2;
/// Hold of each rendition of a transition that does not say, in milliseconds.
pub(crate) const DEFAULT_HOLD_MS: u32 = 800;
/// Duration of a transition that does not say, in milliseconds.
pub(crate) const DEFAULT_TRANSITION_MS: u32 = 1_000;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct LineRequest {
    satellite: String,
    product_type: String,
    #[serde(default)]
    channel: Option<String>,
    #[serde(default)]
    region: Option<String>,
    #[serde(default)]
    rule: Option<String>,
    #[serde(default)]
    label: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct RangeRequest {
    from: String,
    to: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TransitionRequest {
    #[serde(default)]
    style: Option<String>,
    #[serde(default)]
    hold_ms: Option<u32>,
    #[serde(default)]
    transition_ms: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum CompositionRequest {
    /// Several product lines in a grid.
    Panels {
        range: RangeRequest,
        lines: Vec<LineRequest>,
        layout: String,
        #[serde(default)]
        fps: Option<u32>,
        #[serde(default)]
        max_side: Option<u32>,
        #[serde(default)]
        format: Option<String>,
        #[serde(default)]
        dwell_last_ms: Option<u32>,
    },
    /// Two renditions of the same scans, one changed to the other.
    Transition {
        range: RangeRequest,
        lines: Vec<LineRequest>,
        #[serde(default)]
        transition: Option<TransitionRequest>,
        #[serde(default)]
        fps: Option<u32>,
        #[serde(default)]
        max_side: Option<u32>,
        #[serde(default)]
        format: Option<String>,
    },
    /// One labelled still picture of several renditions of one scan.
    ContactSheet {
        product_ids: Vec<String>,
        #[serde(default)]
        labels: Option<Vec<Option<String>>>,
        #[serde(default)]
        max_side: Option<u32>,
        #[serde(default)]
        format: Option<String>,
    },
}

fn images_max_frames(context: &ApiContext) -> u32 {
    context.config().manager.as_ref().map_or_else(
        || swr_config::Images::default().animation_max_frames,
        |manager| manager.snapshot().settings().images.animation_max_frames,
    )
}

fn facts_of(request: &LineRequest, field: &str) -> Result<LineFacts, ApiFailure> {
    Ok(LineFacts {
        satellite: text_member(&format!("{field}.satellite"), &request.satellite)?,
        product_type: text_member(&format!("{field}.productType"), &request.product_type)?,
        channel: optional_member(&format!("{field}.channel"), request.channel.as_deref())?,
        region: optional_member(&format!("{field}.region"), request.region.as_deref())?,
        rule: optional_member(&format!("{field}.rule"), request.rule.as_deref())?,
    })
}

/// The range of a request, checked as the series resource checks its query.
fn range_of(request: &RangeRequest) -> Result<(SystemTime, SystemTime), ApiFailure> {
    let from = moment("range.from", &request.from)?;
    let to = moment("range.to", &request.to)?;
    match to.duration_since(from) {
        Ok(span) if span.is_zero() => Err(invalid_export("range.to", "to must be after from.")),
        Ok(span) if span > MAX_RANGE => {
            Err(invalid_export("range.to", "The range is at most 7 days."))
        }
        Ok(_) => Ok((from, to)),
        Err(_) => Err(invalid_export("range.to", "to must be after from.")),
    }
}

/// The product lines of a request with their frames in the range: the newest `max_frames` of each.
async fn lines_of(
    context: &ApiContext,
    requests: &[LineRequest],
    (from, to): (SystemTime, SystemTime),
) -> Result<Vec<Line>, ApiFailure> {
    let services = services(context)?;
    let max_frames = images_max_frames(context);
    let mut lines = Vec::new();
    for (position, request) in requests.iter().enumerate() {
        let facts = facts_of(request, &format!("lines[{position}]"))?;
        let key = SeriesKey {
            satellite: facts.satellite.clone(),
            product_type: facts.product_type.clone(),
            channel: facts.channel.clone(),
            region: facts.region.clone(),
            rule: facts.rule.clone(),
        };
        let rows = index::series(&services.database, &key, from, to, max_frames)
            .await
            .map_err(database_failure)?;
        let (rows, _) = keep_newest(rows, max_frames as usize);
        lines.push(Line {
            facts,
            label: request
                .label
                .as_deref()
                .map(str::trim)
                .filter(|text| !text.is_empty() && text.len() <= 64)
                .map(str::to_owned),
            frames: rows
                .into_iter()
                .map(|row| FrameRef {
                    id: row.id,
                    time: row.product_time,
                })
                .collect(),
        });
    }
    Ok(lines)
}

fn format_of(
    name: Option<&str>,
    default: Format,
    allowed: &[Format],
) -> Result<Format, ApiFailure> {
    let Some(name) = name else { return Ok(default) };
    Format::from_name(name)
        .filter(|format| allowed.contains(format))
        .ok_or_else(|| {
            invalid_export(
                "format",
                if allowed.contains(&Format::Gif) {
                    "The format is gif or mp4."
                } else {
                    "The format is png or jpeg."
                },
            )
        })
}

/// `POST /api/v1/animations/compositions`: queues a multi-panel animation, a transition animation or
/// a contact sheet. The answer is `202` with the job, as for an export. A line with no frame in the
/// range makes its panel a gap; the first line must have at least two frames.
#[allow(
    clippy::too_many_lines,
    reason = "one branch for each kind of composition"
)]
pub(crate) async fn create(
    State(context): State<ApiContext>,
    JsonBody(request): JsonBody<CompositionRequest>,
) -> Result<Response, ApiFailure> {
    let services = services(&context)?;
    let work = match request {
        CompositionRequest::Panels {
            range,
            lines,
            layout,
            fps,
            max_side,
            format,
            dwell_last_ms,
        } => {
            let layout = Layout::from_name(&layout).ok_or_else(|| {
                invalid_export("layout", "The layout is side, grid2x2 or grid3x3.")
            })?;
            if !layout.fits(lines.len()) {
                return Err(invalid_export(
                    "lines",
                    "The layout does not have this many panels: side has 2, grid2x2 up to 4 and grid3x3 up to 9.",
                ));
            }
            let range = range_of(&range)?;
            let resolved = lines_of(&context, &lines, range).await?;
            if resolved[0].frames.len() < MIN_FRAMES {
                return Err(invalid_export(
                    "lines[0]",
                    "The first line needs at least two frames in the range: it sets the frames of the animation.",
                ));
            }
            Work::Panels(Panels {
                from: range.0,
                to: range.1,
                layout,
                lines: resolved,
                output: Output {
                    format: format_of(format.as_deref(), Format::Gif, &[Format::Gif, Format::Mp4])?,
                    fps: fps.unwrap_or(DEFAULT_FPS),
                    max_side: max_side.unwrap_or(DEFAULT_SIDE),
                    dwell_last_ms: dwell_last_ms.unwrap_or(DEFAULT_DWELL_MS),
                },
            })
        }
        CompositionRequest::Transition {
            range,
            lines,
            transition,
            fps,
            max_side,
            format,
        } => {
            if lines.len() != 2 {
                return Err(invalid_export(
                    "lines",
                    "A transition changes one rendition to another: give two lines.",
                ));
            }
            let (style, hold_ms, transition_ms) = match transition {
                Some(timing) => (
                    timing.style,
                    timing.hold_ms.unwrap_or(DEFAULT_HOLD_MS),
                    timing.transition_ms.unwrap_or(DEFAULT_TRANSITION_MS),
                ),
                None => (None, DEFAULT_HOLD_MS, DEFAULT_TRANSITION_MS),
            };
            let style = match style.as_deref() {
                None => Style::CrossFade,
                Some(name) => Style::from_name(name).ok_or_else(|| {
                    invalid_export("transition.style", "The style is crossfade or wipe.")
                })?,
            };
            let range = range_of(&range)?;
            let resolved = lines_of(&context, &lines, range).await?;
            if resolved[0].frames.is_empty() || resolved[1].frames.is_empty() {
                return Err(invalid_export(
                    "lines",
                    "Both renditions need frames in the range.",
                ));
            }
            let fps = fps.unwrap_or(DEFAULT_FPS);
            Work::Transition(Transition {
                from: range.0,
                to: range.1,
                style,
                timing: Timing {
                    fps,
                    hold_ms,
                    transition_ms,
                },
                lines: resolved,
                output: Output {
                    format: format_of(format.as_deref(), Format::Gif, &[Format::Gif, Format::Mp4])?,
                    fps,
                    max_side: max_side.unwrap_or(DEFAULT_SIDE),
                    dwell_last_ms: 0,
                },
            })
        }
        CompositionRequest::ContactSheet {
            product_ids,
            labels,
            max_side,
            format,
        } => {
            if product_ids.len() < 2 || product_ids.len() > MAX_PANELS {
                return Err(invalid_export(
                    "productIds",
                    "A contact sheet has from 2 to 9 pictures.",
                ));
            }
            if labels.as_ref().is_some_and(|l| l.len() > product_ids.len()) {
                return Err(invalid_export("labels", "More labels than pictures."));
            }
            let mut panels = Vec::new();
            let mut first_time: Option<SystemTime> = None;
            for (position, id) in product_ids.iter().enumerate() {
                if !is_valid_id(id) {
                    return Err(invalid_export(
                        "productIds",
                        "A product identifier is 32 hexadecimal characters.",
                    ));
                }
                let product = index::get(&services.database, id)
                    .await
                    .map_err(database_failure)?
                    .filter(|product| product.entry.media == Media::Image)
                    .ok_or_else(|| {
                        invalid_export("productIds", "A picture is not a product of the index.")
                    })?;
                let time = product.entry.product_time;
                let first = *first_time.get_or_insert(time);
                let apart = time
                    .duration_since(first)
                    .or_else(|_| first.duration_since(time))
                    .unwrap_or(Duration::ZERO);
                if apart > MATCH_TOLERANCE {
                    return Err(invalid_export(
                        "productIds",
                        "The pictures are not renditions of one scan: their times are more than 60 seconds apart.",
                    ));
                }
                panels.push(SheetPanel {
                    id: id.clone(),
                    label: labels
                        .as_ref()
                        .and_then(|l| l.get(position).cloned().flatten())
                        .map(|text| text.trim().to_owned())
                        .filter(|text| !text.is_empty() && text.len() <= 64),
                });
            }
            Work::Sheet(Sheet {
                panels,
                format: format_of(format.as_deref(), Format::Png, &[Format::Png, Format::Jpeg])?,
                max_side: max_side.unwrap_or(DEFAULT_SIDE),
            })
        }
    };
    let index = services.index.clone();
    let submitted = tokio::task::spawn_blocking(move || index.animation_submit_work(work))
        .await
        .map_err(blocking_failed)?;
    let view = submitted.map_err(submit_failure)?;
    Ok(json_response(StatusCode::ACCEPTED, &JobBody::from(&view)))
}

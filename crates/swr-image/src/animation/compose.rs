// SPDX-License-Identifier: GPL-3.0-or-later

//! Comparison animations and contact sheets (task 250), made from the same previews, jobs, writers
//! and storage as the animation of one series (task 222).
//!
//! - **Panels**: several product lines over the same range in a grid (2 side by side, 2 x 2, 3 x 3),
//!   every panel labelled with its product and the UTC time of the frame it shows. The first line
//!   sets the frames; each other line puts in its panel the frame whose scan time is closest and
//!   within the tolerance ([`super::MATCH_TOLERANCE`], the 60 seconds of the RGB composition), each
//!   frame once. Where a line has no frame that close the panel is a **gap** that says so: it is
//!   never filled with a frame of another time.
//! - **Transition**: two renditions of the same scans, matched the same way; for each scan the first
//!   rendition is held, changed to the second by a cross-fade or a wipe, and the second is held. A scan
//!   missing one of the renditions is left out and counted.
//! - **Contact sheet**: one still picture (PNG or JPEG) of up to nine renditions of one scan, labelled,
//!   as a derived product that the gallery lists with a thumbnail (PNG).
//!
//! The pictures of a composition are reduced to **one size** (the common scale): the frames are never
//! enlarged, and one of another proportion is centred in its cell on black. The whole picture fits the
//! longest side of the request, which the hardware profile caps ([`super::Settings`]).

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::SystemTime;

use serde_json::{Value, json};
use swr_image_proc::animation::layout::{
    Geometry, GeometryError, Plane, geometry, match_times, sheet_grid,
};
use swr_image_proc::animation::transition::{self, Moment};
use swr_image_proc::animation::{Format, Style};
use swr_storage::index::{IndexEntry, IndexedProduct};
use swr_storage::layout::{self, PARTIAL_SUFFIX};

use super::job::{
    Context, Described, Failure, Frames, Partial, Plan, Read, check_size, failed, make_file,
    skips_json, store_product,
};
use super::{
    KIND, Line, LineFacts, MATCH_TOLERANCE, Panels, SHEET_KIND, Sheet, Transition, frames, marked,
};
use crate::ImageIndex;
use crate::rendition::{Image, downscale};

/// The text of a label for what a line shows: the operator's own text, else the satellite, the
/// channel or the product type, and the region.
fn describe(facts: &LineFacts, label: Option<&String>) -> String {
    if let Some(text) = label.filter(|text| !text.trim().is_empty()) {
        return text.trim().to_owned();
    }
    let mut parts = vec![facts.satellite.to_ascii_uppercase()];
    parts.push(
        facts
            .channel
            .clone()
            .unwrap_or_else(|| facts.product_type.clone()),
    );
    if let Some(region) = &facts.region {
        parts.push(region.clone());
    }
    if let Some(rule) = &facts.rule {
        parts.push(format!("[{rule}]"));
    }
    parts.join(" ")
}

/// The label of a product of a contact sheet when the operator gave none.
fn describe_entry(entry: &IndexEntry) -> String {
    describe(
        &LineFacts {
            satellite: entry.satellite.clone().unwrap_or_default(),
            product_type: entry.product_type.clone(),
            channel: entry.channel.clone(),
            region: entry.region.clone(),
            rule: entry.rule.clone(),
        },
        None,
    )
}

/// A time as a label shows it: `2026-11-14 12:00Z`.
fn stamp(time: SystemTime) -> String {
    let text = layout::utc_timestamp(time);
    let text = text.replace('T', " ");
    // Without the seconds: the scans of a line are minutes apart.
    match text.rfind(':') {
        Some(at) if text.ends_with('Z') && at > 11 => format!("{}Z", &text[..at]),
        _ => text,
    }
}

fn plane_of(image: &Image) -> Plane {
    Plane {
        width: image.width,
        height: image.height,
        channels: if image.channels == 1 { 1 } else { 3 },
        pixels: frames::samples(image),
    }
}

/// `image` reduced to fit in `width` x `height` (never enlarged, the proportion kept) and centred on
/// black in a plane of that size with `channels` samples per pixel.
fn fit_cell(image: Image, width: u32, height: u32, channels: u8) -> Plane {
    let (w, h) = (
        u64::from(image.width.max(1)),
        u64::from(image.height.max(1)),
    );
    let image = if image.width <= width && image.height <= height {
        image
    } else {
        let (new_w, new_h) = if w * u64::from(height) > h * u64::from(width) {
            (u64::from(width), (h * u64::from(width) / w).max(1))
        } else {
            ((w * u64::from(height) / h).max(1), u64::from(height))
        };
        downscale::resize(
            &image,
            u32::try_from(new_w).unwrap_or(width),
            u32::try_from(new_h).unwrap_or(height),
        )
    };
    let picture = plane_of(&image);
    let mut cell = Plane::filled(width, height, channels, [0, 0, 0]);
    cell.blit(
        (width - picture.width.min(width)) / 2,
        (height - picture.height.min(height)) / 2,
        &picture,
    );
    cell
}

fn too_small(error: GeometryError) -> Failure {
    match error {
        GeometryError::TooSmall => failed(
            "image.export_failed",
            "the pictures would be too small: ask for a larger size or fewer panels",
        ),
    }
}

/// The first picture of a line that can be read.
fn first_picture(context: &Context<'_>, line: &Line) -> Result<Option<Image>, Failure> {
    for frame in &line.frames {
        match context.product(&frame.id).and_then(|p| context.decode(&p)) {
            Ok(image) => return Ok(Some(image)),
            Err(Read::Cancelled) => return Err(Failure::Cancelled),
            Err(Read::Skip(_)) => {}
        }
    }
    Ok(None)
}

fn series_json(line: &Line) -> Value {
    json!({
        "satellite": line.facts.satellite,
        "productType": line.facts.product_type,
        "channel": line.facts.channel,
        "region": line.facts.region,
        "rule": line.facts.rule,
        "label": line.label,
    })
}

fn image_of(plane: Plane) -> Image {
    Image {
        width: plane.width,
        height: plane.height,
        channels: plane.channels,
        pixels: plane.pixels,
    }
}

// ---- panels ------------------------------------------------------------------------------------

/// The frames of a multi-panel animation: one composed picture for each frame of the first line.
struct PanelFrames<'a> {
    context: &'a Context<'a>,
    panels: &'a Panels,
    /// For each other line, the index of the frame of that line in the panel of each reference frame.
    matches: Vec<Vec<Option<usize>>>,
    geometry: Geometry,
    channels: u8,
    gaps: u32,
}

impl<'a> PanelFrames<'a> {
    fn new(context: &'a Context<'a>, panels: &'a Panels) -> Result<(Self, Plan), Failure> {
        let reference: Vec<SystemTime> = panels.lines[0].frames.iter().map(|f| f.time).collect();
        let matches = panels.lines[1..]
            .iter()
            .map(|line| {
                let times: Vec<SystemTime> = line.frames.iter().map(|f| f.time).collect();
                match_times(&reference, &times, MATCH_TOLERANCE)
            })
            .collect();
        // The proportions come from the first line; the picture has colour when any line has.
        let mut frame_size = None;
        let mut colour = false;
        for (position, line) in panels.lines.iter().enumerate() {
            if let Some(image) = first_picture(context, line)? {
                colour |= frames::is_colour(&image);
                if position == 0 {
                    frame_size = Some((image.width, image.height));
                }
            }
        }
        let frame_size = frame_size.ok_or_else(|| {
            failed(
                "image.export_no_frames",
                "no frame of the first line could be read, so there is nothing to animate",
            )
        })?;
        let geometry = geometry(panels.layout.grid(), frame_size, context.output.max_side)
            .map_err(too_small)?;
        let plan = Plan {
            size: (geometry.width, geometry.height),
            colour,
        };
        Ok((
            Self {
                context,
                panels,
                matches,
                geometry,
                channels: if colour { 3 } else { 1 },
                gaps: 0,
            },
            plan,
        ))
    }

    /// The frame of line `line` that goes in the panel of reference frame `index`.
    fn frame_of(&self, line: usize, index: usize) -> Option<usize> {
        if line == 0 {
            Some(index)
        } else {
            self.matches[line - 1][index]
        }
    }

    /// The record of what each panel showed: the frame identifiers of every line, `null` where the
    /// panel was a gap.
    fn lines_record(&self) -> Value {
        Value::Array(
            self.panels
                .lines
                .iter()
                .enumerate()
                .map(|(position, line)| {
                    let shown: Vec<Value> = (0..self.panels.lines[0].frames.len())
                        .map(|index| {
                            self.frame_of(position, index)
                                .map_or(Value::Null, |j| json!(line.frames[j].id))
                        })
                        .collect();
                    let mut record = series_json(line);
                    record["frames"] = Value::Array(shown);
                    record
                })
                .collect(),
        )
    }
}

impl Frames for PanelFrames<'_> {
    fn len(&self) -> usize {
        self.panels.lines[0].frames.len()
    }

    fn begin(&mut self) {
        self.gaps = 0;
    }

    fn gaps(&self) -> u32 {
        self.gaps
    }

    fn get(&mut self, index: usize) -> Result<Image, Read> {
        let g = self.geometry.clone();
        let mut canvas = Plane::filled(g.width, g.height, self.channels, [0, 0, 0]);
        let clock = self.panels.lines[0].frames[index].time;
        for (position, line) in self.panels.lines.iter().enumerate() {
            let (x, y) = g.origins[position];
            let picture_y = y + g.label_height;
            let name = describe(&line.facts, line.label.as_ref());
            let frame = self.frame_of(position, index).map(|j| &line.frames[j]);
            let drawn = match frame {
                Some(frame) => {
                    match self
                        .context
                        .product(&frame.id)
                        .and_then(|product| self.context.decode(&product))
                    {
                        Ok(image) => Some((image, frame.time)),
                        Err(Read::Cancelled) => return Err(Read::Cancelled),
                        Err(Read::Skip(_)) => None,
                    }
                }
                None => None,
            };
            if let Some((image, time)) = drawn {
                let cell = fit_cell(image, g.cell_width, g.cell_height, self.channels);
                canvas.blit(x, picture_y, &cell);
                canvas.label(
                    x,
                    y,
                    g.cell_width,
                    g.scale,
                    &format!("{name} {}", stamp(time)),
                );
            } else {
                self.gaps += 1;
                let text = if frame.is_none() {
                    format!("NO FRAME NEAR {}", stamp(clock))
                } else {
                    "PICTURE NOT READ".to_owned()
                };
                canvas.gap_tile(x, picture_y, g.cell_width, g.cell_height, g.scale, &text);
                canvas.label(x, y, g.cell_width, g.scale, &name);
            }
        }
        Ok(image_of(canvas))
    }

    fn id(&self, index: usize) -> String {
        self.panels.lines[0].frames[index].id.clone()
    }
}

pub(super) fn run_panels(
    index: &ImageIndex,
    id: u64,
    panels: &Panels,
    cancel: &Arc<AtomicBool>,
) -> Result<(String, u32), Failure> {
    let settings = index.shared.animations.settings();
    let context = Context {
        index,
        id,
        cancel,
        settings: &settings,
        output: panels.output,
    };
    let (mut source, plan) = PanelFrames::new(&context, panels)?;
    let (partial, written) = make_file(&context, &mut source, plan)?;
    let first = context
        .product(&written.frames[0])
        .map_err(|_| failed("image.export_failed", "the first frame left the index"))?;
    let output = panels.output;
    let lines = source.lines_record();
    let params = json!({
        "kind": "panels",
        "layout": panels.layout.name(),
        "from": layout::utc_timestamp(panels.from),
        "to": layout::utc_timestamp(panels.to),
        "toleranceSeconds": MATCH_TOLERANCE.as_secs(),
        "lines": lines,
        "format": output.format.name(),
        "fps": output.fps,
        "maxSide": output.max_side,
        "dwellLastMs": output.dwell_last_ms,
        "width": plan.size.0,
        "height": plan.size.1,
        "encoder": written.encoder,
        "palette": written.palette,
        "frames": written.frames,
        "panelGaps": written.gaps,
        "skipped": skips_json(&written),
    });
    // One parent for each line: the first frame of it that went into a panel.
    let parents = panels
        .lines
        .iter()
        .enumerate()
        .filter_map(|(position, line)| {
            (0..source.len())
                .find_map(|i| source.frame_of(position, i))
                .map(|j| (format!("line{}", position + 1), line.frames[j].id.clone()))
        })
        .collect();
    let described = Described {
        rule: None,
        first: &first,
        title: first.entry.title.clone(),
        kind: KIND,
        tag: "panels",
        format: output.format,
        size: plan.size,
        params,
        parents,
        frames: written.frames.len(),
        fields: vec![
            ("layout".to_owned(), panels.layout.name().to_owned()),
            ("lines".to_owned(), panels.lines.len().to_string()),
            ("fps".to_owned(), output.fps.to_string()),
            ("max_side".to_owned(), output.max_side.to_string()),
            ("dwell_last_ms".to_owned(), output.dwell_last_ms.to_string()),
            ("frame_count".to_owned(), written.frames.len().to_string()),
            ("panel_gaps".to_owned(), written.gaps.to_string()),
            ("encoder".to_owned(), written.encoder.clone()),
            ("palette".to_owned(), written.palette.to_owned()),
        ],
        thumbnails: false,
    };
    let copy = marked::prepare(&context, &mut source, plan, &written, &described)?;
    let product = store_product(index, &described, &partial)?;
    marked::finish(index, id, &product, copy);
    Ok((product, written.skipped()))
}

// ---- transition --------------------------------------------------------------------------------

/// The two pictures of a scan of a transition, or why they could not be read.
type Loaded = Result<(Plane, Plane), &'static str>;

/// The frames of a transition animation: for each scan the first rendition held, changed to the
/// second, and the second held.
struct TransitionFrames<'a> {
    context: &'a Context<'a>,
    transition: &'a Transition,
    /// The frames of the two lines that go together: the index in the first line and in the second.
    pairs: Vec<(usize, usize)>,
    moments: Vec<Moment>,
    geometry: Geometry,
    channels: u8,
    /// The pictures of the scan being shown, or why they could not be read.
    cache: Option<(usize, Loaded)>,
    unmatched: usize,
}

impl<'a> TransitionFrames<'a> {
    fn new(context: &'a Context<'a>, transition: &'a Transition) -> Result<(Self, Plan), Failure> {
        let (a, b) = (&transition.lines[0], &transition.lines[1]);
        let a_times: Vec<SystemTime> = a.frames.iter().map(|f| f.time).collect();
        let b_times: Vec<SystemTime> = b.frames.iter().map(|f| f.time).collect();
        let matched = match_times(&a_times, &b_times, MATCH_TOLERANCE);
        let pairs: Vec<(usize, usize)> = matched
            .iter()
            .enumerate()
            .filter_map(|(i, j)| j.map(|j| (i, j)))
            .collect();
        if pairs.is_empty() {
            return Err(failed(
                "image.export_no_frames",
                "no scan has a frame of both renditions within 60 seconds, so there is nothing to change",
            ));
        }
        let moments = transition::moments(pairs.len(), transition.timing);
        if moments.len() > transition::MAX_OUTPUT_FRAMES {
            return Err(failed(
                "image.export_failed",
                "too many frames: use fewer scans, a shorter hold or transition, or a lower speed",
            ));
        }
        context.total(moments.len());
        let (first, second) = (first_picture(context, a)?, first_picture(context, b)?);
        let first = first.ok_or_else(|| {
            failed(
                "image.export_no_frames",
                "no frame of the first rendition could be read",
            )
        })?;
        let colour = frames::is_colour(&first) || second.as_ref().is_some_and(frames::is_colour);
        let geometry = geometry((1, 1), (first.width, first.height), context.output.max_side)
            .map_err(too_small)?;
        let plan = Plan {
            size: (geometry.width, geometry.height),
            colour,
        };
        let unmatched = a.frames.len() - pairs.len();
        Ok((
            Self {
                context,
                transition,
                pairs,
                moments,
                geometry,
                channels: if colour { 3 } else { 1 },
                cache: None,
                unmatched,
            },
            plan,
        ))
    }

    fn load(&self, scan: usize) -> Result<(Plane, Plane), Read> {
        let (i, j) = self.pairs[scan];
        let g = &self.geometry;
        let read = |line: usize, frame: usize| -> Result<Plane, Read> {
            let id = &self.transition.lines[line].frames[frame].id;
            let product = self.context.product(id)?;
            let image = self.context.decode(&product)?;
            Ok(fit_cell(image, g.cell_width, g.cell_height, self.channels))
        };
        Ok((read(0, i)?, read(1, j)?))
    }
}

impl Frames for TransitionFrames<'_> {
    fn len(&self) -> usize {
        self.moments.len()
    }

    fn get(&mut self, index: usize) -> Result<Image, Read> {
        let moment = self.moments[index];
        if self.cache.as_ref().map(|(scan, _)| *scan) != Some(moment.scan) {
            let loaded = match self.load(moment.scan) {
                Ok(pair) => Ok(pair),
                Err(Read::Cancelled) => return Err(Read::Cancelled),
                Err(Read::Skip(reason)) => Err(reason),
            };
            self.cache = Some((moment.scan, loaded));
        }
        let Some((_, loaded)) = &self.cache else {
            return Err(Read::Skip("no picture"));
        };
        let (a, b) = match loaded {
            Ok(pair) => pair,
            Err(reason) => return Err(Read::Skip(reason)),
        };
        let g = &self.geometry;
        let picture = match moment.weight {
            0 => a.clone(),
            256.. => b.clone(),
            weight => match self.transition.style {
                Style::CrossFade => transition::crossfade(a, b, weight),
                Style::Wipe => {
                    let edge = (u64::from(weight) * u64::from(g.cell_width) + 128) / 256;
                    let edge = u32::try_from(edge).unwrap_or(g.cell_width);
                    transition::wipe(a, b, edge.clamp(1, g.cell_width.saturating_sub(1).max(1)))
                }
            },
        };
        let mut canvas = Plane::filled(g.width, g.height, self.channels, [0, 0, 0]);
        canvas.blit(0, g.label_height, &picture);
        let (i, _) = self.pairs[moment.scan];
        let shown = usize::from(moment.weight >= 128);
        let line = &self.transition.lines[shown];
        let time = self.transition.lines[0].frames[i].time;
        canvas.label(
            0,
            0,
            g.width,
            g.scale,
            &format!(
                "{} {}",
                describe(&line.facts, line.label.as_ref()),
                stamp(time)
            ),
        );
        Ok(image_of(canvas))
    }

    fn id(&self, index: usize) -> String {
        let (i, _) = self.pairs[self.moments[index].scan];
        self.transition.lines[0].frames[i].id.clone()
    }
}

pub(super) fn run_transition(
    index: &ImageIndex,
    id: u64,
    transition: &Transition,
    cancel: &Arc<AtomicBool>,
) -> Result<(String, u32), Failure> {
    let settings = index.shared.animations.settings();
    let context = Context {
        index,
        id,
        cancel,
        settings: &settings,
        output: transition.output,
    };
    let (mut source, plan) = TransitionFrames::new(&context, transition)?;
    let (partial, mut written) = make_file(&context, &mut source, plan)?;
    written.missing = u32::try_from(source.unmatched).unwrap_or(u32::MAX);
    let first = context
        .product(&written.frames[0])
        .map_err(|_| failed("image.export_failed", "the first frame left the index"))?;
    let output = transition.output;
    let pairs: Vec<Value> = source
        .pairs
        .iter()
        .map(|(i, j)| {
            json!([
                transition.lines[0].frames[*i].id,
                transition.lines[1].frames[*j].id
            ])
        })
        .collect();
    let timing = transition.timing;
    let params = json!({
        "kind": "transition",
        "style": transition.style.name(),
        "holdMs": timing.hold_ms,
        "transitionMs": timing.transition_ms,
        "from": layout::utc_timestamp(transition.from),
        "to": layout::utc_timestamp(transition.to),
        "toleranceSeconds": MATCH_TOLERANCE.as_secs(),
        "lines": transition.lines.iter().map(series_json).collect::<Vec<_>>(),
        "pairs": pairs,
        "scansWithoutBoth": source.unmatched,
        "format": output.format.name(),
        "fps": output.fps,
        "maxSide": output.max_side,
        "width": plan.size.0,
        "height": plan.size.1,
        "encoder": written.encoder,
        "palette": written.palette,
        "framesWritten": source.len(),
        "framesSkipped": written.skipped(),
        "skipped": skips_json(&written),
    });
    let mut parents: Vec<(String, String)> = Vec::new();
    if let Some((i, j)) = source.pairs.first() {
        parents.push((
            "first".to_owned(),
            transition.lines[0].frames[*i].id.clone(),
        ));
        parents.push((
            "second".to_owned(),
            transition.lines[1].frames[*j].id.clone(),
        ));
    }
    let described = Described {
        rule: None,
        first: &first,
        title: first.entry.title.clone(),
        kind: KIND,
        tag: transition.style.name(),
        format: output.format,
        size: plan.size,
        params,
        parents,
        frames: source.len(),
        fields: vec![
            ("style".to_owned(), transition.style.name().to_owned()),
            ("hold_ms".to_owned(), timing.hold_ms.to_string()),
            ("transition_ms".to_owned(), timing.transition_ms.to_string()),
            ("fps".to_owned(), output.fps.to_string()),
            ("scans".to_owned(), source.pairs.len().to_string()),
            ("encoder".to_owned(), written.encoder.clone()),
            ("palette".to_owned(), written.palette.to_owned()),
        ],
        thumbnails: false,
    };
    let copy = marked::prepare(&context, &mut source, plan, &written, &described)?;
    let product = store_product(index, &described, &partial)?;
    marked::finish(index, id, &product, copy);
    Ok((product, written.skipped()))
}

// ---- contact sheet -----------------------------------------------------------------------------

#[allow(
    clippy::too_many_lines,
    reason = "one pass: read the pictures, lay them out, encode, store"
)]
pub(super) fn run_sheet(
    index: &ImageIndex,
    id: u64,
    sheet: &Sheet,
    cancel: &Arc<AtomicBool>,
) -> Result<(String, u32), Failure> {
    let settings = index.shared.animations.settings();
    let context = Context {
        index,
        id,
        cancel,
        settings: &settings,
        output: swr_image_proc::animation::Output {
            format: sheet.format,
            fps: 1,
            max_side: sheet.max_side,
            dwell_last_ms: 0,
        },
    };
    // The renditions that are still in the index and can be read, in the order asked.
    let mut pictures: Vec<(IndexedProduct, Option<Image>, String)> = Vec::new();
    for (done, panel) in sheet.panels.iter().enumerate() {
        let product = context.product(&panel.id);
        let (product, image) = match product {
            Ok(product) => {
                let image = match context.decode(&product) {
                    Ok(image) => Some(image),
                    Err(Read::Cancelled) => return Err(Failure::Cancelled),
                    Err(Read::Skip(_)) => None,
                };
                (Some(product), image)
            }
            Err(Read::Cancelled) => return Err(Failure::Cancelled),
            Err(Read::Skip(_)) => (None, None),
        };
        context.progress(done + 1, 0);
        if let Some(product) = product {
            let label = panel
                .label
                .clone()
                .filter(|text| !text.trim().is_empty())
                .unwrap_or_else(|| describe_entry(&product.entry));
            pictures.push((product, image, label));
        }
    }
    let Some(frame) = pictures
        .iter()
        .find_map(|(_, image, _)| image.as_ref())
        .map(|image| (image.width, image.height))
    else {
        return Err(failed(
            "image.export_no_frames",
            "no rendition could be read, so there is nothing to lay out",
        ));
    };
    let grid = sheet_grid(sheet.panels.len());
    let g = geometry(grid, frame, sheet.max_side).map_err(too_small)?;
    let colour = pictures
        .iter()
        .any(|(_, image, _)| image.as_ref().is_some_and(frames::is_colour));
    let channels = if colour { 3 } else { 1 };
    let mut canvas = Plane::filled(g.width, g.height, channels, [0, 0, 0]);
    let mut gaps = 0_u32;
    // A rendition that is not in the index any more is a gap of its place too.
    let missing = u32::try_from(sheet.panels.len() - pictures.len()).unwrap_or(u32::MAX);
    let mut shown: Vec<Value> = Vec::new();
    for (slot, (product, image, label)) in pictures.into_iter().enumerate() {
        let (x, y) = g.origins[slot];
        let picture_y = y + g.label_height;
        if let Some(image) = image {
            let cell = fit_cell(image, g.cell_width, g.cell_height, channels);
            canvas.blit(x, picture_y, &cell);
            canvas.label(
                x,
                y,
                g.cell_width,
                g.scale,
                &format!("{label} {}", stamp(product.entry.product_time)),
            );
        } else {
            gaps += 1;
            canvas.gap_tile(
                x,
                picture_y,
                g.cell_width,
                g.cell_height,
                g.scale,
                "PICTURE NOT READ",
            );
            canvas.label(x, y, g.cell_width, g.scale, &label);
        }
        shown.push(json!({"id": product.entry.id, "label": label,
            "time": layout::utc_timestamp(product.entry.product_time)}));
    }
    let first_id = shown
        .first()
        .and_then(|v| v["id"].as_str())
        .ok_or_else(|| failed("image.export_no_frames", "no rendition is in the index"))?
        .to_owned();
    let first = context
        .product(&first_id)
        .map_err(|_| failed("image.export_failed", "the first rendition left the index"))?;
    let bytes = match sheet.format {
        Format::Jpeg => {
            crate::rendition::encode::jpeg_channels(&canvas.pixels, g.width, g.height, channels, 90)
        }
        _ => crate::rendition::encode::png_channels(&canvas.pixels, g.width, g.height, channels),
    }
    .map_err(|_| failed("image.export_failed", "the picture could not be encoded"))?;
    let directory = (index.shared.directories)(swr_storage::Area::Derived);
    swr_core::permissions::create_data_dirs(&directory).map_err(|e| {
        failed(
            "image.export_failed",
            format!("the derived area is not writable ({})", e.kind()),
        )
    })?;
    let partial = Partial(directory.join(format!(
        ".sheet-{}-{}{}",
        std::process::id(),
        id,
        PARTIAL_SUFFIX
    )));
    std::fs::write(&partial.0, &bytes).map_err(|e| {
        failed(
            "image.export_failed",
            format!("the file could not be written ({})", e.kind()),
        )
    })?;
    check_size(&context, &partial)?;
    let skipped = gaps.saturating_add(missing);
    let params = json!({
        "kind": "contactSheet",
        "format": sheet.format.name(),
        "maxSide": sheet.max_side,
        "grid": [grid.0, grid.1],
        "width": g.width,
        "height": g.height,
        "toleranceSeconds": MATCH_TOLERANCE.as_secs(),
        "panels": shown,
        "panelsNotRead": gaps,
        "panelsMissing": missing,
    });
    let parents: Vec<(String, String)> = shown
        .iter()
        .enumerate()
        .filter_map(|(n, v)| {
            v["id"].as_str().map(|id| {
                (
                    if n == 0 { "first" } else { "panel" }.to_owned(),
                    id.to_owned(),
                )
            })
        })
        .collect();
    let described = Described {
        rule: None,
        first: &first,
        title: first.entry.title.clone(),
        kind: SHEET_KIND,
        tag: "sheet",
        format: sheet.format,
        size: (g.width, g.height),
        params,
        parents,
        frames: shown.len(),
        fields: vec![
            ("panels".to_owned(), shown.len().to_string()),
            ("grid".to_owned(), format!("{}x{}", grid.0, grid.1)),
            ("max_side".to_owned(), sheet.max_side.to_string()),
            ("panels_not_read".to_owned(), skipped.to_string()),
        ],
        thumbnails: sheet.format == Format::Png,
    };
    let copy = marked::prepare_sheet(
        &context,
        &canvas.pixels,
        (g.width, g.height),
        channels,
        &described,
    );
    let product = store_product(index, &described, &partial)?;
    marked::finish(index, id, &product, copy);
    context.progress(sheet.panels.len(), skipped as usize);
    Ok((product, skipped))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[test]
    fn labels_use_the_text_given_else_the_satellite_channel_region_and_rule() {
        let facts = LineFacts {
            satellite: "goes-19".to_owned(),
            product_type: "image-abi".to_owned(),
            channel: Some("C13".to_owned()),
            region: Some("Full Disk".to_owned()),
            rule: None,
        };
        assert_eq!(describe(&facts, None), "GOES-19 C13 Full Disk");
        assert_eq!(
            describe(&facts, Some(&"  False colour ".to_owned())),
            "False colour"
        );
        assert_eq!(
            describe(&facts, Some(&" ".to_owned())),
            "GOES-19 C13 Full Disk"
        );
        let bare = LineFacts {
            channel: None,
            region: None,
            rule: Some("fc".to_owned()),
            ..facts
        };
        assert_eq!(describe(&bare, None), "GOES-19 image-abi [fc]");
    }

    #[test]
    fn a_time_is_stamped_to_the_minute_in_utc() {
        let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000 + 45);
        assert_eq!(stamp(time), "2023-11-14 22:14Z");
    }

    #[test]
    fn a_picture_of_another_proportion_is_centred_on_black_and_never_enlarged() {
        let image = Image::gray(40, 10, vec![200; 400]);
        let cell = fit_cell(image, 100, 100, 1);
        assert_eq!((cell.width, cell.height), (100, 100));
        // Not enlarged: 40 x 10 in the middle of 100 x 100.
        let at = |x: usize, y: usize| cell.pixels[y * 100 + x];
        assert_eq!(at(50, 50), 200);
        assert_eq!(at(10, 50), 0);
        assert_eq!(at(50, 10), 0);
        assert_eq!(at(30, 45), 200);
        // A larger one is reduced to fit, the proportion kept.
        let large = Image::gray(200, 100, vec![100; 20_000]);
        let cell = fit_cell(large, 50, 50, 1);
        assert_eq!(cell.pixels[25 * 50 + 25], 100);
        assert_eq!(cell.pixels[2 * 50 + 25], 0);
        // A gray picture on a colour cell is replicated to the three channels.
        let colour = fit_cell(Image::gray(2, 2, vec![9; 4]), 2, 2, 3);
        assert_eq!(colour.pixels, [9; 12]);
    }
}

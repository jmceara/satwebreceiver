// SPDX-License-Identifier: GPL-3.0-or-later

//! The projection of map lines into the pixels of an image (task 246), with clipping at the edge of
//! the disk, simplification for a viewer, and a cache per navigation.

use std::sync::{Arc, Mutex, PoisonError};

use super::{Layer, Line, data, grid_lines};
use crate::georef::Georeference;

/// A line in the pixels of the full-size image: column and line of every point (a pixel centre is a
/// whole number).
pub type Polyline = Vec<(f32, f32)>;

/// The distance between two samples of a line, in thousandths of a degree (half a degree: a straight
/// edge of the data is followed as the curve it is on the image).
const SAMPLE_MILLI: i32 = 500;
/// Steps of the search for the limb.
const BISECTION: u32 = 18;
/// Navigations whose projected layers are kept.
const CACHE_ENTRIES: usize = 12;

struct Sample {
    lon: f64,
    lat: f64,
    pixel: Option<(f64, f64)>,
}

fn sample(georef: &dyn Georeference, lon: f64, lat: f64) -> Sample {
    Sample {
        lon,
        lat,
        pixel: georef.to_pixel(lat, lon),
    }
}

/// The point where the line from the visible sample `inside` to the invisible one `outside` leaves
/// the disk: found by bisection on the straight line in longitude and latitude.
fn limb(georef: &dyn Georeference, inside: &Sample, outside: &Sample) -> Option<(f64, f64)> {
    let (mut low, mut high) = (0.0_f64, 1.0_f64);
    let mut found = inside.pixel?;
    for _ in 0..BISECTION {
        let mid = f64::midpoint(low, high);
        let lon = inside.lon + (outside.lon - inside.lon) * mid;
        let lat = inside.lat + (outside.lat - inside.lat) * mid;
        match georef.to_pixel(lat, lon) {
            Some(pixel) => {
                found = pixel;
                low = mid;
            }
            None => high = mid,
        }
    }
    Some(found)
}

#[allow(clippy::cast_possible_truncation)]
fn point(pixel: (f64, f64)) -> (f32, f32) {
    (pixel.0 as f32, pixel.1 as f32)
}

fn finish(run: &mut Polyline, out: &mut Vec<Polyline>) {
    if run.len() >= 2 {
        out.push(std::mem::take(run));
    } else {
        run.clear();
    }
}

fn project_line(georef: &dyn Georeference, line: &Line, out: &mut Vec<Polyline>) {
    let mut run: Polyline = Vec::new();
    let mut previous: Option<Sample> = None;
    let mut step = |current: Sample, run: &mut Polyline, previous: &mut Option<Sample>| {
        match (previous.as_ref(), current.pixel) {
            (None, Some(px)) => run.push(point(px)),
            (Some(p), Some(px)) => {
                if p.pixel.is_none()
                    && let Some(entry) = limb(georef, &current, p)
                {
                    run.push(point(entry));
                }
                run.push(point(px));
            }
            (Some(p), None) => {
                if p.pixel.is_some() {
                    if let Some(edge) = limb(georef, p, &current) {
                        run.push(point(edge));
                    }
                    finish(run, out);
                }
            }
            (None, None) => {}
        }
        *previous = Some(current);
    };
    let mut points = line.iter().peekable();
    while let Some(&(lon, lat)) = points.next() {
        let (lon, lat) = (f64::from(lon) / 1000.0, f64::from(lat) / 1000.0);
        match points.peek() {
            Some(&&(next_lon, next_lat)) => {
                let (dx, dy) = (
                    f64::from(next_lon) / 1000.0 - lon,
                    f64::from(next_lat) / 1000.0 - lat,
                );
                let longest = dx.abs().max(dy.abs()) * 1000.0;
                #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                let parts = (longest / f64::from(SAMPLE_MILLI)).ceil().max(1.0) as u32;
                for k in 0..parts {
                    let t = f64::from(k) / f64::from(parts);
                    step(
                        sample(georef, lon + dx * t, lat + dy * t),
                        &mut run,
                        &mut previous,
                    );
                }
            }
            None => step(sample(georef, lon, lat), &mut run, &mut previous),
        }
    }
    finish(&mut run, out);
}

/// Projects `lines` (thousandths of a degree) into the pixels of the image `georef` describes. A line
/// is cut where it leaves the disk and its ends are put on the limb.
#[must_use]
pub fn project(georef: &dyn Georeference, lines: &[Line]) -> Vec<Polyline> {
    let mut out = Vec::new();
    for line in lines {
        project_line(georef, line, &mut out);
    }
    out
}

/// The lines of `layer` in the pixels of the full-size image, from the packaged data (or the graticule
/// every `grid_step` degrees), without any cache.
#[must_use]
fn project_layer(georef: &dyn Georeference, layer: Layer, grid_step: u32) -> Vec<Polyline> {
    match layer {
        Layer::Grid => project(georef, &grid_lines(grid_step)),
        other => data()
            .lines(other)
            .map_or_else(Vec::new, |lines| project(georef, lines)),
    }
}

type Key = (String, Layer, u32);

#[derive(Default)]
struct Cache {
    entries: Vec<(Key, Arc<Vec<Polyline>>)>,
}

#[cfg(not(test))]
fn cache() -> &'static Mutex<Cache> {
    static CACHE: std::sync::OnceLock<Mutex<Cache>> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(Cache::default()))
}

/// In tests each thread (each test) has its own cache, so tests running in parallel never clear or
/// evict each other's entries. One small cache leaked per test thread.
#[cfg(test)]
fn cache() -> &'static Mutex<Cache> {
    thread_local! {
        static CACHE: &'static Mutex<Cache> = Box::leak(Box::default());
    }
    CACHE.with(|cache| *cache)
}

/// The lines of `layer` projected for `georef`, from the cache of the last navigations when it has them
/// (the key is [`Georeference::key`], so the same satellite, region and navigation share the work). The
/// graticule step is part of the key of the graticule only.
#[must_use]
pub fn projected(
    georef: &Arc<dyn Georeference>,
    layer: Layer,
    grid_step: u32,
) -> Arc<Vec<Polyline>> {
    let step = if layer == Layer::Grid { grid_step } else { 0 };
    let key: Key = (georef.key(), layer, step);
    {
        let mut guard = cache().lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = guard.entries.iter().position(|(k, _)| *k == key) {
            let entry = guard.entries.remove(at);
            let found = Arc::clone(&entry.1);
            guard.entries.push(entry);
            return found;
        }
    }
    // Projected outside the lock: a second caller of the same key does the same work once more, which
    // costs time and never a wrong answer.
    let made = Arc::new(project_layer(georef.as_ref(), layer, grid_step));
    let mut guard = cache().lock().unwrap_or_else(PoisonError::into_inner);
    if guard.entries.len() >= CACHE_ENTRIES {
        guard.entries.remove(0);
    }
    guard.entries.push((key, Arc::clone(&made)));
    made
}

/// Empties the cache (tests).
#[cfg(test)]
pub(crate) fn clear_cache() {
    cache()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entries
        .clear();
}

/// Douglas-Peucker: the points that keep every removed point within `tolerance` pixels of the line.
#[must_use]
pub fn simplify(lines: &[Polyline], tolerance: f32) -> Vec<Polyline> {
    lines
        .iter()
        .map(|line| {
            if line.len() <= 2 {
                return line.clone();
            }
            let mut keep = vec![false; line.len()];
            keep[0] = true;
            keep[line.len() - 1] = true;
            let mut stack = vec![(0_usize, line.len() - 1)];
            while let Some((a, b)) = stack.pop() {
                let (mut worst, mut at) = (0.0_f32, 0_usize);
                for i in a + 1..b {
                    let d = distance_to_segment(line[i], line[a], line[b]);
                    if d > worst {
                        (worst, at) = (d, i);
                    }
                }
                if worst > tolerance {
                    keep[at] = true;
                    stack.push((a, at));
                    stack.push((at, b));
                }
            }
            line.iter()
                .zip(&keep)
                .filter(|(_, k)| **k)
                .map(|(p, _)| *p)
                .collect()
        })
        .collect()
}

pub(crate) fn distance_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length2 = dx * dx + dy * dy;
    let t = if length2 == 0.0 {
        0.0
    } else {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length2).clamp(0.0, 1.0)
    };
    let (cx, cy) = (a.0 + t * dx, a.1 + t * dy);
    (p.0 - cx).hypot(p.1 - cy)
}

/// Keeps the parts of `lines` that are in the image of `width` by `height` pixels or within `margin`
/// pixels of it: a point beyond that ends the run (after one point past it, so the line goes on to the
/// edge); a run with fewer than two points is dropped. For a viewer of a region image, whose pixels
/// are a small part of the projected lines.
#[must_use]
pub fn clip_to_view(lines: &[Polyline], width: f32, height: f32, margin: f32) -> Vec<Polyline> {
    let inside = |p: &(f32, f32)| {
        p.0 >= -margin && p.0 <= width + margin && p.1 >= -margin && p.1 <= height + margin
    };
    let mut out = Vec::new();
    for line in lines {
        let mut run: Polyline = Vec::new();
        let mut was_inside = false;
        for (i, p) in line.iter().enumerate() {
            if inside(p) {
                if !was_inside && i > 0 {
                    run.push(line[i - 1]);
                }
                run.push(*p);
                was_inside = true;
            } else {
                if was_inside {
                    run.push(*p);
                    if run.len() >= 2 {
                        out.push(std::mem::take(&mut run));
                    }
                }
                run.clear();
                was_inside = false;
            }
        }
        if run.len() >= 2 {
            out.push(run);
        }
    }
    out
}

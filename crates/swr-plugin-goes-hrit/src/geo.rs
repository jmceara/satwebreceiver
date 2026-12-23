// SPDX-License-Identifier: GPL-3.0-or-later

//! Geographic reference data for weather bulletins (task 213, ADR-019): UGC county and zone codes
//! with name, state, centroid, bounding box and boundary polygons; a table of places with
//! coordinates; resolution of a place or a point to the UGC codes bulletins use; and the
//! point-in-polygon test against the `LAT...LON` polygon of a short-fuse warning.
//!
//! The data are read from one compact file (format in `docs/protocols/weather-bulletins.md`,
//! derived by `tools/geo-reference/build_reference.py`) and work offline. Only the areas the file
//! covers are supported: a place or point outside them is [`Resolution::Unsupported`], never a
//! guessed zone. A centroid-only zone (no boundary in the file) can answer only within
//! [`APPROXIMATE_RADIUS_KM`] and the answer is marked [`Resolution::Approximate`].
//!
//! Coordinates are decimal degrees, latitude north positive and longitude east positive (west
//! negative). Polygons that cross the antimeridian are not supported.

use std::sync::OnceLock;

use crate::bulletin::Polygon;

/// File magic.
const MAGIC: &[u8; 4] = b"SWRG";
/// The only format version this loader reads.
pub const FORMAT_VERSION: u8 = 1;
/// A centroid-only zone answers only for points this close to its centroid.
pub const APPROXIMATE_RADIUS_KM: f64 = 25.0;
/// Tolerance of the edge test, in degrees (about a tenth of a millimetre).
const EDGE_EPSILON: f64 = 1e-9;

/// Why a reference file was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GeoError {
    /// Wrong magic.
    BadMagic,
    /// A format version this loader does not read.
    UnsupportedVersion(u8),
    /// The file ends inside a record.
    Truncated,
    /// A text field is not UTF-8, or a code is not a UGC code.
    BadRecord,
}

impl std::fmt::Display for GeoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::BadMagic => f.write_str("not a reference data file"),
            Self::UnsupportedVersion(v) => write!(f, "unsupported reference data version {v}"),
            Self::Truncated => f.write_str("reference data file is truncated"),
            Self::BadRecord => f.write_str("invalid record in reference data file"),
        }
    }
}

impl std::error::Error for GeoError {}

/// A point on the Earth.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Coord {
    /// Latitude, degrees north.
    pub lat: f64,
    /// Longitude, degrees east (west is negative).
    pub lon: f64,
}

/// A bounding box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BBox {
    /// Southern edge.
    pub min_lat: f64,
    /// Western edge.
    pub min_lon: f64,
    /// Northern edge.
    pub max_lat: f64,
    /// Eastern edge.
    pub max_lon: f64,
}

impl BBox {
    fn contains(&self, p: Coord) -> bool {
        p.lat >= self.min_lat
            && p.lat <= self.max_lat
            && p.lon >= self.min_lon
            && p.lon <= self.max_lon
    }
}

/// One county or zone of the reference data.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    /// The six-character UGC code: state, `C` or `Z`, three digits (`TXC201`, `TXZ213`).
    pub code: String,
    /// Display name.
    pub name: String,
    /// Centroid.
    pub centroid: Coord,
    /// Bounding box of the boundary (or of the centroid when there is no boundary).
    pub bbox: BBox,
    /// Boundary rings, each a list of vertices (outer rings and holes are not distinguished: the
    /// even-odd rule applies). Empty for a centroid-only zone.
    pub rings: Vec<Vec<Coord>>,
}

impl Zone {
    /// State (or marine area) code: the first two characters of the code.
    #[must_use]
    pub fn state(&self) -> &str {
        &self.code[..2]
    }

    /// `true` for a county (`C`), `false` for a zone (`Z`).
    #[must_use]
    pub fn is_county(&self) -> bool {
        self.code.as_bytes()[2] == b'C'
    }
}

/// A place name with coordinates.
#[derive(Clone, Debug, PartialEq)]
pub struct Place {
    /// Name.
    pub name: String,
    /// Two-letter state code.
    pub state: String,
    /// Location.
    pub at: Coord,
}

/// The codes a point or place resolves to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Codes {
    /// County code, if the data have the county containing the point.
    pub county: Option<String>,
    /// Public forecast zone code, if the data have the zone containing the point.
    pub zone: Option<String>,
}

/// The answer of a resolution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Resolution {
    /// The point lies inside the boundaries of these county and zone.
    Exact(Codes),
    /// No boundary contains the point, but the centroid of a boundary-less zone is within
    /// [`APPROXIMATE_RADIUS_KM`]: the code is a nearest-centroid estimate, not a containment.
    Approximate(Codes),
    /// The data do not cover the place or point.
    Unsupported,
}

/// Where a point lies relative to a polygon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointPosition {
    /// Strictly inside.
    Inside,
    /// Strictly outside.
    Outside,
    /// On an edge or a vertex.
    Edge,
}

/// Tests `p` against a ring (even-odd rule; the ring is closed implicitly). Fewer than three
/// vertices is always `Outside`.
#[must_use]
#[allow(clippy::many_single_char_names)]
pub fn point_in_ring(p: Coord, ring: &[Coord]) -> PointPosition {
    let n = ring.len();
    if n < 3 {
        return PointPosition::Outside;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (ring[j], ring[i]);
        if on_segment(p, a, b) {
            return PointPosition::Edge;
        }
        if (a.lat > p.lat) != (b.lat > p.lat) {
            let x = (b.lon - a.lon) * (p.lat - a.lat) / (b.lat - a.lat) + a.lon;
            if p.lon < x {
                inside = !inside;
            }
        }
        j = i;
    }
    if inside {
        PointPosition::Inside
    } else {
        PointPosition::Outside
    }
}

fn on_segment(p: Coord, a: Coord, b: Coord) -> bool {
    let cross = (b.lon - a.lon) * (p.lat - a.lat) - (b.lat - a.lat) * (p.lon - a.lon);
    if cross.abs() > EDGE_EPSILON {
        return false;
    }
    p.lon >= a.lon.min(b.lon) - EDGE_EPSILON
        && p.lon <= a.lon.max(b.lon) + EDGE_EPSILON
        && p.lat >= a.lat.min(b.lat) - EDGE_EPSILON
        && p.lat <= a.lat.max(b.lat) + EDGE_EPSILON
}

/// Converts a bulletin polygon (hundredths of a degree, longitude west positive) to a ring. A
/// longitude written with 100 or more degrees keeps its meaning; nothing is wrapped.
#[must_use]
pub fn ring_of_bulletin_polygon(polygon: &Polygon) -> Vec<Coord> {
    polygon
        .points
        .iter()
        .map(|&(lat, lon)| Coord {
            lat: f64::from(lat) / 100.0,
            lon: -(f64::from(lon) / 100.0),
        })
        .collect()
}

/// Tests a point against the polygon of a short-fuse warning. The closing vertex that bulletins
/// repeat is harmless.
#[must_use]
pub fn point_in_bulletin_polygon(p: Coord, polygon: &Polygon) -> PointPosition {
    point_in_ring(p, &ring_of_bulletin_polygon(polygon))
}

/// Great-circle distance in kilometres (haversine, mean Earth radius).
#[must_use]
pub fn distance_km(a: Coord, b: Coord) -> f64 {
    let (la1, la2) = (a.lat.to_radians(), b.lat.to_radians());
    let dlat = la2 - la1;
    let dlon = (b.lon - a.lon).to_radians();
    let h = (dlat / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlon / 2.0).sin().powi(2);
    2.0 * 6371.0088 * h.sqrt().asin()
}

/// Provenance recorded in the file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// Source description (publisher, file names).
    pub source: String,
    /// Source version label.
    pub version: String,
    /// Date of the source files, `YYYY-MM-DD`.
    pub date: String,
}

/// The loaded reference data.
#[derive(Clone, Debug)]
pub struct ReferenceData {
    /// Provenance.
    pub metadata: Metadata,
    zones: Vec<Zone>,
    places: Vec<Place>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], GeoError> {
        let end = self.pos.checked_add(n).ok_or(GeoError::Truncated)?;
        let s = self.bytes.get(self.pos..end).ok_or(GeoError::Truncated)?;
        self.pos = end;
        Ok(s)
    }

    fn u8(&mut self) -> Result<u8, GeoError> {
        Ok(self.take(1)?[0])
    }

    fn u16(&mut self) -> Result<u16, GeoError> {
        let b = self.take(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    fn u32(&mut self) -> Result<u32, GeoError> {
        let b = self.take(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    fn f32(&mut self) -> Result<f64, GeoError> {
        let b = self.take(4)?;
        Ok(f64::from(f32::from_le_bytes([b[0], b[1], b[2], b[3]])))
    }

    fn text(&mut self) -> Result<String, GeoError> {
        let n = usize::from(self.u8()?);
        String::from_utf8(self.take(n)?.to_vec()).map_err(|_| GeoError::BadRecord)
    }

    fn coord(&mut self) -> Result<Coord, GeoError> {
        let lat = self.f32()?;
        let lon = self.f32()?;
        Ok(Coord { lat, lon })
    }
}

fn valid_code(code: &str) -> bool {
    let b = code.as_bytes();
    b.len() == 6
        && b[0].is_ascii_uppercase()
        && b[1].is_ascii_uppercase()
        && (b[2] == b'C' || b[2] == b'Z')
        && b[3..].iter().all(u8::is_ascii_digit)
}

impl ReferenceData {
    /// Parses a reference file. Layout (little endian): `SWRG`, version `u8`, three length-prefixed
    /// (`u8`) texts (source, version, date), zone count `u32`, place count `u32`; each zone: code
    /// (6 bytes), name (`u8`-prefixed), centroid `f32 f32` (lat, lon), bbox `f32 x4` (min lat,
    /// min lon, max lat, max lon), ring count `u16`, per ring a `u32` vertex count and `f32 f32`
    /// vertices; each place: name, state (2 bytes), `f32 f32`.
    pub fn parse(bytes: &[u8]) -> Result<Self, GeoError> {
        let mut r = Reader { bytes, pos: 0 };
        if r.take(4)? != MAGIC {
            return Err(GeoError::BadMagic);
        }
        let version = r.u8()?;
        if version != FORMAT_VERSION {
            return Err(GeoError::UnsupportedVersion(version));
        }
        let metadata = Metadata {
            source: r.text()?,
            version: r.text()?,
            date: r.text()?,
        };
        let zone_count = r.u32()? as usize;
        let place_count = r.u32()? as usize;
        // Every record is longer than 8 bytes: reject counts the file cannot hold before allocating.
        if zone_count.saturating_add(place_count) > bytes.len() / 8 {
            return Err(GeoError::Truncated);
        }
        let mut zones = Vec::with_capacity(zone_count);
        for _ in 0..zone_count {
            let code = String::from_utf8(r.take(6)?.to_vec()).map_err(|_| GeoError::BadRecord)?;
            if !valid_code(&code) {
                return Err(GeoError::BadRecord);
            }
            let name = r.text()?;
            let centroid = r.coord()?;
            let (min_lat, min_lon) = (r.f32()?, r.f32()?);
            let (max_lat, max_lon) = (r.f32()?, r.f32()?);
            let ring_count = usize::from(r.u16()?);
            let mut rings = Vec::with_capacity(ring_count);
            for _ in 0..ring_count {
                let n = r.u32()? as usize;
                if n > (bytes.len() - r.pos) / 8 {
                    return Err(GeoError::Truncated);
                }
                let mut ring = Vec::with_capacity(n);
                for _ in 0..n {
                    ring.push(r.coord()?);
                }
                rings.push(ring);
            }
            zones.push(Zone {
                code,
                name,
                centroid,
                bbox: BBox {
                    min_lat,
                    min_lon,
                    max_lat,
                    max_lon,
                },
                rings,
            });
        }
        let mut places = Vec::with_capacity(place_count);
        for _ in 0..place_count {
            let name = r.text()?;
            let state = String::from_utf8(r.take(2)?.to_vec()).map_err(|_| GeoError::BadRecord)?;
            let at = r.coord()?;
            places.push(Place { name, state, at });
        }
        zones.sort_by(|a, b| a.code.cmp(&b.code));
        Ok(Self {
            metadata,
            zones,
            places,
        })
    }

    /// Every zone, ordered by code.
    #[must_use]
    pub fn zones(&self) -> &[Zone] {
        &self.zones
    }

    /// Every place.
    #[must_use]
    pub fn places(&self) -> &[Place] {
        &self.places
    }

    /// A zone by its UGC code (case-insensitive).
    #[must_use]
    pub fn zone(&self, code: &str) -> Option<&Zone> {
        let code = code.to_ascii_uppercase();
        self.zones
            .binary_search_by(|z| z.code.as_str().cmp(code.as_str()))
            .ok()
            .map(|i| &self.zones[i])
    }

    /// The places with this name (case-insensitive), optionally of one state.
    pub fn places_named<'a>(
        &'a self,
        name: &'a str,
        state: Option<&'a str>,
    ) -> impl Iterator<Item = &'a Place> + 'a {
        self.places.iter().filter(move |p| {
            p.name.eq_ignore_ascii_case(name)
                && state.is_none_or(|s| p.state.eq_ignore_ascii_case(s))
        })
    }

    /// Resolves a coordinate: containment in the boundaries first (one county and one zone at
    /// most), then the nearest centroid among boundary-less zones within
    /// [`APPROXIMATE_RADIUS_KM`]; otherwise [`Resolution::Unsupported`].
    #[must_use]
    pub fn resolve_point(&self, p: Coord) -> Resolution {
        let mut county = None;
        let mut zone = None;
        for z in &self.zones {
            if z.rings.is_empty() || !z.bbox.contains(p) {
                continue;
            }
            // A point on an edge belongs to the first zone (by code) that touches it.
            let hit = z
                .rings
                .iter()
                .fold(false, |acc, ring| match point_in_ring(p, ring) {
                    PointPosition::Edge => true,
                    PointPosition::Inside => !acc,
                    PointPosition::Outside => acc,
                });
            if hit {
                let slot = if z.is_county() {
                    &mut county
                } else {
                    &mut zone
                };
                if slot.is_none() {
                    *slot = Some(z.code.clone());
                }
            }
        }
        if county.is_some() || zone.is_some() {
            return Resolution::Exact(Codes { county, zone });
        }
        let nearest = |county: bool| {
            self.zones
                .iter()
                .filter(|z| z.rings.is_empty() && z.is_county() == county)
                .map(|z| (distance_km(p, z.centroid), z))
                .filter(|(d, _)| *d <= APPROXIMATE_RADIUS_KM)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .map(|(_, z)| z.code.clone())
        };
        let (county, zone) = (nearest(true), nearest(false));
        if county.is_some() || zone.is_some() {
            Resolution::Approximate(Codes { county, zone })
        } else {
            Resolution::Unsupported
        }
    }

    /// Resolves a place by name (and state). Unknown or ambiguous (several places of that name
    /// when no state is given) is [`Resolution::Unsupported`]: the caller must ask for a state.
    #[must_use]
    pub fn resolve_place(&self, name: &str, state: Option<&str>) -> Resolution {
        let mut it = self.places_named(name, state);
        match (it.next(), it.next()) {
            (Some(p), None) => self.resolve_point(p.at),
            _ => Resolution::Unsupported,
        }
    }
}

/// Reference data loaded on first use, so that start-up and reception never wait for it. The
/// loader runs once; a failure is kept and returned on every later call.
pub struct LazyReference {
    cell: OnceLock<Result<ReferenceData, GeoError>>,
    load: fn() -> Result<Vec<u8>, GeoError>,
}

impl LazyReference {
    /// A lazy reference over a function that reads the file bytes.
    #[must_use]
    pub const fn new(load: fn() -> Result<Vec<u8>, GeoError>) -> Self {
        Self {
            cell: OnceLock::new(),
            load,
        }
    }

    /// The data, loading them on the first call.
    pub fn get(&self) -> Result<&ReferenceData, GeoError> {
        self.cell
            .get_or_init(|| ReferenceData::parse(&(self.load)()?))
            .as_ref()
            .map_err(|e| *e)
    }

    /// `true` once the data were loaded (or failed to).
    #[must_use]
    pub fn is_loaded(&self) -> bool {
        self.cell.get().is_some()
    }
}

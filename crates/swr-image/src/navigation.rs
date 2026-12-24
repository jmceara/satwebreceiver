// SPDX-License-Identifier: GPL-3.0-or-later

//! Native geostationary navigation of GOES-R HRIT images (task 245): where each pixel of an image is
//! on Earth, in the projection the image was made in, with no reprojection.
//!
//! The model comes from the product record, where task 085 keeps the headers verbatim:
//!
//! - the **image navigation record** (LRIT header type 2, [LRIT-2-1] to [LRIT-2-5]): the projection
//!   name `geos(<sub-satellite longitude>)`, CFAC, LFAC, COFF and LOFF of the CGMS normalized
//!   geostationary projection (S1 §4.4.4). COFF and LOFF are relative to the segment the headers were
//!   taken from, so the segment's start column and line ([SEG-02]) are added;
//! - the **GOES-R fixed grid** of the ancillary text ([LRIT-IMG-03]): the sweep angle axis, the
//!   ellipsoid, the perspective point height and the scan angles of the first pixel and of one pixel
//!   (`x_add_offset`, `x_scale_factor`, `y_add_offset`, `y_scale_factor`). The integer COFF and LOFF of
//!   the record are those angles rounded down to a whole pixel (a full disk of 5 424 columns has
//!   its centre at 2 711.5, the record says 2 711); the fixed grid is used when it agrees with the
//!   record to within one pixel, and the record alone otherwise ([LRIT-IMG-15]).
//!
//! The formulas are those of the GOES-R Product User Guide (scan angles to latitude and longitude on
//! the GRS80 ellipsoid, and back), written for both sweep axes: GOES-R scans with the sweep on `x`;
//! the CGMS (Meteosat) convention has it on `y`. Nothing is guessed: an image whose record has no
//! navigation, an unknown projection, an unknown sweep axis or values out of their range is **not
//! georeferenced** ([`NavigationLookup::NotGeoreferenced`]).
//!
//! Pixel coordinates are 0-based and a whole number is the **centre** of a pixel (the GOES-R
//! `add_offset` is the angle of the centre of the first pixel; S1's `nint` maps a whole column to the
//! angle of its centre).
//!
//! The sun elevation ([`sun_elevation`]) uses the low-precision formulas of the Astronomical Almanac
//! (Michalsky 1988): the geometric elevation of the centre of the Sun seen from the centre of the
//! Earth, without refraction, to about 0.01° between 1950 and 2050.

use std::f64::consts::PI;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::extract::Record;

/// Equatorial radius of the GRS80 ellipsoid of the GOES-R fixed grid, metres (GOES-R PUG).
pub const GRS80_SEMI_MAJOR_M: f64 = 6_378_137.0;
/// Polar radius of the GRS80 ellipsoid, metres (GOES-R PUG).
pub const GRS80_SEMI_MINOR_M: f64 = 6_356_752.314_14;
/// Height of a GOES-R satellite above the equator, metres (GOES-R PUG).
pub const GOES_R_PERSPECTIVE_HEIGHT_M: f64 = 35_786_023.0;
/// Height of the satellite in the CGMS projection of the Himawari images: 42 164 km from the centre of
/// the Earth (S1 §4.4.3.2), metres above the equator.
pub const CGMS_PERSPECTIVE_HEIGHT_M: f64 = 42_164_000.0 - GRS80_SEMI_MAJOR_M;

/// [LRIT-IMG-18] what separates COFF and LOFF of a Himawari image from the 0-based centre of its disk,
/// in pixels: 0.5 on the 4 km files JMA publishes (COFF 1 375, centre of the disk 1 374.5).
const HIMAWARI_OFFSET_ORIGIN: f64 = 0.5;
/// Largest image side the navigation accepts (the LRIT image structure has 16-bit sizes).
const MAX_SIDE: u32 = 65_535;
/// How far the fixed grid of the ancillary text may be from the record and still be used, in pixels.
const FIXED_GRID_AGREEMENT_PX: f64 = 1.0;
/// How far the pixel size of the fixed grid may be from the record's, as a fraction.
const FIXED_GRID_SCALE_AGREEMENT: f64 = 1e-3;

/// The axis the instrument sweeps along (the GOES-R `sweep_angle_axis`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sweep {
    /// GOES-R: the east-west angle is measured first.
    X,
    /// CGMS and Meteosat: the north-south angle is measured first.
    Y,
}

impl Sweep {
    /// `x` or `y`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
        }
    }
}

/// Where the angles of the pixels come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NavigationSource {
    /// The GOES-R fixed grid of the ancillary text, checked against the navigation record.
    FixedGrid,
    /// The navigation record alone (CFAC, LFAC, COFF, LOFF).
    NavigationRecord,
}

impl NavigationSource {
    /// `fixed_grid` or `navigation_record`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::FixedGrid => "fixed_grid",
            Self::NavigationRecord => "navigation_record",
        }
    }
}

/// A point on Earth, geodetic, in degrees: latitude north positive, longitude east positive in
/// \[-180, 180).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GeoPoint {
    /// Latitude, degrees.
    pub latitude: f64,
    /// Longitude, degrees.
    pub longitude: f64,
}

/// The navigation of one image.
#[derive(Clone, Debug, PartialEq)]
pub struct Navigation {
    projection: String,
    sub_longitude: f64,
    sweep: Sweep,
    source: NavigationSource,
    columns: u32,
    lines: u32,
    /// Scan angle of the centre of column 0, and of one column, radians (east positive).
    x0: f64,
    dx: f64,
    /// Scan angle of the centre of line 0, and of one line, radians (north positive).
    y0: f64,
    dy: f64,
    semi_major: f64,
    semi_minor: f64,
    /// Distance from the centre of the Earth to the satellite, metres.
    orbit: f64,
}

/// What the record of an image gives.
#[derive(Clone, Debug, PartialEq)]
pub enum NavigationLookup {
    /// The image is georeferenced.
    Georeferenced(Navigation),
    /// It is not: the reason, a stable text.
    NotGeoreferenced(&'static str),
}

/// Record keys this module reads.
mod keys {
    pub const PROJECTION: &str = "lrit.navigation.projection";
    pub const CFAC: &str = "lrit.navigation.column_scaling";
    pub const LFAC: &str = "lrit.navigation.line_scaling";
    pub const COFF: &str = "lrit.navigation.column_offset";
    pub const LOFF: &str = "lrit.navigation.line_offset";
    pub const START_COLUMN: &str = "lrit.segment.start_column";
    pub const START_LINE: &str = "lrit.segment.start_line";
    pub const COLUMNS: &str = "image.columns";
    pub const LINES: &str = "image.lines";
    pub const SATELLITE: &str = "image.satellite";
    pub const ANCILLARY: &str = "lrit.ancillary";
}

/// The sub-satellite longitude of a projection name `geos(<longitude>)` (any case, spaces around).
fn geos_longitude(name: &str) -> Option<f64> {
    let name = name.trim();
    let open = name.find('(')?;
    if !name[..open].trim().eq_ignore_ascii_case("geos") || !name.ends_with(')') {
        return None;
    }
    let longitude: f64 = name[open + 1..name.len() - 1].trim().parse().ok()?;
    (longitude.is_finite() && (-180.0..=180.0).contains(&longitude)).then_some(longitude)
}

/// The number at the start of a value of the ancillary text (`35786023.000000 meter` → 35786023).
fn leading_number(value: &str) -> Option<f64> {
    let first = value.split_whitespace().next()?;
    let number: f64 = first.trim_end_matches(',').parse().ok()?;
    number.is_finite().then_some(number)
}

/// The value of `key` in an ancillary text (`key = value;key = value`), trimmed.
fn ancillary<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.split(';').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        k.trim().eq_ignore_ascii_case(key).then(|| v.trim())
    })
}

/// Whether a satellite name is one of the GOES-R series (GOES-16 to GOES-19), which scan with the
/// sweep on `x` (GOES-R PUG).
fn is_goes_r(satellite: &str) -> bool {
    satellite
        .strip_prefix("GOES-")
        .and_then(|n| n.parse::<u8>().ok())
        .is_some_and(|n| (16..=19).contains(&n))
}

/// The 0-based centre of the disk of a Himawari image of `lines` lines ([LRIT-IMG-18]). JMA repeats the
/// line offset of the whole image in every segment; the relay has also had it per segment. The centre of
/// a full disk is the centre of the image, which tells the two apart.
fn himawari_offsets(coff: f64, loff: f64, start_line: f64, lines: u32) -> (f64, f64) {
    let middle = f64::from(lines) / 2.0;
    let of_segment = loff + start_line;
    let loff = if (loff - middle).abs() <= (of_segment - middle).abs() {
        loff
    } else {
        of_segment
    };
    (coff - HIMAWARI_OFFSET_ORIGIN, loff - HIMAWARI_OFFSET_ORIGIN)
}

/// Whether a satellite name is one of the Himawari series, whose images follow the CGMS convention
/// (sweep on `y`, [LRIT-IMG-18]).
fn is_himawari(satellite: &str) -> bool {
    satellite
        .get(..9)
        .is_some_and(|s| s.eq_ignore_ascii_case("HIMAWARI-"))
}

fn integer(record: &Record, key: &str) -> Option<i32> {
    record.get(key)?.trim().parse().ok()
}

impl Navigation {
    /// The navigation of an image from its record.
    #[must_use]
    pub fn from_record(record: &Record) -> NavigationLookup {
        use NavigationLookup::NotGeoreferenced as No;
        let Some(projection) = record.get(keys::PROJECTION) else {
            return No("the image has no navigation record");
        };
        let Some(sub_longitude) = geos_longitude(projection) else {
            return No("the projection is not the normalized geostationary projection");
        };
        let (Some(cfac), Some(lfac), Some(coff), Some(loff)) = (
            integer(record, keys::CFAC),
            integer(record, keys::LFAC),
            integer(record, keys::COFF),
            integer(record, keys::LOFF),
        ) else {
            return No("the navigation record is incomplete");
        };
        if cfac == 0 || lfac == 0 {
            return No("the navigation record has a zero scaling factor");
        }
        let size = |key| {
            integer(record, key)
                .and_then(|v| u32::try_from(v).ok())
                .filter(|v| (1..=MAX_SIDE).contains(v))
        };
        let (Some(columns), Some(lines)) = (size(keys::COLUMNS), size(keys::LINES)) else {
            return No("the image size is not known");
        };
        let start = |key| integer(record, key).unwrap_or(0);
        // COFF and LOFF of a segment are counted from its own first column and line.
        let himawari = record.get(keys::SATELLITE).is_some_and(is_himawari);
        let mut coff = f64::from(coff) + f64::from(start(keys::START_COLUMN));
        let start_line = f64::from(start(keys::START_LINE));
        let mut loff = f64::from(loff) + start_line;
        if himawari {
            (coff, loff) = himawari_offsets(coff, loff - start_line, start_line, lines);
        }
        let text = record.get(keys::ANCILLARY).unwrap_or("");
        let sweep = match ancillary(text, "sweep_angle_axis") {
            Some(v) if v.eq_ignore_ascii_case("x") => Sweep::X,
            Some(v) if v.eq_ignore_ascii_case("y") => Sweep::Y,
            None if record.get(keys::SATELLITE).is_some_and(is_goes_r) => Sweep::X,
            None if himawari => Sweep::Y,
            Some(_) | None => return No("the sweep angle axis is not known"),
        };
        let number = |key| ancillary(text, key).and_then(leading_number);
        let semi_major = number("semi_major_axis").unwrap_or(GRS80_SEMI_MAJOR_M);
        let semi_minor = number("semi_minor_axis").unwrap_or(GRS80_SEMI_MINOR_M);
        let height = number("perspective_point_height").unwrap_or(if himawari {
            CGMS_PERSPECTIVE_HEIGHT_M
        } else {
            GOES_R_PERSPECTIVE_HEIGHT_M
        });
        let earth = 6_300_000.0..=6_400_000.0;
        if !earth.contains(&semi_major)
            || !earth.contains(&semi_minor)
            || semi_minor > semi_major
            || !(30_000_000.0..=40_000_000.0).contains(&height)
        {
            return No("the ellipsoid or the satellite height is out of range");
        }
        // S1 §4.4.4: c = COFF + x · 2^-16 · CFAC with x in degrees; LFAC counts lines southward.
        let degrees = PI / 180.0;
        let dx = 65_536.0 / f64::from(cfac) * degrees;
        let dy = -(65_536.0 / f64::from(lfac)) * degrees;
        let mut navigation = Self {
            projection: projection.trim().to_owned(),
            sub_longitude,
            sweep,
            source: NavigationSource::NavigationRecord,
            columns,
            lines,
            x0: -coff * dx,
            dx,
            y0: -loff * dy,
            dy,
            semi_major,
            semi_minor,
            orbit: height + semi_major,
        };
        if let (Some(x0), Some(dx), Some(y0), Some(dy)) = (
            number("x_add_offset"),
            number("x_scale_factor"),
            number("y_add_offset"),
            number("y_scale_factor"),
        ) {
            let agrees = |ours: f64, ours_step: f64, theirs: f64, theirs_step: f64| {
                ((theirs_step - ours_step) / ours_step).abs() <= FIXED_GRID_SCALE_AGREEMENT
                    && ((theirs - ours) / ours_step).abs() <= FIXED_GRID_AGREEMENT_PX
            };
            if agrees(navigation.x0, navigation.dx, x0, dx)
                && agrees(navigation.y0, navigation.dy, y0, dy)
            {
                navigation.x0 = x0;
                navigation.dx = dx;
                navigation.y0 = y0;
                navigation.dy = dy;
                navigation.source = NavigationSource::FixedGrid;
            }
        }
        NavigationLookup::Georeferenced(navigation)
    }

    /// The projection name, as in the record.
    #[must_use]
    pub fn projection(&self) -> &str {
        &self.projection
    }

    /// The sub-satellite longitude, degrees east.
    #[must_use]
    pub const fn sub_longitude(&self) -> f64 {
        self.sub_longitude
    }

    /// The sweep angle axis.
    #[must_use]
    pub const fn sweep(&self) -> Sweep {
        self.sweep
    }

    /// Where the pixel angles come from.
    #[must_use]
    pub const fn source(&self) -> NavigationSource {
        self.source
    }

    /// Width and height of the image, pixels.
    #[must_use]
    pub const fn size(&self) -> (u32, u32) {
        (self.columns, self.lines)
    }

    /// The scan angle of the centre of column 0 and of one column (east positive), radians.
    #[must_use]
    pub const fn column_angles(&self) -> (f64, f64) {
        (self.x0, self.dx)
    }

    /// The scan angle of the centre of line 0 and of one line (north positive), radians.
    #[must_use]
    pub const fn line_angles(&self) -> (f64, f64) {
        (self.y0, self.dy)
    }

    /// Semi-major and semi-minor axes of the ellipsoid, and the satellite height above the
    /// equator, metres.
    #[must_use]
    pub const fn ellipsoid(&self) -> (f64, f64, f64) {
        (
            self.semi_major,
            self.semi_minor,
            self.orbit - self.semi_major,
        )
    }

    /// The navigation of the same scan on an image of `columns` x `lines` pixels made from this one
    /// by the alignment of a composition (task 292, `swr_image_proc::compose::align`): the centre of
    /// pixel `i` of the new image is at `(i + 1/2) * s / g - 1/2` of this one (`s` this size, `g`
    /// the new one, on each axis), so the angle stays linear in the pixel with another origin and
    /// step. The same size is this navigation; a zero size is refused by returning it unchanged.
    #[must_use]
    pub fn scaled_to(&self, columns: u32, lines: u32) -> Self {
        if (columns, lines) == self.size() || columns == 0 || lines == 0 {
            return self.clone();
        }
        let rx = f64::from(self.columns) / f64::from(columns);
        let ry = f64::from(self.lines) / f64::from(lines);
        Self {
            columns,
            lines,
            x0: self.dx.mul_add(rx / 2.0 - 0.5, self.x0),
            dx: self.dx * rx,
            y0: self.dy.mul_add(ry / 2.0 - 0.5, self.y0),
            dy: self.dy * ry,
            ..self.clone()
        }
    }

    /// Whether `(column, line)` is inside the image (a pixel centre is a whole number; a pixel
    /// covers half a pixel on each side of it).
    #[must_use]
    pub fn contains(&self, column: f64, line: f64) -> bool {
        (-0.5..f64::from(self.columns) - 0.5).contains(&column)
            && (-0.5..f64::from(self.lines) - 0.5).contains(&line)
    }

    /// The point on Earth seen at `(column, line)`, or `None` when the line of sight misses the
    /// Earth (off the disk). The pixel may be outside the image: the projection goes on.
    #[must_use]
    pub fn to_geographic(&self, column: f64, line: f64) -> Option<GeoPoint> {
        let (sin_x, cos_x) = column.mul_add(self.dx, self.x0).sin_cos();
        let (sin_y, cos_y) = line.mul_add(self.dy, self.y0).sin_cos();
        // Direction of the line of sight from the satellite, in the frame of the GOES-R PUG.
        let (toward, across, up) = match self.sweep {
            Sweep::X => (cos_x * cos_y, -sin_x, cos_x * sin_y),
            Sweep::Y => (cos_x * cos_y, -sin_x * cos_y, sin_y),
        };
        let k = (self.semi_major / self.semi_minor).powi(2);
        let h = self.orbit;
        // The nearer intersection of the line of sight with the ellipsoid: a quadratic in the range.
        let quad = up.mul_add(k * up, toward.mul_add(toward, across * across));
        let lin = -2.0 * h * toward;
        let constant = h.mul_add(h, -self.semi_major * self.semi_major);
        let disc = lin.mul_add(lin, -4.0 * quad * constant);
        if disc < 0.0 {
            return None;
        }
        let range = (-lin - disc.sqrt()) / (2.0 * quad);
        let (sx, sy, sz) = (range * toward, range * across, range * up);
        let latitude = (k * sz / (h - sx).hypot(sy)).atan().to_degrees();
        let longitude = normalize_longitude(self.sub_longitude + (-sy).atan2(h - sx).to_degrees());
        Some(GeoPoint {
            latitude,
            longitude,
        })
    }

    /// The pixel `(column, line)` where `point` is seen, or `None` when the satellite cannot see it
    /// (beyond the limb). The pixel may be outside the image: see [`Self::contains`].
    #[must_use]
    pub fn to_pixel(&self, point: GeoPoint) -> Option<(f64, f64)> {
        if !point.latitude.is_finite()
            || !point.longitude.is_finite()
            || point.latitude.abs() > 90.0
        {
            return None;
        }
        let k = (self.semi_major / self.semi_minor).powi(2);
        let h = self.orbit;
        let phi_c = (point.latitude.to_radians().tan() / k).atan();
        let e2 = 1.0 - 1.0 / k;
        let rc = self.semi_minor / (1.0 - e2 * phi_c.cos().powi(2)).sqrt();
        let lambda = (point.longitude - self.sub_longitude).to_radians();
        let sx = h - rc * phi_c.cos() * lambda.cos();
        let sy = -rc * phi_c.cos() * lambda.sin();
        let sz = rc * phi_c.sin();
        if h * (h - sx) < sz.mul_add(k * sz, sy * sy) {
            return None;
        }
        let norm = sz.hypot(sx.hypot(sy));
        let (x, y) = match self.sweep {
            Sweep::X => ((-sy / norm).asin(), sz.atan2(sx)),
            Sweep::Y => ((-sy).atan2(sx), (sz / norm).asin()),
        };
        Some(((x - self.x0) / self.dx, (y - self.y0) / self.dy))
    }
}

impl swr_image_proc::Georeference for Navigation {
    fn to_pixel(&self, latitude: f64, longitude: f64) -> Option<(f64, f64)> {
        Navigation::to_pixel(
            self,
            GeoPoint {
                latitude,
                longitude,
            },
        )
    }

    fn to_geographic(&self, column: f64, line: f64) -> Option<(f64, f64)> {
        Navigation::to_geographic(self, column, line).map(|p| (p.latitude, p.longitude))
    }

    fn size(&self) -> (u32, u32) {
        Navigation::size(self)
    }

    fn key(&self) -> String {
        format!("{self:?}")
    }
}

/// A longitude in \[-180, 180).
fn normalize_longitude(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// The geometric elevation of the centre of the Sun above the horizon at `point` and `time`, degrees
/// (negative below it): the Astronomical Almanac's low-precision formulas, about 0.01° between 1950
/// and 2050, seen from the centre of the Earth and without refraction (near the horizon the Sun
/// looks about 0.5° higher than this).
#[must_use]
pub fn sun_elevation(point: GeoPoint, time: SystemTime) -> f64 {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(d) => d.as_secs_f64(),
        Err(e) => -e.duration().as_secs_f64(),
    };
    // Days from J2000.0 (2000-01-01 12:00 UT); the Unix epoch is JD 2 440 587.5.
    let n = seconds / 86_400.0 + 2_440_587.5 - 2_451_545.0;
    let mean_longitude = 0.985_647_4_f64.mul_add(n, 280.460).rem_euclid(360.0);
    let anomaly = 0.985_600_3_f64
        .mul_add(n, 357.528)
        .rem_euclid(360.0)
        .to_radians();
    let ecliptic =
        (0.020 * (2.0 * anomaly).sin() + 1.915 * anomaly.sin() + mean_longitude).to_radians();
    let obliquity = (-0.000_000_4_f64).mul_add(n, 23.439).to_radians();
    let right_ascension = (obliquity.cos() * ecliptic.sin()).atan2(ecliptic.cos());
    let declination = (obliquity.sin() * ecliptic.sin()).asin();
    // Greenwich mean sidereal time (Meeus 12.4, first two terms), degrees.
    let sidereal = 360.985_647_366_29_f64.mul_add(n, 280.460_618_37);
    let hour_angle = (sidereal + point.longitude).to_radians() - right_ascension;
    let latitude = point.latitude.to_radians();
    (latitude.sin() * declination.sin() + latitude.cos() * declination.cos() * hour_angle.cos())
        .clamp(-1.0, 1.0)
        .asin()
        .to_degrees()
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The headers of a real image of the capture of 2026-11-14, as task 085 keeps them.
    fn record(lines: &[(&str, &str)]) -> Record {
        let mut text = String::from("format=swr-product-record/1\n");
        for (k, v) in lines {
            text.push_str(k);
            text.push('=');
            text.push_str(v);
            text.push('\n');
        }
        Record::parse(&text).unwrap()
    }

    const FD_ANCILLARY: &str = "Time of frame start = 2026-11-14T17:00:20.8Z;Satellite = G19;Instrument = FM4;Channel = 13;Imaging Mode = ABI Mode 6;Region = Full Disk;Resolution = 2km at nadir;Segmented = yes;grid_mapping = goes_imager_projection;perspective_point_height = 35786023.000000 meter;semi_major_axis = 6378137.000000 meter;semi_minor_axis = 6356752.314140 meter;inverse_flattening = 298.257222 meter;latitude_of_projection_origin = 0.0 degree;longitude_of_projection_origin = -75.0 degree;sweep_angle_axis = x;x_scale_factor = 0.000056000 radian;x_add_offset = -0.151843995 radian;y_scale_factor = -0.000056000 radian;y_add_offset = 0.151843995 radian;x_image_bounds = -0.151871994, 0.151871994 radian;y_image_bounds = 0.151871994, -0.151871994 radian";
    const M1_ANCILLARY: &str = "Time of frame start = 2026-11-14T16:52:25.4Z;Satellite = G19;Instrument = FM4;Channel = 13;Imaging Mode = ABI Mode 6;Region = Mesoscale;Resolution = 2km at nadir;Segmented = no;grid_mapping = goes_imager_projection;perspective_point_height = 35786023.000000 meter;semi_major_axis = 6378137.000000 meter;semi_minor_axis = 6356752.314140 meter;inverse_flattening = 298.257222 meter;latitude_of_projection_origin = 0.0 degree;longitude_of_projection_origin = -75.0 degree;sweep_angle_axis = x;x_scale_factor = 0.000056000 radian;x_add_offset = -0.013972000 radian;y_scale_factor = -0.000056000 radian;y_add_offset = 0.119811997 radian;x_image_bounds = -0.014000000, 0.014000000 radian;y_image_bounds = 0.119840004, 0.091839999 radian";

    /// GOES-19 full disk, channel 13, headers of segment 0.
    fn goes19_full_disk() -> Navigation {
        let r = record(&[
            ("image.columns", "5424"),
            ("image.lines", "5424"),
            ("image.satellite", "GOES-19"),
            ("lrit.segment.start_column", "0"),
            ("lrit.segment.start_line", "0"),
            ("lrit.navigation.projection", "geos(-75.0)"),
            ("lrit.navigation.column_scaling", "20425338"),
            ("lrit.navigation.line_scaling", "20425338"),
            ("lrit.navigation.column_offset", "2711"),
            ("lrit.navigation.line_offset", "2711"),
            ("lrit.ancillary", FD_ANCILLARY),
        ]);
        georeferenced(&r)
    }

    fn georeferenced(r: &Record) -> Navigation {
        match Navigation::from_record(r) {
            NavigationLookup::Georeferenced(n) => n,
            NavigationLookup::NotGeoreferenced(reason) => panic!("{reason}"),
        }
    }

    fn close(a: f64, b: f64, tolerance: f64) -> bool {
        (a - b).abs() <= tolerance
    }

    /// The worked example of the GOES-R PUG (L1b, volume 3, §5.1.2.8): scan angles
    /// (-0.024052, 0.095340) rad of GOES-East at 75° W are 33.846162° N, 84.690932° W.
    #[test]
    fn the_worked_example_of_the_goes_r_pug_is_reproduced_both_ways() {
        let n = goes19_full_disk();
        let column = (-0.024_052 - n.x0) / n.dx;
        let line = (0.095_340 - n.y0) / n.dy;
        let p = n.to_geographic(column, line).unwrap();
        assert!(close(p.latitude, 33.846_162, 1e-5), "{p:?}");
        assert!(close(p.longitude, -84.690_932, 1e-5), "{p:?}");
        let (c, l) = n
            .to_pixel(GeoPoint {
                latitude: 33.846_162,
                longitude: -84.690_932,
            })
            .unwrap();
        assert!(close(c, column, 1e-3) && close(l, line, 1e-3), "{c} {l}");
    }

    #[test]
    fn the_full_disk_uses_the_fixed_grid_and_centres_the_sub_satellite_point() {
        let n = goes19_full_disk();
        assert_eq!(n.source(), NavigationSource::FixedGrid);
        assert_eq!(n.sweep(), Sweep::X);
        assert!(close(n.sub_longitude(), -75.0, 0.0));
        let (c, l) = n
            .to_pixel(GeoPoint {
                latitude: 0.0,
                longitude: -75.0,
            })
            .unwrap();
        // The centre of an even grid of 5 424 is between pixels 2 711 and 2 712 (the text gives the
        // angles to 1e-9 rad, 2e-5 of a pixel).
        assert!(close(c, 2711.5, 1e-3) && close(l, 2711.5, 1e-3), "{c} {l}");
        let p = n.to_geographic(2711.5, 2711.5).unwrap();
        assert!(
            close(p.latitude, 0.0, 1e-4) && close(p.longitude, -75.0, 1e-4),
            "{p:?}"
        );
    }

    #[test]
    fn pixel_to_ground_to_pixel_returns_the_same_pixel_over_the_whole_disk() {
        let n = goes19_full_disk();
        let mut checked = 0;
        for line in (0..5424).step_by(97) {
            for column in (0..5424).step_by(89) {
                let (c, l) = (f64::from(column), f64::from(line));
                if let Some(p) = n.to_geographic(c, l) {
                    let (c2, l2) = n.to_pixel(p).unwrap_or_else(|| panic!("{p:?}"));
                    assert!(
                        close(c, c2, 1e-6) && close(l, l2, 1e-6),
                        "{c},{l} → {c2},{l2}"
                    );
                    checked += 1;
                }
            }
        }
        assert!(checked > 2_000, "{checked}");
    }

    #[test]
    fn the_corners_of_the_full_disk_are_off_the_disk_and_the_limb_is_where_the_disk_ends() {
        let n = goes19_full_disk();
        for (c, l) in [(0.0, 0.0), (5423.0, 0.0), (0.0, 5423.0), (5423.0, 5423.0)] {
            assert_eq!(n.to_geographic(c, l), None, "{c},{l}");
        }
        // The full disk is cut to the Earth: along the equator the limb (8.70° of scan angle,
        // 81.3° of longitude from the sub-satellite point) is in the first and last columns.
        let edge = (0..2712)
            .find(|&c| n.to_geographic(f64::from(c), 2711.5).is_some())
            .unwrap();
        assert!(edge <= 2, "{edge}");
        let p = n.to_geographic(f64::from(edge), 2711.5).unwrap();
        assert!(close(p.longitude, -75.0 - 81.3, 2.0), "{p:?}");
        assert_eq!(n.to_geographic(-1.0, 2711.5), None);
        // Line 600 (6.77° north of the centre): the disk is about ±5.4° wide, from column ~1 000.
        let edge = (0..2712)
            .find(|&c| n.to_geographic(f64::from(c), 600.0).is_some())
            .unwrap();
        assert!((950..=1080).contains(&edge), "{edge}");
        // A point behind the Earth cannot be seen.
        assert_eq!(
            n.to_pixel(GeoPoint {
                latitude: 0.0,
                longitude: 105.0
            }),
            None
        );
    }

    #[test]
    fn a_mesoscale_sector_is_placed_by_its_offsets() {
        let n = georeferenced(&record(&[
            ("image.columns", "500"),
            ("image.lines", "500"),
            ("image.satellite", "GOES-19"),
            ("lrit.navigation.projection", "geos(-75.0)"),
            ("lrit.navigation.column_scaling", "20425338"),
            ("lrit.navigation.line_scaling", "20425338"),
            ("lrit.navigation.column_offset", "250"),
            ("lrit.navigation.line_offset", "2139"),
            ("lrit.ancillary", M1_ANCILLARY),
        ]));
        assert_eq!(n.source(), NavigationSource::FixedGrid);
        let centre = n.to_geographic(249.5, 249.5).unwrap();
        // The sector of 2026-11-14 16:52 UTC: over the US Atlantic coast.
        assert!(close(centre.longitude, -75.0, 1e-4), "{centre:?}");
        assert!((35.0..45.0).contains(&centre.latitude), "{centre:?}");
        // The same ground point is in the full disk at the line the sector's offset says.
        let fd = goes19_full_disk();
        let (c, l) = fd.to_pixel(centre).unwrap();
        assert!(close(c, 2711.5, 1e-3), "{c}");
        assert!(close(l, 2711.5 - 2139.5 + 249.5, 1e-3), "{l}");
        assert!(n.contains(0.0, 499.0) && !n.contains(500.0, 0.0));
    }

    #[test]
    fn a_later_segment_is_counted_from_its_start_line() {
        // Segment 7 of the full disk: LOFF 338 from its first line 2 373.
        let r = record(&[
            ("image.columns", "5424"),
            ("image.lines", "5424"),
            ("lrit.segment.start_line", "2373"),
            ("lrit.navigation.projection", "geos(-75.0)"),
            ("lrit.navigation.column_scaling", "20425338"),
            ("lrit.navigation.line_scaling", "20425338"),
            ("lrit.navigation.column_offset", "2711"),
            ("lrit.navigation.line_offset", "338"),
            ("lrit.ancillary", FD_ANCILLARY),
        ]);
        assert_eq!(georeferenced(&r), goes19_full_disk());
    }

    #[test]
    fn without_the_fixed_grid_the_record_alone_is_used_within_half_a_pixel() {
        let r = record(&[
            ("image.columns", "5424"),
            ("image.lines", "5424"),
            ("image.satellite", "GOES-19"),
            ("lrit.navigation.projection", "GEOS(-75.0)"),
            ("lrit.navigation.column_scaling", "20425338"),
            ("lrit.navigation.line_scaling", "20425338"),
            ("lrit.navigation.column_offset", "2711"),
            ("lrit.navigation.line_offset", "2711"),
        ]);
        let n = georeferenced(&r);
        assert_eq!(n.source(), NavigationSource::NavigationRecord);
        assert_eq!(n.sweep(), Sweep::X, "GOES-R scans with the sweep on x");
        let fd = goes19_full_disk();
        for (c, l) in [(2711.0, 2711.0), (1000.0, 800.0), (4000.0, 4500.0)] {
            let p = n.to_geographic(c, l).unwrap();
            let (c2, l2) = fd.to_pixel(p).unwrap();
            assert!(
                close(c2 - c, 0.5, 0.01) && close(l2 - l, 0.5, 0.01),
                "{c2} {l2}"
            );
        }
    }

    #[test]
    fn a_fixed_grid_that_disagrees_with_the_record_is_not_used() {
        let shifted =
            FD_ANCILLARY.replace("x_add_offset = -0.151843995", "x_add_offset = -0.140000000");
        let r = record(&[
            ("image.columns", "5424"),
            ("image.lines", "5424"),
            ("lrit.navigation.projection", "geos(-75.0)"),
            ("lrit.navigation.column_scaling", "20425338"),
            ("lrit.navigation.line_scaling", "20425338"),
            ("lrit.navigation.column_offset", "2711"),
            ("lrit.navigation.line_offset", "2711"),
            ("lrit.ancillary", &shifted),
        ]);
        assert_eq!(
            georeferenced(&r).source(),
            NavigationSource::NavigationRecord
        );
    }

    #[test]
    fn the_sweep_axis_changes_the_ground_point_off_the_axes() {
        let x = goes19_full_disk();
        let mut y = x.clone();
        y.sweep = Sweep::Y;
        // On the axes both agree; off them they differ.
        let on = (
            x.to_geographic(2711.5, 1000.0),
            y.to_geographic(2711.5, 1000.0),
        );
        assert!(close(on.0.unwrap().latitude, on.1.unwrap().latitude, 1e-9));
        let a = x.to_geographic(1200.0, 1200.0).unwrap();
        let b = y.to_geographic(1200.0, 1200.0).unwrap();
        assert!((a.latitude - b.latitude).abs() > 0.1, "{a:?} {b:?}");
        let back = y.to_pixel(b).unwrap();
        assert!(close(back.0, 1200.0, 1e-6) && close(back.1, 1200.0, 1e-6));
    }

    #[test]
    fn a_relayed_goes_18_image_is_navigated_at_137_west() {
        let ancillary = FD_ANCILLARY
            .replace(
                "x_scale_factor = 0.000056000",
                "x_scale_factor = 0.000112000",
            )
            .replace(
                "y_scale_factor = -0.000056000",
                "y_scale_factor = -0.000112000",
            );
        let n = georeferenced(&record(&[
            ("image.columns", "2712"),
            ("image.lines", "2712"),
            ("image.satellite", "GOES-18"),
            ("lrit.navigation.projection", "geos(-137.0)"),
            ("lrit.navigation.column_scaling", "10212669"),
            ("lrit.navigation.line_scaling", "10212669"),
            ("lrit.navigation.column_offset", "1356"),
            ("lrit.navigation.line_offset", "1356"),
            ("lrit.ancillary", &ancillary),
        ]));
        // The 4 km relay keeps the add_offset of the 2 km grid (the centre of its first 2 km
        // pixel): the centre is at 1 355.75, a quarter of a pixel from the 1 356 of the record and
        // from the 1 355.5 of the image bounds (LRIT-IMG-15).
        assert_eq!(n.source(), NavigationSource::FixedGrid);
        let (c, l) = n
            .to_pixel(GeoPoint {
                latitude: 0.0,
                longitude: -137.0,
            })
            .unwrap();
        assert!(
            close(c, 1355.75, 1e-3) && close(l, 1355.75, 1e-3),
            "{c} {l}"
        );
    }

    /// Task 344: the values of the navigation record are those of the 4 km Himawari-9 files JMA publishes
    /// (sample of 2017-03-08 02:30 UTC); the segment start lines are those of ten bands of 275 lines.
    fn himawari(start_line: &str, loff: &str) -> Navigation {
        georeferenced(&record(&[
            ("image.columns", "2750"),
            ("image.lines", "2750"),
            ("image.satellite", "HIMAWARI-9"),
            ("lrit.navigation.projection", "GEOS(140.70)"),
            ("lrit.navigation.column_scaling", "10233137"),
            ("lrit.navigation.line_scaling", "10233137"),
            ("lrit.navigation.column_offset", "1375"),
            ("lrit.navigation.line_offset", loff),
            ("lrit.segment.start_line", start_line),
        ]))
    }

    #[test]
    fn a_himawari_full_disk_is_navigated_with_the_cgms_sweep_around_its_own_longitude() {
        let n = himawari("0", "1375");
        assert_eq!(n.sweep(), Sweep::Y);
        assert_eq!(n.source(), NavigationSource::NavigationRecord);
        assert!(close(n.ellipsoid().2, 35_785_863.0, 1e-6));
        let (c, l) = n
            .to_pixel(GeoPoint {
                latitude: 0.0,
                longitude: 140.7,
            })
            .unwrap();
        assert!(close(c, 1374.5, 1e-9) && close(l, 1374.5, 1e-9), "{c} {l}");
        // North is up and east is right, across the 180° meridian too.
        let (east, _) = n
            .to_pixel(GeoPoint {
                latitude: 0.0,
                longitude: -170.0,
            })
            .unwrap();
        assert!(east > 2_000.0, "{east}");
        let back = n.to_geographic(east, 1374.5).unwrap();
        assert!(close(back.longitude, -170.0, 1e-6), "{back:?}");
        let (_, north) = n
            .to_pixel(GeoPoint {
                latitude: 35.0,
                longitude: 140.0,
            })
            .unwrap();
        assert!(north < 800.0, "{north}");
        // Brazil is behind the Earth.
        assert_eq!(
            n.to_pixel(GeoPoint {
                latitude: -21.0,
                longitude: -48.0
            }),
            None
        );
    }

    #[test]
    fn a_himawari_segment_with_offsets_of_the_image_or_of_the_segment_gives_the_same_navigation() {
        let whole = himawari("0", "1375");
        // The third segment (from line 550): JMA repeats the offset of the image.
        assert_eq!(himawari("550", "1375"), whole);
        // The older relay counted it from the segment.
        assert_eq!(himawari("550", "825"), whole);
    }

    #[test]
    fn what_cannot_be_navigated_is_not_georeferenced() {
        let base = [
            ("image.columns", "500"),
            ("image.lines", "500"),
            ("lrit.navigation.projection", "geos(-75.0)"),
            ("lrit.navigation.column_scaling", "20425338"),
            ("lrit.navigation.line_scaling", "20425338"),
            ("lrit.navigation.column_offset", "250"),
            ("lrit.navigation.line_offset", "2139"),
            ("lrit.ancillary", M1_ANCILLARY),
        ];
        let with = |key: &str, value: Option<&str>| {
            let lines: Vec<(&str, &str)> = base
                .iter()
                .filter(|(k, _)| *k != key)
                .copied()
                .chain(value.map(|v| (key, v)))
                .collect();
            Navigation::from_record(&record(&lines))
        };
        let refused =
            |lookup: NavigationLookup| matches!(lookup, NavigationLookup::NotGeoreferenced(_));
        assert!(!refused(with("none", None)));
        assert!(refused(with("lrit.navigation.projection", None)));
        assert!(refused(with(
            "lrit.navigation.projection",
            Some("polar(0)")
        )));
        assert!(refused(with(
            "lrit.navigation.projection",
            Some("geos(500)")
        )));
        assert!(refused(with(
            "lrit.navigation.projection",
            Some("geos(abc)")
        )));
        assert!(refused(with("lrit.navigation.column_scaling", Some("0"))));
        assert!(refused(with("lrit.navigation.line_offset", None)));
        assert!(refused(with("image.columns", None)));
        assert!(refused(with("image.lines", Some("0"))));
        assert!(refused(with("image.lines", Some("70000"))));
        // No ancillary text: the sweep is known only for a GOES-R satellite.
        assert!(refused(with("lrit.ancillary", None)));
        assert!(refused(with(
            "lrit.ancillary",
            Some("sweep_angle_axis = z")
        )));
        assert!(refused(with(
            "lrit.ancillary",
            Some("sweep_angle_axis = x;semi_major_axis = 1000 meter")
        )));
        let nws = record(&[("image.columns", "500"), ("image.lines", "500")]);
        assert_eq!(
            Navigation::from_record(&nws),
            NavigationLookup::NotGeoreferenced("the image has no navigation record")
        );
    }

    fn utc(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    /// The example of the NREL Solar Position Algorithm (Reda and Andreas 2004, table A4.1):
    /// 2003-10-17 19:30:30 UT at 39.742476° N, 105.1786° W has a topocentric zenith angle of
    /// 50.11162° with refraction at 820 hPa and 11 °C. Without its refraction (0.0163°) and the
    /// parallax (0.0016°) that is a geometric elevation of 39.874°.
    #[test]
    fn the_sun_elevation_matches_the_nrel_spa_example() {
        let at = GeoPoint {
            latitude: 39.742_476,
            longitude: -105.178_6,
        };
        let elevation = sun_elevation(at, utc(1_066_419_030));
        assert!(close(elevation, 39.874, 0.02), "{elevation}");
    }

    #[test]
    fn the_sun_is_overhead_at_the_sub_solar_point_and_below_the_horizon_opposite() {
        // 2026-11-14 17:00 UTC: declination about -18.3°, equation of time +15.6 min, so the Sun
        // is overhead near 18.3° S, 78.9° W.
        let time = utc(1_794_675_600);
        let (mut best, mut best_at) = (
            -90.0,
            GeoPoint {
                latitude: 0.0,
                longitude: 0.0,
            },
        );
        for lat in -30..=0 {
            for lon in -100..=-50 {
                let p = GeoPoint {
                    latitude: f64::from(lat),
                    longitude: f64::from(lon),
                };
                let e = sun_elevation(p, time);
                if e > best {
                    (best, best_at) = (e, p);
                }
            }
        }
        assert!(best > 89.0, "{best} at {best_at:?}");
        assert!(close(best_at.latitude, -18.0, 1.0), "{best_at:?}");
        assert!(close(best_at.longitude, -79.0, 4.0), "{best_at:?}");
        let opposite = GeoPoint {
            latitude: -best_at.latitude,
            longitude: best_at.longitude + 180.0,
        };
        assert!(sun_elevation(opposite, time) < -89.0);
    }

    /// A navigation scaled to another size (task 292) puts the centre of a new pixel where the
    /// alignment of a composition samples the old image: pixel `X` of a grid twice as large is at
    /// `(X + 1/2) / 2 - 1/2` of the original; the same size is the same navigation.
    #[test]
    fn a_scaled_navigation_follows_the_alignment_of_a_composition() {
        let n = goes19_full_disk();
        assert_eq!(n.scaled_to(5424, 5424), n);
        let doubled = n.scaled_to(10_848, 10_848);
        assert_eq!(doubled.size(), (10_848, 10_848));
        for (column, line) in [(4000.0, 3000.0), (5424.0, 5424.0), (7001.0, 2222.0)] {
            let a = doubled.to_geographic(column, line).unwrap();
            let b = n
                .to_geographic(column.mul_add(0.5, -0.25), line.mul_add(0.5, -0.25))
                .unwrap();
            assert!(close(a.latitude, b.latitude, 1e-9) && close(a.longitude, b.longitude, 1e-9));
        }
        // Halved: pixel X of the smaller grid is the middle of the pixels 2X and 2X + 1.
        let halved = n.scaled_to(2712, 2712);
        let a = halved.to_geographic(1500.0, 1200.0).unwrap();
        let b = n.to_geographic(3000.5, 2400.5).unwrap();
        assert!(close(a.latitude, b.latitude, 1e-9) && close(a.longitude, b.longitude, 1e-9));
    }
}

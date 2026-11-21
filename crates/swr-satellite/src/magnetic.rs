// SPDX-License-Identifier: GPL-3.0-or-later

//! The magnetic declination from the World Magnetic Model (owner review 2026-11-21,
//! `docs/modules/swr-satellite.md#magnetic-declination`).
//!
//! The World Magnetic Model (WMM) is published by NOAA/NCEI and the British Geological Survey as a
//! file of spherical-harmonic coefficients (`WMM.COF`), a work of the U.S. Government in the public
//! domain. Nothing of it is copied into the project: the station downloads the file when the
//! operator asks ([`WMM_SOURCE_URL`], an archive in the zip format) and keeps it in its data
//! directory. This module reads the file ([`WmmModel::parse`]), takes it out of the archive
//! ([`extract_cof`]) and evaluates the main field at a place and date ([`WmmModel::declination_deg`])
//! with the equations of the WMM technical report: geodetic to geocentric coordinates on WGS 84,
//! Schmidt semi-normalized associated Legendre functions, the secular variation added linearly from
//! the epoch, and the field rotated back to the geodetic frame.

use std::time::{SystemTime, UNIX_EPOCH};

/// Where the current model is published: the WMM2025 coefficients, valid 2025.0 to 2030.0, in a zip
/// archive on the NOAA/NCEI site.
pub const WMM_SOURCE_URL: &str =
    "https://www.ncei.noaa.gov/sites/default/files/2024-12/WMM2025COF.zip";
/// Highest degree read from a coefficient file (the WMM has 12; a larger file is refused).
pub const MAX_DEGREE: usize = 16;
/// Years a model is valid after its epoch.
pub const VALIDITY_YEARS: f64 = 5.0;
/// Largest coefficient file accepted, in bytes (the WMM file is about 4 KiB).
pub const MAX_COF_BYTES: usize = 256 * 1024;
/// Largest archive accepted, in bytes.
pub const MAX_ARCHIVE_BYTES: usize = 1024 * 1024;

/// Geomagnetic reference radius, kilometers.
const REFERENCE_RADIUS_KM: f64 = 6371.2;
/// WGS 84 semi-major axis, kilometers.
const WGS84_A_KM: f64 = 6378.137;
/// WGS 84 flattening.
const WGS84_F: f64 = 1.0 / 298.257_223_563;
/// Coefficients of degrees 0 to [`MAX_DEGREE`].
const TERMS: usize = (MAX_DEGREE + 1) * (MAX_DEGREE + 2) / 2;

/// Why a model or an archive was refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MagneticError {
    /// The coefficient file is not a model this module can read.
    #[error("the magnetic model file is not valid: {0}")]
    InvalidModel(&'static str),
    /// The archive is not a zip archive holding a coefficient file.
    #[error("the magnetic model archive is not valid: {0}")]
    InvalidArchive(&'static str),
}

impl MagneticError {
    /// Stable code, as the API writes it.
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidModel(_) => "pointing.magnetic_model_invalid",
            Self::InvalidArchive(_) => "pointing.magnetic_archive_invalid",
        }
    }
}

const fn index(n: usize, m: usize) -> usize {
    n * (n + 1) / 2 + m
}

/// A magnetic model read from a coefficient file.
#[derive(Clone, PartialEq)]
pub struct WmmModel {
    name: String,
    epoch: f64,
    release: String,
    degree: usize,
    g: [f64; TERMS],
    h: [f64; TERMS],
    gd: [f64; TERMS],
    hd: [f64; TERMS],
}

impl std::fmt::Debug for WmmModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WmmModel")
            .field("name", &self.name)
            .field("epoch", &self.epoch)
            .field("release", &self.release)
            .field("degree", &self.degree)
            .finish_non_exhaustive()
    }
}

impl WmmModel {
    /// Reads a coefficient file in the `WMM.COF` format: a header line with the epoch (a decimal
    /// year), the model name and its release date, then one line per coefficient `n m g h ġ ḣ`
    /// (nanotesla and nanotesla per year), ended by a line of nines or the end of the text.
    ///
    /// # Errors
    ///
    /// [`MagneticError::InvalidModel`] for a text over [`MAX_COF_BYTES`], a header without a
    /// plausible epoch, a line that is not six numbers, a degree or order out of range, a
    /// coefficient that is not finite, or no coefficient of degree 1.
    pub fn parse(text: &str) -> Result<Self, MagneticError> {
        let invalid = MagneticError::InvalidModel;
        if text.len() > MAX_COF_BYTES {
            return Err(invalid("the file is too large"));
        }
        let mut lines = text.lines().map(str::trim).filter(|line| !line.is_empty());
        let header = lines.next().ok_or(invalid("the file is empty"))?;
        let mut words = header.split_whitespace();
        let epoch: f64 = words
            .next()
            .and_then(|word| word.parse().ok())
            .ok_or(invalid("the header has no epoch"))?;
        if !(1900.0..=2200.0).contains(&epoch) {
            return Err(invalid("the epoch is not plausible"));
        }
        let name = words
            .next()
            .unwrap_or("")
            .chars()
            .take(32)
            .collect::<String>();
        let release = words
            .next()
            .unwrap_or("")
            .chars()
            .take(32)
            .collect::<String>();
        let mut model = Self {
            name,
            epoch,
            release,
            degree: 0,
            g: [0.0; TERMS],
            h: [0.0; TERMS],
            gd: [0.0; TERMS],
            hd: [0.0; TERMS],
        };
        let mut seen = [false; TERMS];
        for line in lines {
            if line.starts_with("9999") {
                break;
            }
            let numbers: Vec<f64> = line
                .split_whitespace()
                .map(str::parse)
                .collect::<Result<_, _>>()
                .map_err(|_| invalid("a line is not a list of numbers"))?;
            let [n, m, g, h, gd, hd] = numbers[..] else {
                return Err(invalid("a line does not have six numbers"));
            };
            if !(n.fract() == 0.0 && m.fract() == 0.0 && n >= 1.0 && m >= 0.0 && m <= n) {
                return Err(invalid("a degree or an order is out of range"));
            }
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            // whole, checked above
            let (n, m) = (n as usize, m as usize);
            if n > MAX_DEGREE {
                return Err(invalid("the degree is larger than supported"));
            }
            if ![g, h, gd, hd].iter().all(|value| value.is_finite()) {
                return Err(invalid("a coefficient is not a finite number"));
            }
            let at = index(n, m);
            model.g[at] = g;
            model.h[at] = h;
            model.gd[at] = gd;
            model.hd[at] = hd;
            seen[at] = true;
            model.degree = model.degree.max(n);
        }
        if !seen[index(1, 0)] {
            return Err(invalid("the dipole coefficient is missing"));
        }
        Ok(model)
    }

    /// The name in the header, such as `WMM-2025`.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The epoch, a decimal year.
    #[must_use]
    pub fn epoch(&self) -> f64 {
        self.epoch
    }

    /// The release date as the header writes it.
    #[must_use]
    pub fn release(&self) -> &str {
        &self.release
    }

    /// The end of the validity, a decimal year (epoch plus [`VALIDITY_YEARS`]).
    #[must_use]
    pub fn valid_until(&self) -> f64 {
        self.epoch + VALIDITY_YEARS
    }

    /// Whether `year` lies in the validity of the model.
    #[must_use]
    pub fn covers(&self, year: f64) -> bool {
        (self.epoch..self.valid_until()).contains(&year)
    }

    /// The declination, degrees east of true north, at a geodetic latitude and longitude (degrees),
    /// a height above the ellipsoid (kilometers) and a decimal year. `None` outside the validity of
    /// the model, for a value that is not finite, or at a geographic pole (where the declination
    /// is not defined).
    #[must_use]
    #[allow(clippy::many_single_char_names)] // the notation of the WMM technical report
    pub fn declination_deg(
        &self,
        latitude_deg: f64,
        longitude_deg: f64,
        height_km: f64,
        year: f64,
    ) -> Option<f64> {
        if !self.covers(year)
            || ![latitude_deg, longitude_deg, height_km]
                .iter()
                .all(|v| v.is_finite())
        {
            return None;
        }
        if latitude_deg.abs() > 89.999 {
            return None;
        }
        let dt = year - self.epoch;
        let phi = latitude_deg.to_radians();
        let lambda = longitude_deg.to_radians();
        // Geodetic to geocentric spherical coordinates (WGS 84).
        let e2 = WGS84_F * (2.0 - WGS84_F);
        let rc = WGS84_A_KM / (1.0 - e2 * phi.sin().powi(2)).sqrt();
        let p = (rc + height_km) * phi.cos();
        let z = (rc * (1.0 - e2) + height_km) * phi.sin();
        let r = p.hypot(z);
        let phi_c = (z / r).asin();
        // Colatitude terms of the Legendre functions.
        let x = phi_c.sin();
        let s = phi_c.cos();
        let degree = self.degree;
        let mut pnm = [0.0_f64; TERMS];
        let mut dpnm = [0.0_f64; TERMS];
        pnm[index(0, 0)] = 1.0;
        for n in 1..=degree {
            #[allow(clippy::cast_precision_loss)] // at most 16
            let nf = n as f64;
            for m in 0..=n {
                #[allow(clippy::cast_precision_loss)]
                let mf = m as f64;
                let (value, derivative) = if n == m {
                    if n == 1 {
                        (s, x)
                    } else {
                        let k = ((2.0 * nf - 1.0) / (2.0 * nf)).sqrt();
                        let prev = index(n - 1, n - 1);
                        (k * s * pnm[prev], k * (s * dpnm[prev] + x * pnm[prev]))
                    }
                } else {
                    let a = index(n - 1, m);
                    let (b_value, b_derivative) = if n >= 2 && m + 2 <= n {
                        (pnm[index(n - 2, m)], dpnm[index(n - 2, m)])
                    } else {
                        (0.0, 0.0)
                    };
                    let k2 = ((nf - 1.0).powi(2) - mf * mf).max(0.0).sqrt();
                    let k = (nf * nf - mf * mf).sqrt();
                    (
                        ((2.0 * nf - 1.0) * x * pnm[a] - k2 * b_value) / k,
                        ((2.0 * nf - 1.0) * (x * dpnm[a] - s * pnm[a]) - k2 * b_derivative) / k,
                    )
                };
                pnm[index(n, m)] = value;
                dpnm[index(n, m)] = derivative;
            }
        }
        // The field in the geocentric frame: north, east, down (nanotesla).
        let (mut north, mut east, mut down) = (0.0_f64, 0.0_f64, 0.0_f64);
        let ratio = REFERENCE_RADIUS_KM / r;
        for n in 1..=degree {
            #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)] // at most 16
            let scale = ratio.powi(n as i32 + 2);
            #[allow(clippy::cast_precision_loss)]
            let nf = n as f64;
            for m in 0..=n {
                let at = index(n, m);
                let g = self.g[at] + dt * self.gd[at];
                let h = self.h[at] + dt * self.hd[at];
                #[allow(clippy::cast_precision_loss)]
                let mf = m as f64;
                let (sin_m, cos_m) = (mf * lambda).sin_cos();
                let along = g * cos_m + h * sin_m;
                north += scale * along * dpnm[at];
                east += scale * mf * (g * sin_m - h * cos_m) * pnm[at];
                down -= scale * (nf + 1.0) * along * pnm[at];
            }
        }
        if s < 1e-12 {
            return None;
        }
        east /= s;
        // Back to the geodetic frame.
        let tilt = phi_c - phi;
        let north_geodetic = north * tilt.cos() - down * tilt.sin();
        let declination = east.atan2(north_geodetic).to_degrees();
        declination.is_finite().then_some(declination)
    }
}

/// A time as a decimal year (the year plus the elapsed share of it), as the model uses it.
#[must_use]
pub fn decimal_year(time: SystemTime) -> f64 {
    let seconds = match time.duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_secs_f64(),
        Err(before) => -before.duration().as_secs_f64(),
    };
    #[allow(clippy::cast_possible_truncation)] // days since 1970 fit in i64
    let days = (seconds / 86_400.0).floor() as i64;
    let year = year_of_days(days);
    let start = days_from_civil(year, 1, 1);
    let length = days_from_civil(year + 1, 1, 1) - start;
    #[allow(clippy::cast_precision_loss)] // small values
    let share = (seconds / 86_400.0 - start as f64) / length as f64;
    #[allow(clippy::cast_precision_loss)]
    let whole = year as f64;
    whole + share
}

/// Days from 1970-01-01 of a civil date (proleptic Gregorian).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn year_of_days(days: i64) -> i64 {
    let mut year = 1970 + days.div_euclid(366);
    while days_from_civil(year + 1, 1, 1) <= days {
        year += 1;
    }
    while days_from_civil(year, 1, 1) > days {
        year -= 1;
    }
    year
}

fn u16_at(bytes: &[u8], at: usize) -> Option<usize> {
    bytes
        .get(at..at + 2)
        .map(|b| usize::from(u16::from_le_bytes([b[0], b[1]])))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<usize> {
    bytes
        .get(at..at + 4)
        .and_then(|b| usize::try_from(u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok())
}

/// Takes the coefficient file (the entry whose name ends in `.COF`, any case) out of a zip archive:
/// stored or deflated, sizes read from the central directory, everything bounded.
///
/// # Errors
///
/// [`MagneticError::InvalidArchive`] for an archive over [`MAX_ARCHIVE_BYTES`], one that is not a
/// zip archive, one without such an entry, an entry over [`MAX_COF_BYTES`] or with another
/// compression, data that does not inflate to its declared size, or text that is not UTF-8.
pub fn extract_cof(archive: &[u8]) -> Result<String, MagneticError> {
    let invalid = MagneticError::InvalidArchive;
    if archive.len() > MAX_ARCHIVE_BYTES {
        return Err(invalid("the archive is too large"));
    }
    // The end of central directory record: within the last 64 KiB plus its 22 bytes.
    let search_from = archive.len().saturating_sub(22 + 65_535);
    let end = (search_from..=archive.len().saturating_sub(22))
        .rev()
        .find(|&at| archive.get(at..at + 4) == Some(&[0x50, 0x4b, 0x05, 0x06]))
        .ok_or(invalid("not a zip archive"))?;
    let entries = u16_at(archive, end + 10).ok_or(invalid("truncated directory"))?;
    let mut at = u32_at(archive, end + 16).ok_or(invalid("truncated directory"))?;
    for _ in 0..entries.min(256) {
        if archive.get(at..at + 4) != Some(&[0x50, 0x4b, 0x01, 0x02]) {
            return Err(invalid("damaged central directory"));
        }
        let field = |offset: usize, wide: bool| {
            if wide {
                u32_at(archive, at + offset)
            } else {
                u16_at(archive, at + offset)
            }
        };
        let method = field(10, false).ok_or(invalid("truncated entry"))?;
        let compressed = field(20, true).ok_or(invalid("truncated entry"))?;
        let size = field(24, true).ok_or(invalid("truncated entry"))?;
        let name_len = field(28, false).ok_or(invalid("truncated entry"))?;
        let extra_len = field(30, false).ok_or(invalid("truncated entry"))?;
        let comment_len = field(32, false).ok_or(invalid("truncated entry"))?;
        let local = field(42, true).ok_or(invalid("truncated entry"))?;
        let name = archive
            .get(at + 46..at + 46 + name_len)
            .ok_or(invalid("truncated entry"))?;
        at += 46 + name_len + extra_len + comment_len;
        if !String::from_utf8_lossy(name)
            .to_ascii_uppercase()
            .ends_with(".COF")
        {
            continue;
        }
        if size > MAX_COF_BYTES || compressed > MAX_ARCHIVE_BYTES {
            return Err(invalid("the coefficient file is too large"));
        }
        if archive.get(local..local + 4) != Some(&[0x50, 0x4b, 0x03, 0x04]) {
            return Err(invalid("damaged local header"));
        }
        let local_name = u16_at(archive, local + 26).ok_or(invalid("truncated local header"))?;
        let local_extra = u16_at(archive, local + 28).ok_or(invalid("truncated local header"))?;
        let start = local + 30 + local_name + local_extra;
        let data = archive
            .get(start..start + compressed)
            .ok_or(invalid("truncated data"))?;
        let bytes = match method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, MAX_COF_BYTES)
                .map_err(|_| invalid("the data does not inflate"))?,
            _ => return Err(invalid("unsupported compression")),
        };
        if bytes.len() != size {
            return Err(invalid("the data does not have its declared size"));
        }
        return String::from_utf8(bytes).map_err(|_| invalid("the coefficient file is not text"));
    }
    Err(invalid("no coefficient file in the archive"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model of a tilted dipole: `g10`, `g11`, `h11` and a secular variation of `g11`.
    const DIPOLE: &str = "    2025.0            TEST-DIPOLE    01/01/2025\n\
        \x20 1  0  -30000.0       0.0        0.0        0.0\n\
        \x20 1  1    2000.0    5000.0      100.0        0.0\n\
        999999999999999999999999999999999999999999999999\n";

    fn close(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} instead of {expected}"
        );
    }

    #[test]
    fn the_header_and_the_coefficients_are_read() {
        let model = WmmModel::parse(DIPOLE).unwrap();
        assert_eq!(model.name(), "TEST-DIPOLE");
        assert_eq!(model.release(), "01/01/2025");
        close(model.epoch(), 2025.0, 0.0);
        close(model.valid_until(), 2030.0, 0.0);
        assert!(model.covers(2027.5));
        assert!(!model.covers(2030.0));
        assert!(!model.covers(2024.9));
    }

    #[test]
    fn an_axial_dipole_points_to_true_north_everywhere() {
        let model = WmmModel::parse("2025.0 AXIAL 01/01/2025\n1 0 -30000.0 0.0 0.0 0.0\n").unwrap();
        for (lat, lon) in [(0.0, 0.0), (45.0, 100.0), (-23.5, -46.6), (60.0, -150.0)] {
            close(
                model.declination_deg(lat, lon, 0.0, 2026.0).unwrap(),
                0.0,
                1e-9,
            );
        }
    }

    #[test]
    fn a_tilted_dipole_on_the_equator_matches_the_closed_form() {
        // On the equator the geodetic and geocentric frames agree; there the north component is
        // -g10 - (g11 cos λ + h11 sin λ)·0 and the east one m (g11 sin λ - h11 cos λ).
        let model = WmmModel::parse(DIPOLE).unwrap();
        // At the epoch, longitude 0: north = 30000, east = -h11 = -5000.
        close(
            model.declination_deg(0.0, 0.0, 0.0, 2025.0).unwrap(),
            (-5000.0_f64).atan2(30000.0).to_degrees(),
            1e-9,
        );
        // Longitude 90: east = g11 = 2000.
        close(
            model.declination_deg(0.0, 90.0, 0.0, 2025.0).unwrap(),
            2000.0_f64.atan2(30000.0).to_degrees(),
            1e-9,
        );
        // Two years later g11 has grown by 200 nT.
        close(
            model.declination_deg(0.0, 90.0, 0.0, 2027.0).unwrap(),
            2200.0_f64.atan2(30000.0).to_degrees(),
            1e-9,
        );
        // The height does not change the direction of a pure dipole on the equator.
        close(
            model.declination_deg(0.0, 90.0, 10.0, 2025.0).unwrap(),
            2000.0_f64.atan2(30000.0).to_degrees(),
            1e-9,
        );
    }

    #[test]
    fn the_schmidt_functions_have_their_closed_forms() {
        // Degree 2 terms change the field away from the equator by the known amounts: check the
        // recursion through a model with g20 only, whose declination is zero everywhere, and g22.
        let zonal =
            WmmModel::parse("2025.0 Z 01/01/2025\n1 0 -30000 0 0 0\n2 0 -2000 0 0 0\n").unwrap();
        close(
            zonal.declination_deg(40.0, 10.0, 0.0, 2025.0).unwrap(),
            0.0,
            1e-9,
        );
        // With g22 at the equator: P22 = √3/2 s², dP22/dθ = √3 s x = 0 there; east = 2 (g22 sin 2λ) P22 / s.
        let sectoral =
            WmmModel::parse("2025.0 S 01/01/2025\n1 0 -30000 0 0 0\n2 2 1000 0 0 0\n").unwrap();
        let lambda = 30.0_f64.to_radians();
        // Degree 2 is scaled by (a/r)^4 against (a/r)^3 for the dipole: one more factor a/r, with r the
        // equatorial radius of WGS 84.
        let ratio = REFERENCE_RADIUS_KM / WGS84_A_KM;
        let east = ratio * 2.0 * 1000.0 * (2.0 * lambda).sin() * 3.0_f64.sqrt() / 2.0;
        close(
            sectoral.declination_deg(0.0, 30.0, 0.0, 2025.0).unwrap(),
            east.atan2(30000.0).to_degrees(),
            1e-9,
        );
    }

    #[test]
    fn outside_the_validity_or_at_a_pole_there_is_no_declination() {
        let model = WmmModel::parse(DIPOLE).unwrap();
        assert!(model.declination_deg(10.0, 10.0, 0.0, 2031.0).is_none());
        assert!(model.declination_deg(90.0, 0.0, 0.0, 2026.0).is_none());
        assert!(model.declination_deg(f64::NAN, 0.0, 0.0, 2026.0).is_none());
    }

    #[test]
    fn invalid_files_are_refused() {
        for text in [
            "",
            "not a header\n",
            "1800.0 OLD 01/01/1800\n1 0 -30000 0 0 0\n",
            "2025.0 X 01/01/2025\n1 0 -30000 0 0\n",
            "2025.0 X 01/01/2025\n1 2 -30000 0 0 0\n",
            "2025.0 X 01/01/2025\n17 0 1 0 0 0\n1 0 -30000 0 0 0\n",
            "2025.0 X 01/01/2025\n1 0 NaN 0 0 0\n",
            "2025.0 X 01/01/2025\n2 0 -2000 0 0 0\n",
        ] {
            assert!(
                matches!(WmmModel::parse(text), Err(MagneticError::InvalidModel(_))),
                "{text:?}"
            );
        }
        let huge = "x".repeat(MAX_COF_BYTES + 1);
        assert!(WmmModel::parse(&huge).is_err());
    }

    /// A zip archive with one entry, stored or deflated.
    fn zip(name: &str, content: &[u8], deflate: bool) -> Vec<u8> {
        let data = if deflate {
            miniz_oxide::deflate::compress_to_vec(content, 6)
        } else {
            content.to_vec()
        };
        let method: u16 = if deflate { 8 } else { 0 };
        let size = u32::try_from(content.len()).unwrap();
        let packed = u32::try_from(data.len()).unwrap();
        let name_len = u16::try_from(name.len()).unwrap();
        let mut out = Vec::new();
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0]);
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0; 8]); // time, date, crc
        out.extend_from_slice(&packed.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0_u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&data);
        let directory = u32::try_from(out.len()).unwrap();
        out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0]);
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0; 8]);
        out.extend_from_slice(&packed.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&[0; 12]); // extra, comment, disk, attributes
        out.extend_from_slice(&0_u32.to_le_bytes()); // local header offset
        out.extend_from_slice(name.as_bytes());
        let directory_len = u32::try_from(out.len()).unwrap() - directory;
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 1, 0, 1, 0]);
        out.extend_from_slice(&directory_len.to_le_bytes());
        out.extend_from_slice(&directory.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn the_coefficient_file_is_taken_out_of_a_zip_archive() {
        for deflate in [false, true] {
            let archive = zip("WMM2025COF/WMM.COF", DIPOLE.as_bytes(), deflate);
            assert_eq!(extract_cof(&archive).unwrap(), DIPOLE);
        }
        assert_eq!(
            extract_cof(&zip("README.txt", b"hello", false)),
            Err(MagneticError::InvalidArchive(
                "no coefficient file in the archive"
            ))
        );
        assert!(extract_cof(b"not a zip").is_err());
        let mut damaged = zip("WMM.COF", DIPOLE.as_bytes(), true);
        let middle = damaged.len() / 3;
        damaged.truncate(middle);
        assert!(extract_cof(&damaged).is_err());
    }

    #[test]
    fn decimal_years_count_the_share_of_the_year() {
        let at = |seconds: u64| UNIX_EPOCH + std::time::Duration::from_secs(seconds);
        close(decimal_year(at(0)), 1970.0, 1e-12);
        // 2025-01-01T00:00:00Z.
        close(decimal_year(at(1_735_689_600)), 2025.0, 1e-9);
        // 2025-07-02T12:00:00Z: half of a 365-day year.
        close(
            decimal_year(at(1_735_689_600 + 182 * 86_400 + 43_200)),
            2025.5,
            1e-9,
        );
        // 2024 is a leap year: 2024-12-31T00:00 is 365/366 of it.
        close(
            decimal_year(at(1_735_603_200)),
            2024.0 + 365.0 / 366.0,
            1e-9,
        );
    }
}

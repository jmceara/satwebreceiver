// SPDX-License-Identifier: GPL-3.0-or-later

//! One image segment of the broadcast (task 373): what its name says and what its LRIT/HRIT headers
//! say. Both come from the air, so nothing is taken that the other parts of the file contradict.

use swr_decoder::lrit::{LritHeaders, text};

use crate::protocol::{BANDS, FULL_DISK, MAX_SEGMENTS, SEGMENT_RECORD};

/// The two forms in which an observation is sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Form {
    /// Every band at 4 km or finer [HC-FILE-02].
    Hrit,
    /// Four bands at 5 km [HC-FILE-03].
    Lrit,
}

/// The fields of a segment name [HC-FILE-02, HC-FILE-03].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SegmentName<'a> {
    /// The name of the image: the segment name without its number.
    pub image: &'a str,
    /// Band code of JMA.
    pub band: &'static str,
    /// Form.
    pub form: Form,
    /// Start of the observation, minutes since 1970-01-01 (UTC).
    pub observation: i64,
    /// Segment number, from 1.
    pub number: u16,
}

/// Days from 1970-01-01 to a date of the Gregorian calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    // Years counted from March, so that the leap day is the last day of a year.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    365 * y + y.div_euclid(4) - y.div_euclid(100)
        + y.div_euclid(400)
        + (153 * m + 2) / 5
        + (day - 1)
        - 719_468
}

/// `YYYY-MM-DDThh:mm:00Z` of `minutes` since 1970-01-01.
#[must_use]
pub fn rfc3339(minutes: i64) -> String {
    let z = minutes.div_euclid(1440) + 719_468;
    let of_day = minutes.rem_euclid(1440);
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{:02}T{:02}:{:02}:00Z",
        doy - (153 * mp + 2) / 5 + 1,
        of_day / 60,
        of_day % 60
    )
}

fn number(digits: &str) -> Option<i64> {
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
        .then(|| digits.parse().ok())
        .flatten()
}

impl<'a> SegmentName<'a> {
    /// The fields of `name`, a file name with or without extensions; `None` when it is not the name
    /// of an image segment.
    #[must_use]
    pub fn parse(name: &'a str) -> Option<Self> {
        let stem = name.split('.').next()?;
        let (image, segment) = stem.rsplit_once('_')?;
        let (band, time) = image.strip_prefix(FULL_DISK)?.split_once('_')?;
        let band = BANDS.into_iter().find(|b| *b == band)?;
        if time.len() != 12 || segment.len() != 3 {
            return None;
        }
        number(time)?;
        let part = |from: usize, to: usize| number(&time[from..to]);
        let (year, month, day) = (part(0, 4)?, part(4, 6)?, part(6, 8)?);
        let (hour, minute) = (part(8, 10)?, part(10, 12)?);
        if !(1..=12).contains(&month) || day < 1 || hour > 23 || minute > 59 {
            return None;
        }
        let next_month = if month == 12 {
            days(year + 1, 1, 1)
        } else {
            days(year, month + 1, 1)
        };
        let date = days(year, month, day);
        if date >= next_month {
            return None;
        }
        // The LRIT copy has the minute of the observation plus one.
        let form = match minute % 10 {
            0 => Form::Hrit,
            1 => Form::Lrit,
            _ => return None,
        };
        let number = u16::try_from(number(segment)?).ok()?;
        (1..=MAX_SEGMENTS).contains(&number).then_some(Self {
            image,
            band,
            form,
            observation: date * 1440 + hour * 60 + minute - minute % 10,
            number,
        })
    }
}

/// Size and place of a segment; the same for every segment of an image but the number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    /// Columns of the image.
    pub columns: usize,
    /// Lines of one segment.
    pub lines: usize,
    /// Octets of a sample: 1, or 2 with the most significant first.
    pub sample_octets: usize,
    /// Segments of the image.
    pub segments: u16,
}

impl Geometry {
    /// Samples of the whole image.
    #[must_use]
    pub fn pixels(&self) -> usize {
        self.columns * self.lines * usize::from(self.segments)
    }

    /// Octets of the samples of one segment.
    #[must_use]
    pub fn segment_octets(&self) -> usize {
        self.columns * self.lines * self.sample_octets
    }
}

/// The headers of a segment, checked, and where its samples start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Segment {
    /// Size.
    pub geometry: Geometry,
    /// Number, from 1.
    pub number: u16,
    /// Offset of the samples in the file.
    pub samples_at: usize,
    /// Name of the projection.
    pub projection: String,
    /// CFAC, LFAC, COFF and LOFF, as sent [HC-FILE-05].
    pub navigation: [i32; 4],
    /// The image data function, as sent [HC-FILE-07].
    pub data_function: Vec<u8>,
}

impl Segment {
    /// Reads a decompressed segment [HC-FILE-05, HC-FILE-06].
    ///
    /// # Errors
    ///
    /// Why the file is not a segment this software can place.
    pub fn read(file: &[u8]) -> Result<Self, &'static str> {
        let headers = LritHeaders::parse(file).map_err(|_| "the file headers cannot be read")?;
        if headers.primary.file_type != 0 {
            return Err("the file is not an image");
        }
        let size = headers
            .image_structure()
            .ok_or("no image structure record")?;
        if size.compression != 0 {
            return Err("the samples are compressed");
        }
        let sample_octets = match size.bits_per_pixel {
            8 => 1,
            16 => 2,
            _ => return Err("the samples are not of 8 or 16 bits"),
        };
        let place = headers
            .find(SEGMENT_RECORD)
            .ok_or("no segment record")?
            .payload();
        let &[number, segments, high, low] = place else {
            return Err("the segment record has another size");
        };
        let geometry = Geometry {
            columns: usize::from(size.columns),
            lines: usize::from(size.lines),
            sample_octets,
            segments: u16::from(segments),
        };
        let number = u16::from(number);
        if !(1..=MAX_SEGMENTS).contains(&geometry.segments)
            || !(1..=geometry.segments).contains(&number)
        {
            return Err("impossible segment number");
        }
        let first_line = usize::from(u16::from_be_bytes([high, low]));
        if first_line != usize::from(number - 1) * geometry.lines + 1 {
            return Err("the segment is not at the place of its number");
        }
        let samples_at = headers.len();
        let octets = geometry.segment_octets();
        if octets == 0
            || file.len() - samples_at != octets
            || headers.primary.data_field_bits != octets as u64 * 8
        {
            return Err("the samples do not have the size announced");
        }
        let navigation = headers.image_navigation().ok_or("no navigation record")?;
        Ok(Self {
            geometry,
            number,
            samples_at,
            projection: text(navigation.projection.as_bytes()).to_owned(),
            navigation: [
                navigation.column_scaling,
                navigation.line_scaling,
                navigation.column_offset,
                navigation.line_offset,
            ],
            data_function: headers
                .find(3)
                .map(|r| r.payload().to_vec())
                .unwrap_or_default(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_both_ways() {
        assert_eq!(days(1970, 1, 1), 0);
        assert_eq!(days(2000, 3, 1), 11_017);
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(
            rfc3339(days(2024, 2, 29) * 1440 + 1439),
            "2024-02-29T23:59:00Z"
        );
        for day in (0..60_000).step_by(17) {
            let text = rfc3339(day * 1440);
            let part = |a: usize, b: usize| text[a..b].parse::<i64>().unwrap_or(-1);
            assert_eq!(days(part(0, 4), part(5, 7), part(8, 10)), day, "{text}");
        }
    }

    #[test]
    fn a_name_gives_band_form_time_and_number() {
        let hrit = SegmentName::parse("IMG_DK01B05_202009201110_010.bz2").expect("a segment");
        assert_eq!(hrit.image, "IMG_DK01B05_202009201110");
        assert_eq!((hrit.band, hrit.form, hrit.number), ("B05", Form::Hrit, 10));
        assert_eq!(rfc3339(hrit.observation), "2020-09-20T11:10:00Z");
        let lrit = SegmentName::parse("IMG_DK01VIS_202009201111_001").expect("a segment");
        assert_eq!((lrit.band, lrit.form), ("VIS", Form::Lrit));
        assert_eq!(lrit.observation, hrit.observation);
    }

    #[test]
    fn other_names_are_not_segments() {
        for name in [
            "",
            "GS200706.Z06.bz2",
            "essential_1_202007060900.tar.bz2",
            "IMG_DK01B01_202009201110_001.bz2",
            "IMG_DK02VIS_202009201110_001.bz2",
            "IMG_DK01VIS_202009201115_001.bz2",
            "IMG_DK01VIS_202009201160_001.bz2",
            "IMG_DK01VIS_202013201110_001.bz2",
            "IMG_DK01VIS_202102291110_001.bz2",
            "IMG_DK01VIS_202009201110_000.bz2",
            "IMG_DK01VIS_202009201110_0001.bz2",
            "IMG_DK01VIS_20200920+110_001.bz2",
            "IMG_DK01VIS_202009201110.bz2",
        ] {
            assert_eq!(SegmentName::parse(name), None, "{name}");
        }
    }
}

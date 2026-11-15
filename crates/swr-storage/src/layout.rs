// SPDX-License-Identifier: GPL-3.0-or-later

//! The versioned file layout of the data root (task 087, `docs/operations/storage.md`): the
//! areas, the directory of a product, the sanitizing of every name that comes from the air or
//! from a plugin, and the UTC calendar helpers the layout needs.
//!
//! ```text
//! <data root>/
//!   products/   received originals, immutable once written
//!     <satellite>/<YYYY>/<MM>/<DD>/<product type>/<name>
//!   derived/    derived versions of an original (same shape, tasks 089 and later)
//!   cache/      regenerable files
//!   tmp/        writes in flight, on the file system of the data root
//! ```
//!
//! Nothing here touches the disk: the functions are pure, so the confinement rules are proved
//! by property tests.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Version of the layout, recorded with every file reference. A change of the directory shape
/// or of the naming rules is a new version, never an edit of this one.
pub const LAYOUT_VERSION: u32 = 1;
/// Directory of the received originals, inside the data root (configurable, `storage.productsDir`).
pub const PRODUCTS_DIR: &str = "products";
/// Directory of the derived versions.
pub const DERIVED_DIR: &str = "derived";
/// Directory of the regenerable files.
pub const CACHE_DIR: &str = "cache";
/// Directory of the writes in flight.
pub const TMP_DIR: &str = "tmp";
/// Directory name used when a product has no satellite profile.
pub const NO_SATELLITE: &str = "unknown-satellite";
/// Suffix of the metadata record written beside each product.
pub const RECORD_SUFFIX: &str = ".record";
/// Suffix of a file being written; such a file is never a product.
pub const PARTIAL_SUFFIX: &str = ".part";
/// Longest product name, in bytes (the record name stays within 255).
pub const MAX_NAME_BYTES: usize = 240;
/// Longest satellite, plugin or product type component, in bytes.
pub const MAX_COMPONENT_BYTES: usize = 64;
/// Longest extension kept when a name is shortened.
const KEPT_EXTENSION_BYTES: usize = 16;
/// Name given to a component that nothing usable is left of.
pub const UNNAMED: &str = "unnamed";

/// A storage area: the directory a file reference lives under.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Area {
    /// Received originals.
    Products,
    /// Derived versions of an original.
    Derived,
    /// Regenerable files.
    Cache,
}

impl Area {
    /// Name stored in the database and shown by the API.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Products => "products",
            Self::Derived => "derived",
            Self::Cache => "cache",
        }
    }

    /// The area of a stored name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "products" => Some(Self::Products),
            "derived" => Some(Self::Derived),
            "cache" => Some(Self::Cache),
            _ => None,
        }
    }
}

/// Whether `byte` may appear in a sanitized name.
fn allowed(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-')
}

/// Whether the first dot-separated part of `text` is a reserved device name of Windows.
fn is_device_name(text: &str) -> bool {
    let stem = text.split('.').next().unwrap_or("").to_ascii_uppercase();
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit())
}

/// Shortens `text` (ASCII) to `max` bytes, keeping a short extension.
fn shorten(text: &mut String, max: usize) {
    if text.len() <= max {
        return;
    }
    match text.rfind('.') {
        Some(dot)
            if dot > 0
                && text.len() - dot <= KEPT_EXTENSION_BYTES
                && max > KEPT_EXTENSION_BYTES =>
        {
            let extension = text[dot..].to_owned();
            text.truncate(max - extension.len());
            text.push_str(&extension);
        }
        _ => text.truncate(max),
    }
}

fn sanitize(raw: &str, max: usize, reserve_suffixes: bool) -> String {
    let max = max.max(2);
    // An allow-list: every other character, whatever its width, becomes one underscore.
    let mapped: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii() && allowed(c as u8) {
                c
            } else {
                '_'
            }
        })
        .collect();
    // No hidden file, no `.` or `..`, no leading separator left over from a path.
    let trimmed = mapped
        .trim_start_matches(['.', '_', '-'])
        .trim_end_matches('.');
    let mut out = if trimmed.is_empty() {
        UNNAMED.to_owned()
    } else {
        trimmed.to_owned()
    };
    if is_device_name(&out) {
        out.insert(0, '_');
    }
    shorten(&mut out, max);
    while out.ends_with('.') {
        out.pop();
    }
    if out.is_empty() {
        UNNAMED.clone_into(&mut out);
    }
    if reserve_suffixes && (out.ends_with(RECORD_SUFFIX) || out.ends_with(PARTIAL_SUFFIX)) {
        if out.len() >= max {
            out.truncate(max - 1);
        }
        out.push('_');
    }
    out
}

/// A satellite, plugin or product type as one directory name: only letters, digits, `.`, `_`
/// and `-`, never empty, hidden, `.` or `..`, never a reserved device name, at most `max`
/// bytes.
#[must_use]
pub fn sanitize_component(raw: &str, max: usize) -> String {
    sanitize(raw, max, false)
}

/// A product name as one file name: the rules of [`sanitize_component`], and never a name that
/// could be taken for a record or a partial file.
#[must_use]
pub fn sanitize_name(raw: &str) -> String {
    sanitize(raw, MAX_NAME_BYTES, true)
}

/// Whether `text` is something the sanitizers can return: the post-condition the property tests
/// check for every input.
#[must_use]
pub fn is_valid_component(text: &str, max: usize) -> bool {
    let bytes = text.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= max
        && bytes.iter().all(|b| allowed(*b))
        && (bytes[0].is_ascii_alphanumeric() || bytes[0] == b'_')
        && bytes[bytes.len() - 1] != b'.'
        && !is_device_name(text)
}

/// The `n`-th name of a product: the name itself, then `<stem>~<n><.extension>`.
#[must_use]
pub fn numbered(name: &str, n: u32) -> String {
    if n == 0 {
        return name.to_owned();
    }
    match name.rfind('.') {
        Some(dot) if dot > 0 => format!("{}~{n}{}", &name[..dot], &name[dot..]),
        _ => format!("{name}~{n}"),
    }
}

/// A civil date in UTC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    /// Year.
    pub year: i64,
    /// Month, 1 to 12.
    pub month: i64,
    /// Day, 1 to 31.
    pub day: i64,
}

/// The civil date (UTC) of `time`; the epoch for a time before it.
#[must_use]
pub fn civil(time: SystemTime) -> Civil {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let days = i64::try_from(seconds / 86_400).unwrap_or(0);
    // Days to civil date (proleptic Gregorian calendar), era of 400 years.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    Civil { year, month, day }
}

/// The days since the epoch of a civil date (inverse of [`civil`]).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date (UTC) of `time`, `YYYY-MM-DD`; the epoch for a time before it.
#[must_use]
pub fn utc_date(time: SystemTime) -> String {
    let c = civil(time);
    format!("{:04}-{:02}-{:02}", c.year, c.month, c.day)
}

/// `time` as an RFC 3339 time stamp in UTC, to the second (`2026-11-13T12:00:00Z`).
#[must_use]
pub fn utc_timestamp(time: SystemTime) -> String {
    let seconds = time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) % 86_400;
    format!(
        "{}T{:02}:{:02}:{:02}Z",
        utc_date(time),
        seconds / 3_600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// Reads a time stamp written by [`utc_timestamp`] (`YYYY-MM-DDTHH:MM:SS`, optionally with a
/// fraction of a second, then `Z`). Anything else is `None`: a time that cannot be read is never
/// guessed.
#[must_use]
pub fn parse_utc_timestamp(text: &str) -> Option<SystemTime> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let number = |part: &str, digits: usize| -> Option<i64> {
        (part.len() == digits && part.bytes().all(|b| b.is_ascii_digit()))
            .then(|| part.parse().ok())?
    };
    let mut d = date.split('-');
    let (year, month, day) = (
        number(d.next()?, 4)?,
        number(d.next()?, 2)?,
        number(d.next()?, 2)?,
    );
    if d.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let whole = time.split('.').next()?;
    let mut t = whole.split(':');
    let (hour, minute, second) = (
        number(t.next()?, 2)?,
        number(t.next()?, 2)?,
        number(t.next()?, 2)?,
    );
    if t.next().is_some() || hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let seconds = days_from_civil(year, month, day) * 86_400 + hour * 3_600 + minute * 60 + second;
    u64::try_from(seconds)
        .ok()
        .map(|s| UNIX_EPOCH + Duration::from_secs(s))
}

/// The directory of a product inside its area: `<satellite>/<YYYY>/<MM>/<DD>/<product type>`.
/// The components must be sanitized already ([`sanitize_component`]).
#[must_use]
pub fn product_directory(satellite: &str, date: Civil, kind: &str) -> PathBuf {
    [
        satellite.to_owned(),
        format!("{:04}", date.year),
        format!("{:02}", date.month),
        format!("{:02}", date.day),
        kind.to_owned(),
    ]
    .iter()
    .collect()
}

/// `path` with `/` separators, as stored in the database and shown by the API.
#[must_use]
pub fn portable_path(path: &std::path::Path) -> String {
    path.components()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(seconds)
    }

    #[test]
    fn dates_are_civil_utc_dates() {
        assert_eq!(utc_date(at(0)), "1970-01-01");
        assert_eq!(utc_date(at(951_782_400)), "2000-02-29");
        assert_eq!(utc_date(at(1_794_614_399)), "2026-11-13");
        assert_eq!(utc_date(at(1_794_614_400)), "2026-11-14");
        assert_eq!(utc_date(at(4_102_444_800)), "2100-01-01");
        assert_eq!(
            utc_timestamp(at(1_794_571_200 + 3_723)),
            "2026-11-13T13:02:03Z"
        );
    }

    #[test]
    fn a_timestamp_round_trips_and_a_malformed_one_is_refused() {
        for seconds in [0, 951_782_400, 1_794_571_200 + 3_723, 4_102_444_799] {
            assert_eq!(
                parse_utc_timestamp(&utc_timestamp(at(seconds))),
                Some(at(seconds))
            );
        }
        assert_eq!(
            parse_utc_timestamp("2026-11-13T12:00:00.250Z"),
            Some(at(1_794_571_200))
        );
        for bad in [
            "",
            "2026-11-13",
            "2026-11-13T12:00:00",
            "2026-13-13T12:00:00Z",
            "2026-11-32T12:00:00Z",
            "2026-11-13T24:00:00Z",
            "26-11-13T12:00:00Z",
            "2026-11-13 12:00:00Z",
            "2026-11-13T12:00Z",
            "1969-12-31T23:59:59Z",
            "x026-11-13T12:00:00Z",
        ] {
            assert_eq!(parse_utc_timestamp(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn the_directory_of_a_product_is_satellite_year_month_day_type() {
        let date = civil(at(1_794_571_200));
        assert_eq!(
            portable_path(&product_directory("sat-a", date, "emwin-text")),
            "sat-a/2026/11/13/emwin-text"
        );
    }

    #[test]
    fn hostile_names_become_plain_names() {
        for (raw, expected) in [
            ("A_FNUS55.TXT", "A_FNUS55.TXT"),
            ("../outside.txt", "outside.txt"),
            ("..\\outside.txt", "outside.txt"),
            ("..", UNNAMED),
            (".", UNNAMED),
            ("", UNNAMED),
            ("/etc/passwd", "etc_passwd"),
            ("C:\\Windows\\win.ini", "C__Windows_win.ini"),
            ("a/../../outside.txt", "a_.._.._outside.txt"),
            (".hidden", "hidden"),
            ("NUL", "_NUL"),
            ("con.txt", "_con.txt"),
            ("COM1.bin", "_COM1.bin"),
            ("name\0.txt", "name_.txt"),
            ("name\n.txt", "name_.txt"),
            ("é.txt", "txt"),
            ("x.record", "x.record_"),
            ("x.part", "x.part_"),
            ("trailing.", "trailing"),
        ] {
            assert_eq!(sanitize_name(raw), expected, "{raw:?}");
        }
        // Ordinary names that merely look like device names are kept.
        assert_eq!(sanitize_name("COM10"), "COM10");
        assert_eq!(sanitize_name("CONSOLE.txt"), "CONSOLE.txt");
    }

    #[test]
    fn a_long_name_keeps_its_extension() {
        let long = format!("{}.lrit", "a".repeat(400));
        let name = sanitize_name(&long);
        assert_eq!(name.len(), MAX_NAME_BYTES);
        assert_eq!(name.rsplit('.').next(), Some("lrit"));
        let component = sanitize_component(&"b".repeat(100), MAX_COMPONENT_BYTES);
        assert_eq!(component.len(), MAX_COMPONENT_BYTES);
        // A multi-byte character is one underscore, never a split character.
        assert_eq!(sanitize_component("été", 64), "t_");
    }

    #[test]
    fn a_taken_name_is_numbered_before_its_extension() {
        assert_eq!(numbered("a.TXT", 0), "a.TXT");
        assert_eq!(numbered("a.b.TXT", 2), "a.b~2.TXT");
        assert_eq!(numbered("plain", 3), "plain~3");
    }

    /// Every sanitized name is valid, whatever goes in: a deterministic sweep of hostile alphabets
    /// and lengths (no random source: the same inputs on every run).
    #[test]
    fn the_result_is_always_a_valid_name_inside_the_target_directory() {
        const PIECES: &[&str] = &[
            "..", ".", "/", "\\", ":", "*", "?", "\"", "<", ">", "|", "\0", "\n", "\t", " ", "é",
            "日本", "\u{202e}", "NUL", "con", "com1", "LPT9", ".record", ".part", "a", "Z", "9",
            "-", "_", "~", "%2e%2e", "%00",
        ];
        let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let pieces = usize::try_from(next() % 12).unwrap_or(0) + 1;
            let mut raw = String::new();
            for _ in 0..pieces {
                raw.push_str(PIECES[usize::try_from(next()).unwrap_or(0) % PIECES.len()]);
                if next() % 5 == 0 {
                    raw.push_str(&"x".repeat(usize::try_from(next() % 300).unwrap_or(0)));
                }
            }
            let name = sanitize_name(&raw);
            assert!(
                is_valid_component(&name, MAX_NAME_BYTES),
                "{raw:?} -> {name:?}"
            );
            assert!(
                !name.ends_with(RECORD_SUFFIX) && !name.ends_with(PARTIAL_SUFFIX),
                "{name:?}"
            );
            let component = sanitize_component(&raw, MAX_COMPONENT_BYTES);
            assert!(
                is_valid_component(&component, MAX_COMPONENT_BYTES),
                "{raw:?} -> {component:?}"
            );
            // A path built from them has exactly one component per name and never climbs.
            let joined = std::path::Path::new("root").join(&component).join(&name);
            assert_eq!(joined.components().count(), 3, "{joined:?}");
            assert!(
                joined
                    .components()
                    .all(|c| matches!(c, std::path::Component::Normal(_)))
            );
        }
    }

    #[test]
    fn the_sanitizers_leave_a_valid_name_unchanged() {
        for good in [
            "a",
            "A_FNUS55.TXT",
            "pH-26315233952-A.lrit",
            "x-1_2.b.c",
            "0",
        ] {
            assert_eq!(sanitize_name(good), good);
        }
    }
}

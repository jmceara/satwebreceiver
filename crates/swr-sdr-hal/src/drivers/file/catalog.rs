// SPDX-License-Identifier: GPL-3.0-or-later

//! What the IQ file source can play: the `SigMF` recordings of the allowed directories and the raw
//! files declared by the configuration, each confined to an allowed directory.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use swr_core::SampleFormat;

/// Most recordings listed from one directory.
pub const MAX_FILES_PER_DIRECTORY: usize = 256;
/// Largest metadata file read, in bytes.
const MAX_META_BYTES: u64 = 16 << 20;
/// Most loss markers reproduced from one recording.
pub const MAX_LOSS_MARKERS: usize = 10_000;

/// A raw interleaved file described by the configuration (third-party reference recordings).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RawFile {
    /// Name of the source (letters, digits, `.`, `_`, `-`): its identity in the device list.
    pub name: String,
    /// The file; it must lie in one of the allowed directories.
    pub path: PathBuf,
    /// Sample format of the file (little-endian for `cs16` and `cf32`).
    pub format: SampleFormat,
    /// Sample rate, samples per second.
    pub sample_rate: u64,
    /// Center frequency the file was recorded at, hertz.
    pub frequency_hz: u64,
}

/// What a `SigMF` metadata file says that the source needs. The HAL depends on `swr-core` only, so
/// the JSON is read by a [`MetadataReader`] the composition root injects.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SigmfSummary {
    /// `core:datatype`.
    pub datatype: String,
    /// `core:sample_rate`.
    pub sample_rate: f64,
    /// `core:frequency` of the first capture, when present.
    pub frequency_hz: Option<f64>,
    /// `core:sample_start` of every loss annotation (`swr:sample-loss`).
    pub losses: Vec<u64>,
}

/// Reads a `SigMF` metadata file; `None` when it is not usable.
pub type MetadataReader = Arc<dyn Fn(&[u8]) -> Option<SigmfSummary> + Send + Sync>;

/// Where the IQ file source looks: the allowed directories and the declared raw files.
#[derive(Clone, Default)]
pub struct FileSources {
    /// Directories whose `SigMF` recordings are listed; every file played must lie in one of them.
    pub directories: Vec<PathBuf>,
    /// Raw files described by the configuration.
    pub raw: Vec<RawFile>,
    /// How `SigMF` metadata is read; without it only the raw files are listed.
    pub metadata: Option<MetadataReader>,
}

impl std::fmt::Debug for FileSources {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileSources")
            .field("directories", &self.directories)
            .field("raw", &self.raw)
            .field("metadata", &self.metadata.is_some())
            .finish()
    }
}

/// One playable file.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    /// Identity: the recording's base name, or the raw file's name.
    pub(crate) name: String,
    /// The data file, canonical.
    pub(crate) data: PathBuf,
    pub(crate) format: SampleFormat,
    pub(crate) sample_rate: u64,
    pub(crate) frequency_hz: u64,
    /// Sample indexes of the loss markers of the recording, sorted.
    pub(crate) losses: Vec<u64>,
    /// `true` for a `SigMF` recording, `false` for a raw file.
    pub(crate) sigmf: bool,
}

/// Whether `name` may be an identity (and a serial of the device list).
pub(crate) fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The canonical form of `path` when it lies in one of `allowed` (canonical directories);
/// `None` otherwise (outside, missing, or a link leading out).
pub(crate) fn confined(path: &Path, allowed: &[PathBuf]) -> Option<PathBuf> {
    let canonical = fs::canonicalize(path).ok()?;
    allowed
        .iter()
        .any(|dir| canonical.starts_with(dir) && canonical != *dir)
        .then_some(canonical)
}

/// The `SigMF` datatype as a native format; only the little-endian and byte types the project uses.
pub(crate) fn format_of(datatype: &str) -> Option<SampleFormat> {
    match datatype {
        "cu8" => Some(SampleFormat::Cu8),
        "ci16_le" => Some(SampleFormat::Cs16),
        "cf32_le" => Some(SampleFormat::Cf32),
        _ => None,
    }
}

/// A recording from its metadata file: datatype, rate, first capture's frequency and the loss
/// markers. `None` when the metadata is not usable.
fn sigmf_entry(meta: &Path, allowed: &[PathBuf], reader: &MetadataReader) -> Option<Entry> {
    let name = meta.file_name()?.to_str()?.strip_suffix(".sigmf-meta")?;
    if !is_name(name) || fs::metadata(meta).ok()?.len() > MAX_META_BYTES {
        return None;
    }
    let data = confined(&meta.with_file_name(format!("{name}.sigmf-data")), allowed)?;
    let summary = reader(&fs::read(meta).ok()?)?;
    let format = format_of(&summary.datatype)?;
    let rate = summary.sample_rate;
    if !(rate.is_finite() && (1.0..=1e10).contains(&rate)) {
        return None;
    }
    let frequency = summary
        .frequency_hz
        .filter(|f| f.is_finite() && (0.0..=1e12).contains(f))
        .unwrap_or(0.0);
    let mut losses = summary.losses;
    losses.truncate(MAX_LOSS_MARKERS);
    losses.sort_unstable();
    losses.dedup();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)] // checked ranges above
    Some(Entry {
        name: name.to_owned(),
        data,
        format,
        sample_rate: rate.round() as u64,
        frequency_hz: frequency.round() as u64,
        losses,
        sigmf: true,
    })
}

/// Every playable file of `sources`: recordings of each directory (at most
/// [`MAX_FILES_PER_DIRECTORY`], sorted by name) then the raw files, the first of a repeated name
/// kept. Never fails: an unreadable directory or file is skipped.
pub(crate) fn entries(sources: &FileSources) -> Vec<Entry> {
    let allowed: Vec<PathBuf> = sources
        .directories
        .iter()
        .filter_map(|d| fs::canonicalize(d).ok())
        .collect();
    let mut found: Vec<Entry> = Vec::new();
    for dir in &allowed {
        let Ok(listing) = fs::read_dir(dir) else {
            continue;
        };
        let mut metas: Vec<PathBuf> = listing
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.ends_with(".sigmf-meta"))
            })
            .collect();
        metas.sort();
        metas.truncate(MAX_FILES_PER_DIRECTORY);
        if let Some(reader) = &sources.metadata {
            found.extend(
                metas
                    .iter()
                    .filter_map(|m| sigmf_entry(m, &allowed, reader)),
            );
        }
    }
    for raw in &sources.raw {
        if !is_name(&raw.name) || raw.sample_rate == 0 {
            continue;
        }
        let Some(data) = confined(&raw.path, &allowed) else {
            continue;
        };
        found.push(Entry {
            name: raw.name.clone(),
            data,
            format: raw.format,
            sample_rate: raw.sample_rate,
            frequency_hz: raw.frequency_hz,
            losses: Vec::new(),
            sigmf: false,
        });
    }
    let mut seen = std::collections::HashSet::new();
    found.retain(|e| seen.insert(e.name.clone()));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("swr-file-catalog-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap_or_else(|_| unreachable!());
        dir
    }

    #[test]
    fn names_and_datatypes() {
        assert!(is_name("iq-20261112t050457z-000"));
        assert!(!is_name("../x"));
        assert!(!is_name(""));
        assert_eq!(format_of("ci16_le"), Some(SampleFormat::Cs16));
        assert_eq!(format_of("ci16_be"), None);
    }

    #[test]
    fn recordings_and_raw_files_are_listed_only_inside_the_allowed_directories() {
        let inside = dir("inside");
        let outside = dir("outside");
        fs::write(
            inside.join("rec.sigmf-meta"),
            r#"{"global":{"core:datatype":"cu8","core:sample_rate":250000},
               "captures":[{"core:sample_start":0,"core:frequency":1694100000}],
               "annotations":[{"core:sample_start":40,"core:sample_count":1,"core:label":"swr:sample-loss"},
                              {"core:sample_start":8,"core:sample_count":1,"core:label":"swr:sample-loss"},
                              {"core:sample_start":3,"core:label":"other"}]}"#,
        )
        .unwrap_or_else(|_| unreachable!());
        fs::write(inside.join("rec.sigmf-data"), [0u8; 64]).unwrap_or_else(|_| unreachable!());
        // A metadata file without its data file, and a broken one, are skipped.
        fs::write(inside.join("lonely.sigmf-meta"), "{}").unwrap_or_else(|_| unreachable!());
        fs::write(outside.join("far.cs16"), [0u8; 8]).unwrap_or_else(|_| unreachable!());
        fs::write(inside.join("near.cs16"), [0u8; 8]).unwrap_or_else(|_| unreachable!());
        // A stand-in for the JSON reader of the composition root.
        let reader: MetadataReader = Arc::new(|bytes: &[u8]| {
            let text = std::str::from_utf8(bytes).ok()?;
            text.contains("cu8").then(|| SigmfSummary {
                datatype: "cu8".to_owned(),
                sample_rate: 250_000.0,
                frequency_hz: Some(1_694_100_000.0),
                losses: vec![40, 8, 8],
            })
        });
        let sources = FileSources {
            directories: vec![inside.clone()],
            metadata: Some(reader),
            raw: vec![
                RawFile {
                    name: "near".to_owned(),
                    path: inside.join("near.cs16"),
                    format: SampleFormat::Cs16,
                    sample_rate: 1000,
                    frequency_hz: 1,
                },
                RawFile {
                    name: "far".to_owned(),
                    path: outside.join("far.cs16"),
                    format: SampleFormat::Cs16,
                    sample_rate: 1000,
                    frequency_hz: 1,
                },
                RawFile {
                    name: "climb".to_owned(),
                    path: inside
                        .join("..")
                        .join(outside.file_name().unwrap_or_default())
                        .join("far.cs16"),
                    format: SampleFormat::Cs16,
                    sample_rate: 1000,
                    frequency_hz: 1,
                },
            ],
        };
        let found = entries(&sources);
        let names: Vec<_> = found.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["rec", "near"]);
        assert_eq!(found[0].format, SampleFormat::Cu8);
        assert_eq!(found[0].sample_rate, 250_000);
        assert_eq!(found[0].frequency_hz, 1_694_100_000);
        assert_eq!(found[0].losses, [8, 40]);
        assert!(!found[1].sigmf);
        let _ = fs::remove_dir_all(&inside);
        let _ = fs::remove_dir_all(&outside);
    }
}

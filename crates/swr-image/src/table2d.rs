// SPDX-License-Identifier: GPL-3.0-or-later

//! Import and library of two-dimensional false colour tables (task 105), validated like the tables of
//! task 103: a table arrives as a file chosen by the operator, so it is untrusted input.
//!
//! * A **table** is a PNG of exactly 256 x 256 pixels, 8 bits per sample, grayscale-free (RGB or RGBA,
//!   not interlaced; the alpha channel is dropped as Goestools drops it), at most [`MAX_PNG_BYTES`].
//!   Row = the first source (channel 02), column = the second (channel 13).
//! * A **curve** (the `remap.ch02` of Goestools) is a PNG of 256 x 1 or 1 x 256 pixels, 8-bit grayscale.
//! * What is stored is the decoded octets (196 608 for a table, 256 for a curve), never the PNG, so
//!   reading it back needs no decoder and every stored file has exactly the size it must have.
//!
//! The identifier is part of a path, so it is checked, never repaired ([`is_valid_id`]), and the
//! identifiers of the built-in tables cannot be taken. A file is written to a temporary name and
//! renamed; at most [`MAX_TABLES`] tables are kept.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Mutex;

use swr_image_proc::false_colour::{self, Curve, Table2d};

use crate::recipe_library::{MAX_ID_CHARS, is_valid_id};
use crate::rendition::decode::decode_samples_any;

/// The folder of the library, under the data directory.
pub const FOLDER: &str = "image-tables-2d";
/// Most tables the library holds.
pub const MAX_TABLES: usize = 16;
/// Largest PNG that is read, in octets.
pub const MAX_PNG_BYTES: usize = 512 * 1024;
/// Longest title, in characters.
pub const MAX_TITLE_CHARS: usize = 80;

/// Writes and deletes are one at a time.
static WRITING: Mutex<()> = Mutex::new(());

/// Why a table was refused or the library did not do what was asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table2dError {
    /// The identifier is not 1 to [`MAX_ID_CHARS`] lower case letters, digits and single dashes.
    InvalidId,
    /// The title is empty, blank, too long or has control characters.
    InvalidTitle,
    /// The file is larger than [`MAX_PNG_BYTES`].
    TooLarge,
    /// The file is not a PNG this build can read.
    Unreadable,
    /// The image is not 256 x 256 (a curve: 256 x 1 or 1 x 256).
    WrongSize,
    /// The image is not 8-bit RGB or RGBA (a curve: 8-bit grayscale).
    WrongFormat,
    /// A built-in table or an imported one has the identifier and replacing was not asked.
    Exists,
    /// The library holds [`MAX_TABLES`] tables.
    Full,
    /// No imported table has the identifier.
    NotFound,
    /// The folder cannot be read or written now.
    Unavailable,
}

/// Reads a table from a PNG.
///
/// # Errors
///
/// [`Table2dError`].
pub fn parse_table(png: &[u8]) -> Result<Table2d, Table2dError> {
    let samples = decode(png)?;
    if (samples.width, samples.height) != (256, 256) {
        return Err(Table2dError::WrongSize);
    }
    if samples.bits != 8 || !matches!(samples.channels, 3 | 4) {
        return Err(Table2dError::WrongFormat);
    }
    let step = usize::from(samples.channels);
    let rgb: Vec<u8> = samples
        .samples
        .chunks(step)
        .flat_map(|pixel| {
            pixel[..3]
                .iter()
                .map(|&v| u8::try_from(v).unwrap_or(u8::MAX))
        })
        .collect();
    Table2d::from_rgb(&rgb).map_err(|_| Table2dError::WrongSize)
}

/// Reads a curve from a PNG.
///
/// # Errors
///
/// [`Table2dError`].
pub fn parse_curve(png: &[u8]) -> Result<Curve, Table2dError> {
    let samples = decode(png)?;
    if (samples.width, samples.height) != (256, 1) && (samples.width, samples.height) != (1, 256) {
        return Err(Table2dError::WrongSize);
    }
    if samples.bits != 8 || samples.channels != 1 {
        return Err(Table2dError::WrongFormat);
    }
    let bytes: Vec<u8> = samples
        .samples
        .iter()
        .map(|&v| u8::try_from(v).unwrap_or(u8::MAX))
        .collect();
    Curve::from_bytes(&bytes).map_err(|_| Table2dError::WrongSize)
}

fn decode(png: &[u8]) -> Result<crate::rendition::decode::Samples, Table2dError> {
    if png.len() > MAX_PNG_BYTES {
        return Err(Table2dError::TooLarge);
    }
    decode_samples_any(png.to_vec()).map_err(|_| Table2dError::Unreadable)
}

/// An imported table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Imported {
    /// The identifier (what a recipe's `merge.table` names).
    pub id: String,
    /// The title the operator gave.
    pub title: String,
    /// Whether it has a curve (the same identifier names it as a `merge.curve`).
    pub has_curve: bool,
}

/// The imported tables of one folder.
#[derive(Clone, Debug)]
pub struct Library {
    directory: PathBuf,
}

fn printable(text: &str) -> bool {
    !text.chars().any(char::is_control)
}

impl Library {
    /// The library kept in `directory` (created when the first table is saved).
    #[must_use]
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    fn path(&self, id: &str, extension: &str) -> PathBuf {
        self.directory.join(format!("{id}.{extension}"))
    }

    /// The imported tables, by identifier. A file whose size is not the one it must have is not listed.
    #[must_use]
    pub fn list(&self) -> Vec<Imported> {
        let Ok(entries) = fs::read_dir(&self.directory) else {
            return Vec::new();
        };
        let mut out: Vec<Imported> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                let id = name.strip_suffix(".rgb")?;
                if !is_valid_id(id) || self.table(id).is_none() {
                    return None;
                }
                let title = fs::read_to_string(self.path(id, "title"))
                    .ok()
                    .filter(|t| printable(t) && !t.trim().is_empty())
                    .unwrap_or_else(|| id.to_owned());
                Some(Imported {
                    id: id.to_owned(),
                    title,
                    has_curve: self.curve(id).is_some(),
                })
            })
            .collect();
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// The table `id`, when it is stored and has the right size.
    #[must_use]
    pub fn table(&self, id: &str) -> Option<Table2d> {
        if !is_valid_id(id) {
            return None;
        }
        Table2d::from_rgb(&fs::read(self.path(id, "rgb")).ok()?).ok()
    }

    /// The curve stored with `id`, when there is one.
    #[must_use]
    pub fn curve(&self, id: &str) -> Option<Curve> {
        if !is_valid_id(id) {
            return None;
        }
        Curve::from_bytes(&fs::read(self.path(id, "curve")).ok()?).ok()
    }

    /// Stores a table (and its curve) under `id`.
    ///
    /// # Errors
    ///
    /// [`Table2dError`].
    pub fn save(
        &self,
        id: &str,
        title: &str,
        table: &Table2d,
        curve: Option<&Curve>,
        replace: bool,
    ) -> Result<(), Table2dError> {
        if !is_valid_id(id) || id.len() > MAX_ID_CHARS {
            return Err(Table2dError::InvalidId);
        }
        if title.trim().is_empty() || title.chars().count() > MAX_TITLE_CHARS || !printable(title) {
            return Err(Table2dError::InvalidTitle);
        }
        let _guard = WRITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let taken = false_colour::entry(id).is_some()
            || false_colour::curve(id).is_some()
            || self.path(id, "rgb").exists();
        if taken && !(replace && self.path(id, "rgb").exists() && false_colour::entry(id).is_none())
        {
            return Err(Table2dError::Exists);
        }
        if !self.path(id, "rgb").exists() && self.list().len() >= MAX_TABLES {
            return Err(Table2dError::Full);
        }
        swr_core::permissions::create_data_dirs(&self.directory)
            .map_err(|_| Table2dError::Unavailable)?;
        self.write(id, "rgb", table.rgb())?;
        self.write(id, "title", title.as_bytes())?;
        if let Some(curve) = curve {
            let bytes: Vec<u8> = (0..=255).map(|v| curve.get(v)).collect();
            self.write(id, "curve", &bytes)
        } else {
            let _ = fs::remove_file(self.path(id, "curve"));
            Ok(())
        }
    }

    fn write(&self, id: &str, extension: &str, bytes: &[u8]) -> Result<(), Table2dError> {
        let target = self.path(id, extension);
        let temporary = self.path(id, &format!("{extension}.tmp"));
        let mut file = fs::File::create(&temporary).map_err(|_| Table2dError::Unavailable)?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| Table2dError::Unavailable)?;
        fs::rename(&temporary, &target).map_err(|_| Table2dError::Unavailable)
    }

    /// Removes the table `id` and its curve.
    ///
    /// # Errors
    ///
    /// [`Table2dError::NotFound`] when no imported table has the identifier.
    pub fn delete(&self, id: &str) -> Result<(), Table2dError> {
        if !is_valid_id(id) || !self.path(id, "rgb").exists() {
            return Err(Table2dError::NotFound);
        }
        let _guard = WRITING
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for extension in ["rgb", "curve", "title"] {
            let _ = fs::remove_file(self.path(id, extension));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enhance::png;
    use crate::thumbnail::tests::encode_test_png;
    use swr_image_proc::Image;

    fn colour(width: u32, height: u32, channels: u8) -> Vec<u8> {
        let n = width as usize * height as usize * usize::from(channels);
        let cells = (0..n)
            .map(|i| u16::try_from((i * 7) % 256).unwrap())
            .collect();
        let image = Image::new_color(width, height, channels, cells).unwrap();
        png::encode_with(&image, "k", Some("v"))
    }

    fn gray(width: u32, height: u32, depth: u8) -> Vec<u8> {
        encode_test_png(
            width,
            height,
            depth,
            0,
            0,
            |x, _| u32::try_from(x % 256).unwrap(),
            |_| 0,
        )
    }

    #[test]
    fn a_file_that_is_not_a_png_or_is_too_large_is_refused() {
        assert_eq!(
            parse_table(b"nothing").unwrap_err(),
            Table2dError::Unreadable
        );
        assert_eq!(
            parse_curve(b"nothing").unwrap_err(),
            Table2dError::Unreadable
        );
        assert_eq!(
            parse_table(&vec![0; MAX_PNG_BYTES + 1]).unwrap_err(),
            Table2dError::TooLarge
        );
    }

    #[test]
    fn a_table_is_256_by_256_rgb_or_rgba_and_the_alpha_is_dropped() {
        let rgb = parse_table(&colour(256, 256, 3)).unwrap();
        assert_eq!(rgb.rgb().len(), 196_608);
        assert_eq!(rgb.at(0, 1), [21, 28, 35]);
        let rgba = parse_table(&colour(256, 256, 4)).unwrap();
        // The first pixel's colour is the first three samples whatever follows.
        assert_eq!(rgba.at(0, 0), [0, 7, 14]);
        assert_eq!(
            parse_table(&colour(255, 256, 3)).unwrap_err(),
            Table2dError::WrongSize
        );
        assert_eq!(
            parse_table(&colour(256, 257, 3)).unwrap_err(),
            Table2dError::WrongSize
        );
        assert_eq!(
            parse_table(&gray(256, 256, 8)).unwrap_err(),
            Table2dError::WrongFormat
        );
    }

    #[test]
    fn a_curve_is_256_by_1_gray_at_8_bits() {
        let curve = parse_curve(&gray(256, 1, 8)).unwrap();
        assert_eq!((curve.get(0), curve.get(77), curve.get(255)), (0, 77, 255));
        assert_eq!(
            parse_curve(&gray(255, 1, 8)).unwrap_err(),
            Table2dError::WrongSize
        );
        assert_eq!(
            parse_curve(&gray(256, 1, 16)).unwrap_err(),
            Table2dError::WrongFormat
        );
        assert_eq!(
            parse_curve(&colour(256, 1, 3)).unwrap_err(),
            Table2dError::WrongFormat
        );
    }

    #[test]
    fn the_library_stores_lists_replaces_and_deletes() {
        let dir = std::env::temp_dir().join(format!("swr-t2d-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let library = Library::new(dir.clone());
        let table = parse_table(&colour(256, 256, 3)).unwrap();
        let curve = parse_curve(&gray(256, 1, 8)).unwrap();
        assert_eq!(library.list(), []);
        library
            .save("my-table", "My table", &table, Some(&curve), false)
            .unwrap();
        assert_eq!(
            library.list(),
            [Imported {
                id: "my-table".into(),
                title: "My table".into(),
                has_curve: true
            }]
        );
        assert_eq!(library.table("my-table").unwrap(), table);
        assert_eq!(library.curve("my-table").unwrap(), curve);
        assert_eq!(
            library
                .save("my-table", "Again", &table, None, false)
                .unwrap_err(),
            Table2dError::Exists
        );
        library
            .save("my-table", "Again", &table, None, true)
            .unwrap();
        assert!(library.curve("my-table").is_none());
        // Built-in identifiers, bad identifiers and bad titles.
        for id in [
            "wxstar",
            "usradioguy",
            "split-window",
            "usradioguy-night",
            "usradioguy-day-night",
            "himawari9-night",
        ] {
            assert_eq!(
                library.save(id, "t", &table, None, true).unwrap_err(),
                Table2dError::Exists,
                "{id}"
            );
        }
        assert_eq!(
            library
                .save("Bad Id", "t", &table, None, false)
                .unwrap_err(),
            Table2dError::InvalidId
        );
        assert_eq!(
            library.save("../x", "t", &table, None, false).unwrap_err(),
            Table2dError::InvalidId
        );
        assert_eq!(
            library.save("ok", "  ", &table, None, false).unwrap_err(),
            Table2dError::InvalidTitle
        );
        library.delete("my-table").unwrap();
        assert_eq!(
            library.delete("my-table").unwrap_err(),
            Table2dError::NotFound
        );
        assert_eq!(library.list(), []);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_stored_file_of_the_wrong_size_is_not_listed_or_read() {
        let dir = std::env::temp_dir().join(format!("swr-t2d-bad-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("short.rgb"), [1, 2, 3]).unwrap();
        let library = Library::new(dir.clone());
        assert_eq!(library.list(), []);
        assert!(library.table("short").is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_library_holds_a_bounded_number_of_tables() {
        let dir = std::env::temp_dir().join(format!("swr-t2d-full-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let library = Library::new(dir.clone());
        let table = parse_table(&colour(256, 256, 3)).unwrap();
        for n in 0..MAX_TABLES {
            library
                .save(&format!("t{n}"), "t", &table, None, false)
                .unwrap();
        }
        assert_eq!(
            library.save("extra", "t", &table, None, false).unwrap_err(),
            Table2dError::Full
        );
        library.save("t0", "t", &table, None, true).unwrap();
        let _ = fs::remove_dir_all(&dir);
    }
}

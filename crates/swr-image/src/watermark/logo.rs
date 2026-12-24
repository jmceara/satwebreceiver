// SPDX-License-Identifier: GPL-3.0-or-later

//! The logo of the watermark (task 394, ADR-043): an uploaded PNG, JPEG or WebP picture, checked by
//! decoding it and written again as a plain RGBA PNG, so nothing of the uploaded file but its pixels
//! is kept. It is stored under a name made from its content, in a directory of its own of the data
//! directory. No SVG, no animation, no address.

use std::io::Cursor;
use std::path::Path;

use image_webp::WebPDecoder;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit;
use swr_config::is_watermark_logo_name;
use swr_image_proc::watermark::{Logo, MAX_LOGO_SIDE};
use swr_storage::files::checksum_of;

use crate::compaction::is_webp;
use crate::normalize::{is_jpeg, jpeg_to_png, png_to_octets};
use crate::thumbnail::{self, SIGNATURE};

/// The directory of the logos inside the data directory.
pub const LOGO_DIRECTORY: &str = "watermark";
/// Largest uploaded logo, in octets.
pub const MAX_LOGO_BYTES: usize = 2 * 1024 * 1024;
/// Most logo files kept in the directory: an upload that is never used would otherwise stay for good.
pub const MAX_STORED_LOGOS: usize = 16;
/// Largest stored logo read back, in octets: over the size of any the import writes.
const MAX_STORED_BYTES: u64 = 20 * 1024 * 1024;

/// Why a picture cannot be the logo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LogoError {
    /// The file is over [`MAX_LOGO_BYTES`].
    TooManyBytes,
    /// A side is over [`MAX_LOGO_SIDE`].
    TooManyPixels,
    /// Not a PNG, a JPEG or a still WebP.
    Unsupported,
    /// The picture does not decode.
    Corrupt,
    /// Every pixel is transparent.
    Transparent,
    /// The file cannot be read or written.
    Io,
}

impl LogoError {
    /// Fixed English text for the log and the operator.
    #[must_use]
    pub fn reason(self) -> &'static str {
        match self {
            Self::TooManyBytes => "the logo file is too large",
            Self::TooManyPixels => "the logo has too many pixels",
            Self::Unsupported => "the logo is not a PNG, a JPEG or a still WebP picture",
            Self::Corrupt => "the logo cannot be decoded",
            Self::Transparent => "the logo is wholly transparent",
            Self::Io => "the logo file cannot be read or written",
        }
    }
}

/// The size a PNG declares.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| {
        png.get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_be_bytes)
    };
    Some((side(16)?, side(20)?))
}

fn check_size((width, height): (u32, u32)) -> Result<(), LogoError> {
    if width.max(height) > MAX_LOGO_SIDE {
        return Err(LogoError::TooManyPixels);
    }
    Ok(())
}

/// `pixels` of `channels` samples (gray, gray with alpha, RGB, RGBA) as RGBA.
fn rgba(pixels: &[u8], channels: usize) -> Vec<u8> {
    pixels
        .chunks_exact(channels)
        .flat_map(|p| match *p {
            [gray] => [gray, gray, gray, 255],
            [gray, alpha] => [gray, gray, gray, alpha],
            [r, g, b] => [r, g, b, 255],
            [r, g, b, a, ..] => [r, g, b, a],
            [] => [0; 4],
        })
        .collect()
}

/// The picture of a PNG of any kind.
fn from_png(png: &[u8]) -> Result<Logo, LogoError> {
    let (width, height) = png_size(png).ok_or(LogoError::Corrupt)?;
    check_size((width, height))?;
    // Written again with 8 bits per sample, no interlacing and no filter: the rows are the pixels.
    let plain = png_to_octets(png).map_err(|_| LogoError::Corrupt)?;
    let parts = thumbnail::chunks(&plain).map_err(|_| LogoError::Corrupt)?;
    let find = |name: &[u8; 4]| {
        parts
            .iter()
            .find(|(kind, _)| kind == name)
            .map(|(_, data)| *data)
            .ok_or(LogoError::Corrupt)
    };
    let channels = match find(b"IHDR")?.get(9) {
        Some(0) => 1,
        Some(4) => 2,
        Some(2) => 3,
        Some(6) => 4,
        _ => return Err(LogoError::Corrupt),
    };
    let row = width as usize * channels + 1;
    let raw = decompress_to_vec_zlib_with_limit(find(b"IDAT")?, row * height as usize)
        .map_err(|_| LogoError::Corrupt)?;
    let pixels: Vec<u8> = raw
        .chunks_exact(row)
        .flat_map(|line| &line[1..])
        .copied()
        .collect();
    Logo::new(width, height, rgba(&pixels, channels)).ok_or(LogoError::Corrupt)
}

fn from_webp(webp: &[u8]) -> Result<Logo, LogoError> {
    let mut decoder = WebPDecoder::new(Cursor::new(webp)).map_err(|_| LogoError::Corrupt)?;
    let (width, height) = decoder.dimensions();
    check_size((width, height))?;
    if decoder.is_animated() {
        return Err(LogoError::Unsupported);
    }
    let size = decoder.output_buffer_size().ok_or(LogoError::Corrupt)?;
    let mut pixels = vec![0_u8; size];
    let channels = if decoder.has_alpha() { 4 } else { 3 };
    decoder
        .read_image(&mut pixels)
        .map_err(|_| LogoError::Corrupt)?;
    Logo::new(width, height, rgba(&pixels, channels)).ok_or(LogoError::Corrupt)
}

/// The pixels of an uploaded picture.
///
/// # Errors
///
/// [`LogoError`].
pub fn decode_logo(file: &[u8]) -> Result<Logo, LogoError> {
    if file.len() > MAX_LOGO_BYTES {
        return Err(LogoError::TooManyBytes);
    }
    let logo = if file.starts_with(&SIGNATURE) {
        from_png(file)?
    } else if is_webp(file) {
        from_webp(file)?
    } else if is_jpeg(file) {
        from_png(&jpeg_to_png(file.to_vec()).map_err(|_| LogoError::Corrupt)?)?
    } else {
        return Err(LogoError::Unsupported);
    };
    if logo.pixels().as_chunks::<4>().0.iter().all(|p| p[3] == 0) {
        return Err(LogoError::Transparent);
    }
    Ok(logo)
}

/// Checks an uploaded picture and stores it as a PNG in `directory` ([`LOGO_DIRECTORY`] of the data
/// directory). Returns its name, the value of `images.watermark.logo.file`: the same picture always
/// has the same name.
///
/// # Errors
///
/// [`LogoError`]; nothing is written then.
pub fn store_logo(directory: &Path, file: &[u8]) -> Result<String, LogoError> {
    let logo = decode_logo(file)?;
    let (width, height) = logo.size();
    let png = crate::rendition::encode::png_channels(logo.pixels(), width, height, 4)
        .map_err(|_| LogoError::Corrupt)?;
    let name = format!("logo-{}.png", &checksum_of(&png)[..16]);
    let path = directory.join(&name);
    if !path.is_file() {
        swr_storage::cache::write(&path, &png).map_err(|_| LogoError::Io)?;
    }
    Ok(name)
}

/// Deletes the oldest logo files beyond [`MAX_STORED_LOGOS`], never one of `keep` (the logo of the
/// configuration and the one just uploaded). Returns how many were deleted; a file that cannot be
/// deleted is left.
pub fn prune_logos(directory: &Path, keep: &[&str]) -> usize {
    let Ok(listing) = std::fs::read_dir(directory) else {
        return 0;
    };
    let mut files: Vec<(std::time::SystemTime, String)> = listing
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            is_watermark_logo_name(&name).then_some(())?;
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, name))
        })
        .collect();
    if files.len() <= MAX_STORED_LOGOS {
        return 0;
    }
    files.sort();
    let excess = files.len() - MAX_STORED_LOGOS;
    files
        .into_iter()
        .filter(|(_, name)| !keep.contains(&name.as_str()))
        .take(excess)
        .filter(|(_, name)| std::fs::remove_file(directory.join(name)).is_ok())
        .count()
}

/// Reads the stored logo `name`, with the checksum of its file.
pub(super) fn load_logo(directory: &Path, name: &str) -> Result<(Logo, String), LogoError> {
    if !is_watermark_logo_name(name) {
        return Err(LogoError::Io);
    }
    let path = directory.join(name);
    let metadata = std::fs::symlink_metadata(&path).map_err(|_| LogoError::Io)?;
    if !metadata.is_file() || metadata.len() > MAX_STORED_BYTES {
        return Err(LogoError::Io);
    }
    let file = std::fs::read(&path).map_err(|_| LogoError::Io)?;
    Ok((from_png(&file)?, checksum_of(&file)))
}

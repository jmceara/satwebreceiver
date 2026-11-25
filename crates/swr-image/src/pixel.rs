// SPDX-License-Identifier: GPL-3.0-or-later

//! The count of one pixel of an original, and the calibration of a product (task 244).
//!
//! The viewer shows the physical value under the cursor. The pictures it draws are renditions
//! (a preview, JPEG tiles): their pixels are not the transmitted counts. The count of a pixel is
//! therefore read from the **original**, decoded once and kept in memory for a short while, so
//! moving the cursor over one image costs one decoding, not one per movement. At most [`KEPT`]
//! originals are kept (each at most [`crate::thumbnails::MAX_ORIGINAL_BYTES`] octets of file, a
//! decoded sample per pixel): a derived version and the source its values come from (task 292); one
//! is released after [`KEEP`] without a request.
//!
//! A colour version (task 251) has no count: a colour is not a measurement, and no calibration is
//! invented for it. Its pixel is the RGB or RGBA of the file ([`Pixel::colour`]).
//!
//! A count is only meaningful for an 8-bit original: the decoder maps other depths to 8 bits for
//! display, and a mapped value is not the transmitted count. Every ABI image of the broadcast has 8
//! bits ([LRIT-IMG-09]); any other depth has no pixel readout.

use std::fs::File;
use std::io::Read;
use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_storage::index::{IndexedProduct, Media};

use crate::calibration::{Calibration, CalibrationError};
use crate::manager::load_record;
use crate::navigation::{Navigation, NavigationLookup};
use crate::rendition::{Image, RenditionError, decode, row_mask_of};
use crate::thumbnails::MAX_ORIGINAL_BYTES;

/// How long the decoded original stays in memory after the last request for one of its pixels.
pub const KEEP: Duration = Duration::from_secs(120);

/// How many decoded originals are kept at most: a derived version and the source of its values.
pub const KEPT: usize = 2;

/// The decoded originals of the last pixel requests, the most recent last.
#[derive(Default)]
pub(crate) struct Originals {
    kept: Vec<Kept>,
}

struct Kept {
    id: String,
    checksum: String,
    image: Arc<Image>,
    last: Instant,
}

impl Originals {
    /// Releases every decoded original nobody asked for a pixel of for [`KEEP`].
    pub(crate) fn release_idle(&mut self, now: Instant) {
        self.kept.retain(|k| now.duration_since(k.last) < KEEP);
    }

    /// Whether an original is in memory.
    #[cfg(test)]
    pub(crate) fn is_kept(&self) -> bool {
        !self.kept.is_empty()
    }

    /// How many originals are in memory.
    #[cfg(test)]
    pub(crate) fn count(&self) -> usize {
        self.kept.len()
    }
}

/// One pixel of an original, as transmitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pixel {
    /// Column of the pixel, from 0.
    pub x: u32,
    /// Line of the pixel, from 0.
    pub y: u32,
    /// Samples of the pixel in the file: 1 (a count), 3 (RGB) or 4 (RGBA).
    pub channels: u8,
    /// The count of the pixel (0 to 255); `None` for a colour image, which has no count.
    pub count: Option<u8>,
    /// Red, green, blue and alpha of the pixel (0 to 255; alpha 255 for an RGB image); `None` for a
    /// grayscale image. Only the first `channels` entries are samples of the file.
    pub colour: Option<[u8; 4]>,
    /// The line holds received data. `false` for a line of an incomplete image that was never
    /// received: its count is the fill value, not a measurement.
    pub received: bool,
}

/// What a request for a pixel finds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PixelLookup {
    /// The pixel.
    Ready(Pixel),
    /// The product is not an image.
    NotAnImage,
    /// The pixel is outside the image; its size.
    OutOfRange {
        /// Width of the image in pixels.
        width: u32,
        /// Height of the image in pixels.
        height: u32,
    },
    /// There is none: the reason (a stable text).
    Unavailable(&'static str),
}

impl crate::ImageIndex {
    /// The calibration of `product`, from the image data function of its record: `Ok(None)` when the
    /// product has none (no record, or no function: it has no physical value), an error when the
    /// function is there and cannot be used. Reads the record file: meant for a thread that may
    /// block.
    ///
    /// # Errors
    ///
    /// [`CalibrationError`]: the function cannot be read, or its values cannot be inverted.
    pub fn calibration(
        &self,
        product: &IndexedProduct,
    ) -> Result<Option<Calibration>, CalibrationError> {
        let file = (self.shared.directories)(product.area).join(&product.path);
        let (record, _) = load_record(&file);
        record.as_ref().map_or(Ok(None), Calibration::from_record)
    }

    /// The navigation of `product` (task 245), from the navigation record and the ancillary text of
    /// its record: not georeferenced when it is not an image, has no record or nothing usable in it.
    /// Reads the record file: meant for a thread that may block.
    #[must_use]
    pub fn navigation(&self, product: &IndexedProduct) -> NavigationLookup {
        if product.entry.media != Media::Image {
            return NavigationLookup::NotGeoreferenced("the product is not an image");
        }
        let file = (self.shared.directories)(product.area).join(&product.path);
        match load_record(&file).0 {
            Some(record) => Navigation::from_record(&record),
            None => NavigationLookup::NotGeoreferenced("the image has no record"),
        }
    }

    /// The pixel at (`x`, `y`) of the original of `product`, as transmitted. The original is decoded
    /// on the first request and kept for [`KEEP`]; reads files and decodes: meant for a thread that
    /// may block.
    #[must_use]
    pub fn pixel(&self, product: &IndexedProduct, x: u32, y: u32) -> PixelLookup {
        let entry = &product.entry;
        if entry.media != Media::Image {
            return PixelLookup::NotAnImage;
        }
        if entry.bit_depth != Some(8) {
            return PixelLookup::Unavailable("the original does not have 8 bits per pixel");
        }
        let image = match self.original_of(product) {
            Ok(image) => image,
            Err(reason) => return PixelLookup::Unavailable(reason),
        };
        if x >= image.width || y >= image.height {
            return PixelLookup::OutOfRange {
                width: image.width,
                height: image.height,
            };
        }
        let channels = usize::from(image.channels);
        let at = (y as usize * image.width as usize + x as usize) * channels;
        let Some(samples) = image.pixels.get(at..at + channels) else {
            return PixelLookup::Unavailable("the original is damaged");
        };
        let (count, colour) = if image.is_colour() {
            let mut colour = [255_u8; 4];
            colour[..channels].copy_from_slice(samples);
            (None, Some(colour))
        } else {
            (Some(samples[0]), None)
        };
        let received = !row_mask_of(&self.shared, product).is_missing(y as usize);
        PixelLookup::Ready(Pixel {
            x,
            y,
            channels: image.channels,
            count,
            colour,
            received,
        })
    }

    /// The decoded original of `product`: one in memory, or read and decoded now. The lock is
    /// held while decoding, so requests for the same image wait for one decoding instead of making
    /// their own.
    fn original_of(&self, product: &IndexedProduct) -> Result<Arc<Image>, &'static str> {
        let renditions = &self.shared.renditions;
        let mut originals = renditions
            .originals
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(at) = originals
            .kept
            .iter()
            .position(|k| k.id == product.entry.id && k.checksum == product.checksum)
        {
            let mut kept = originals.kept.remove(at);
            kept.last = Instant::now();
            let image = Arc::clone(&kept.image);
            originals.kept.push(kept);
            return Ok(image);
        }
        // The least recent original is released before the next one is decoded, so no more than
        // [`KEPT`] are ever alive.
        if originals.kept.len() >= KEPT {
            originals.kept.remove(0);
        }
        let image = Arc::new(read_original(&self.shared.directories, product)?);
        originals.kept.push(Kept {
            id: product.entry.id.clone(),
            checksum: product.checksum.clone(),
            image: Arc::clone(&image),
            last: Instant::now(),
        });
        Ok(image)
    }
}

/// Reads and decodes the original file of `product`.
fn read_original(
    directories: &crate::Directories,
    product: &IndexedProduct,
) -> Result<Image, &'static str> {
    const UNREADABLE: &str = "the original cannot be read";
    let file = File::open(directories(product.area).join(&product.path)).map_err(|_| UNREADABLE)?;
    let mut bytes = Vec::new();
    file.take(MAX_ORIGINAL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() as u64 > MAX_ORIGINAL_BYTES {
        return Err(RenditionError::TooLarge.reason());
    }
    decode::decode(bytes).map_err(RenditionError::reason)
}

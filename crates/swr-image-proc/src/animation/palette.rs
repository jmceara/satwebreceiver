// SPDX-License-Identifier: GPL-3.0-or-later

//! The palettes of an animated GIF (task 222).
//!
//! A single-channel frame has the 256 gray levels as its palette, so the GIF holds the picture
//! exactly. A colour frame is quantized to **one global palette** for the whole animation, built
//! from a histogram of the colours of sampled frames (median cut) and applied without dithering:
//! the same colour is the same index in every frame, so a still area never flickers, which
//! per-frame palettes cannot promise (a global palette is also smaller: one table in the file).
//!
//! Colours are counted and looked up at 5 bits per channel (32 768 cells); the lookup table of a
//! palette gives the nearest colour of every cell, so mapping a pixel is one table read. The cost
//! is a quantization error of at most 4 levels per channel before the palette itself.

/// Bits kept of each channel.
const BITS: u32 = 5;
/// Cells of the colour cube.
const CELLS: usize = 1 << (3 * BITS);

/// The 8-bit value at the centre of the cell `value` of one channel.
fn expand(value: usize) -> u8 {
    let value = u8::try_from(value & 31).unwrap_or(0);
    (value << 3) | 4
}

fn cell_of(r: u8, g: u8, b: u8) -> usize {
    (usize::from(r >> 3) << 10) | (usize::from(g >> 3) << 5) | usize::from(b >> 3)
}

/// How many pixels of each colour cell the sampled frames hold.
pub struct Histogram {
    counts: Vec<u32>,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            counts: vec![0; CELLS],
        }
    }
}

impl Histogram {
    /// Counts the pixels of an RGB frame (three samples each), looking at one pixel in `step`.
    pub fn add_rgb(&mut self, rgb: &[u8], step: usize) {
        for pixel in rgb.as_chunks::<3>().0.iter().step_by(step.max(1)) {
            let cell = cell_of(pixel[0], pixel[1], pixel[2]);
            self.counts[cell] = self.counts[cell].saturating_add(1);
        }
    }

    /// Whether no pixel was counted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.counts.iter().all(|&count| count == 0)
    }

    /// The palette of at most `colours` entries (2 to 256) that suits the counted pixels: median
    /// cut, each cut at the weighted median of the widest channel of the box that holds the most
    /// pixels. An empty histogram gives the gray palette.
    #[must_use]
    pub fn palette(&self, colours: usize) -> Palette {
        let wanted = colours.clamp(2, 256);
        let mut cells: Vec<Cell> = self
            .counts
            .iter()
            .enumerate()
            .filter(|(_, count)| **count > 0)
            .map(|(index, count)| Cell {
                r: (index >> 10) & 31,
                g: (index >> 5) & 31,
                b: index & 31,
                count: u64::from(*count),
            })
            .collect();
        if cells.is_empty() {
            return Palette::gray();
        }
        let mut boxes = vec![(0, cells.len())];
        while boxes.len() < wanted {
            // The splittable box with the most pixels (a box of one colour cannot be cut).
            let candidate = boxes
                .iter()
                .enumerate()
                .filter(|(_, (start, end))| end - start > 1)
                .max_by_key(|(_, (start, end))| {
                    (
                        cells[*start..*end].iter().map(|c| c.count).sum::<u64>(),
                        std::cmp::Reverse(*start),
                    )
                })
                .map(|(position, _)| position);
            let Some(position) = candidate else { break };
            let (start, end) = boxes[position];
            let slice = &mut cells[start..end];
            let channel = widest_channel(slice);
            slice.sort_by_key(|c| (c.channel(channel), c.r, c.g, c.b));
            let total: u64 = slice.iter().map(|c| c.count).sum();
            let mut seen = 0;
            let mut cut = 1;
            for (offset, cell) in slice.iter().enumerate() {
                seen += cell.count;
                if seen * 2 >= total {
                    cut = (offset + 1).min(slice.len() - 1);
                    break;
                }
            }
            boxes[position] = (start, start + cut);
            boxes.push((start + cut, end));
        }
        // The order of the entries is the order of the boxes: deterministic.
        boxes.sort_unstable();
        let colours = boxes
            .iter()
            .map(|(start, end)| average(&cells[*start..*end]))
            .collect();
        Palette::from_colours(colours)
    }
}

#[derive(Clone, Copy)]
struct Cell {
    r: usize,
    g: usize,
    b: usize,
    count: u64,
}

impl Cell {
    fn channel(&self, channel: usize) -> usize {
        [self.r, self.g, self.b][channel]
    }
}

fn widest_channel(cells: &[Cell]) -> usize {
    let mut widest = (0, 0);
    for channel in 0..3 {
        let low = cells.iter().map(|c| c.channel(channel)).min().unwrap_or(0);
        let high = cells.iter().map(|c| c.channel(channel)).max().unwrap_or(0);
        if high - low > widest.1 {
            widest = (channel, high - low);
        }
    }
    widest.0
}

fn average(cells: &[Cell]) -> [u8; 3] {
    let total: u64 = cells.iter().map(|c| c.count).sum::<u64>().max(1);
    let mean = |channel: usize| {
        let sum: u64 = cells
            .iter()
            .map(|c| u64::from(expand(c.channel(channel))) * c.count)
            .sum();
        u8::try_from((sum + total / 2) / total).unwrap_or(u8::MAX)
    };
    [mean(0), mean(1), mean(2)]
}

/// The colours of a GIF and the index of the nearest one for every colour cell.
pub struct Palette {
    colours: Vec<[u8; 3]>,
    /// `None` for the gray palette: the index of a gray pixel is its level.
    lookup: Option<Vec<u8>>,
}

impl Palette {
    /// The 256 gray levels.
    #[must_use]
    pub fn gray() -> Self {
        Self {
            colours: (0..=255).map(|level| [level; 3]).collect(),
            lookup: None,
        }
    }

    fn from_colours(colours: Vec<[u8; 3]>) -> Self {
        let lookup = (0..CELLS)
            .map(|cell| {
                let (r, g, b) = (
                    i32::from(expand(cell >> 10)),
                    i32::from(expand(cell >> 5)),
                    i32::from(expand(cell)),
                );
                let nearest = colours
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, c)| {
                        let (dr, dg, db) = (
                            r - i32::from(c[0]),
                            g - i32::from(c[1]),
                            b - i32::from(c[2]),
                        );
                        // Weighted like the eye: green counts most.
                        2 * dr * dr + 4 * dg * dg + 3 * db * db
                    })
                    .map_or(0, |(index, _)| index);
                u8::try_from(nearest).unwrap_or(0)
            })
            .collect();
        Self {
            colours,
            lookup: Some(lookup),
        }
    }

    /// Whether this is the gray palette.
    #[must_use]
    pub fn is_gray(&self) -> bool {
        self.lookup.is_none()
    }

    /// The number of colours.
    #[must_use]
    pub fn len(&self) -> usize {
        self.colours.len()
    }

    /// Whether the palette has no colour (never: kept for the convention of `len`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.colours.is_empty()
    }

    /// The colour of entry `index`.
    #[must_use]
    pub fn colour(&self, index: u8) -> [u8; 3] {
        self.colours
            .get(usize::from(index))
            .copied()
            .unwrap_or([0; 3])
    }

    /// The table as GIF wants it: `r, g, b` of every entry.
    #[must_use]
    pub fn rgb_table(&self) -> Vec<u8> {
        self.colours.iter().flatten().copied().collect()
    }

    /// The index of the entry nearest to the colour.
    #[must_use]
    pub fn index_of(&self, r: u8, g: u8, b: u8) -> u8 {
        match &self.lookup {
            Some(table) => table[cell_of(r, g, b)],
            // The index of a colour in the gray palette is its luma.
            None => luma(r, g, b),
        }
    }

    /// Maps an RGB frame (three samples per pixel) to palette indices.
    pub fn map_rgb(&self, rgb: &[u8], out: &mut Vec<u8>) {
        out.clear();
        out.extend(
            rgb.as_chunks::<3>()
                .0
                .iter()
                .map(|pixel| self.index_of(pixel[0], pixel[1], pixel[2])),
        );
    }
}

/// The luma of a colour, in 0 to 255 (Rec. 601 weights, integer).
#[must_use]
pub fn luma(r: u8, g: u8, b: u8) -> u8 {
    let value = (299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b) + 500) / 1000;
    u8::try_from(value).unwrap_or(u8::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gradient(width: usize, height: usize) -> Vec<u8> {
        let mut rgb = Vec::new();
        for y in 0..height {
            for x in 0..width {
                rgb.extend([
                    u8::try_from(x * 255 / (width - 1)).unwrap(),
                    u8::try_from(y * 255 / (height - 1)).unwrap(),
                    u8::try_from((x + y) * 255 / (width + height - 2)).unwrap(),
                ]);
            }
        }
        rgb
    }

    #[test]
    fn the_gray_palette_has_every_level_and_maps_a_gray_to_itself() {
        let palette = Palette::gray();
        assert_eq!(palette.len(), 256);
        assert!(palette.is_gray());
        for level in [0u8, 1, 127, 128, 255] {
            assert_eq!(palette.colour(level), [level; 3]);
            assert_eq!(palette.index_of(level, level, level), level);
        }
        assert_eq!(palette.rgb_table().len(), 768);
    }

    #[test]
    fn a_colour_palette_has_at_most_the_asked_colours_and_a_small_error() {
        let frame = gradient(64, 64);
        let mut histogram = Histogram::default();
        histogram.add_rgb(&frame, 1);
        let palette = histogram.palette(256);
        assert!(palette.len() <= 256 && palette.len() > 64);
        let mut indices = Vec::new();
        palette.map_rgb(&frame, &mut indices);
        let mut error = 0u64;
        let mut worst = 0u32;
        for (pixel, index) in frame.as_chunks::<3>().0.iter().zip(&indices) {
            let colour = palette.colour(*index);
            let distance: u32 = pixel
                .iter()
                .zip(colour)
                .map(|(a, b)| u32::from(a.abs_diff(b)))
                .max()
                .unwrap();
            error += u64::from(distance);
            worst = worst.max(distance);
        }
        // The documented bound on a smooth gradient: a mean error of at most 8 levels of 255 in
        // the worst channel, and no pixel more than 32 levels off.
        let mean = error / indices.len() as u64;
        assert!(mean <= 8, "mean error {mean}");
        assert!(worst <= 32, "worst error {worst}");
    }

    #[test]
    fn a_small_palette_is_honoured_and_a_flat_picture_needs_one_colour() {
        let mut histogram = Histogram::default();
        histogram.add_rgb(&gradient(32, 32), 1);
        assert!(histogram.palette(16).len() <= 16);
        let mut flat = Histogram::default();
        flat.add_rgb(&[200, 10, 30].repeat(100), 1);
        let palette = flat.palette(256);
        assert_eq!(palette.len(), 1);
        let index = palette.index_of(200, 10, 30);
        let colour = palette.colour(index);
        assert!(
            colour
                .iter()
                .zip([200u8, 10, 30])
                .all(|(a, b)| a.abs_diff(b) <= 4)
        );
    }

    #[test]
    fn the_same_colour_is_the_same_index_in_every_frame() {
        let mut histogram = Histogram::default();
        histogram.add_rgb(&gradient(48, 48), 1);
        let palette = histogram.palette(256);
        let (mut first, mut second) = (Vec::new(), Vec::new());
        let frame = gradient(48, 48);
        palette.map_rgb(&frame, &mut first);
        palette.map_rgb(&frame, &mut second);
        assert_eq!(first, second);
        // The build is deterministic too.
        let again = histogram.palette(256);
        assert_eq!(palette.rgb_table(), again.rgb_table());
    }

    #[test]
    fn an_empty_histogram_gives_the_gray_palette() {
        let histogram = Histogram::default();
        assert!(histogram.is_empty());
        assert!(histogram.palette(256).is_gray());
    }
}

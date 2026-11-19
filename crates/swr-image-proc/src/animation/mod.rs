// SPDX-License-Identifier: GPL-3.0-or-later

//! Animation export, the pure part (task 222): what an exported animation is asked to be
//! ([`job`]), the palettes of an animated GIF ([`palette`]) and the GIF writer ([`gif`]).
//!
//! Like the rest of this crate nothing here looks at the clock, spawns a thread or a process, or
//! opens a file: the writer takes any [`std::io::Write`] and the frames are plain 8-bit samples.
//! Reading the frames, the MP4 encoder (an external program), the job queue and the storage of the
//! result belong to the Image Manager (`swr-image`, `animation`).

pub mod gif;
pub mod job;
pub mod layout;
pub mod palette;
pub mod transition;

pub use gif::{AnimationError, GifWriter, frame_delay_centiseconds};
pub use job::{Format, Output, OutputError};
pub use layout::{Geometry, GeometryError, Layout, Plane};
pub use palette::{Histogram, Palette};
pub use transition::{Moment, Style, Timing};

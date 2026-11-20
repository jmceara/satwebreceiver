// SPDX-License-Identifier: GPL-3.0-or-later

//! Reading the rotated log files back: filtered, paged, exported (task 156).
//!
//! Every read is streamed line by line and bounded: by the entries kept in memory, by the bytes
//! produced and by a time budget. Nothing here loads a file whole, and nothing writes a file.

mod filter;
mod scan;

pub use filter::{Filter, MAX_TEXT_CHARS, Prepared, parse_line, redacted, sortable_time};
pub use scan::{
    ExportFormat, Exported, MAX_LATEST, MAX_LIMIT, MAX_LINE_BYTES, MAX_OFFSET, Page, export, files,
    latest, search,
};

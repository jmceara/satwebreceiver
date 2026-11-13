// SPDX-License-Identifier: GPL-3.0-or-later

//! The product output shared by the product handlers (task 084; tasks 169 and 085 reuse it): each
//! product leaves the file reconstruction stage as two file units, the product itself (its original
//! bytes, type `<handler>-<kind>`) followed by its **product record** (type [`RECORD_KIND`], name
//! `<product name>.record`), a text of `key=value` lines that carries the metadata a `FileUnit` has
//! no field for. The sink of task 168 writes the record beside the product.
//!
//! Values from the stream are metadata only: the record escapes every octet outside printable
//! ASCII and the backslash, so a value can never add a line or a key; product names are built by
//! the handlers from validated characters only (the rules of `FileUnit::set_name`).

use std::fmt::Write as _;

use swr_core::{FileUnit, Unit};
use swr_plugin::Output;

use crate::lrit::ReconstructedFile;

/// Product type of a record unit.
pub const RECORD_KIND: &str = "product-record";
/// Prefix of the product type of a file whose kind has a handler that only delivers it raw, with
/// its header metadata (`unhandled-<kind>`, task 169).
pub const UNHANDLED_PREFIX: &str = "unhandled-";
/// Suffix of a record unit's name.
pub const RECORD_SUFFIX: &str = ".record";
/// First line of every record: the format and its version.
pub const RECORD_FORMAT: &str = "swr-product-record/1";
/// Longest product name a handler builds, so that the record name stays within the 255 octets of
/// a file unit name.
pub const MAX_PRODUCT_NAME: usize = 240;

/// Completeness of a product.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProductStatus {
    /// Every octet of the product was received and, for an archive member, verified.
    Complete,
    /// Part of the product is missing or filled; delivered because its format allows it.
    Incomplete,
    /// The product could not be extracted from its container: the container's original bytes are
    /// delivered instead, with the reason.
    NotExtracted,
}

impl ProductStatus {
    /// Stable name used in the record.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Complete => "complete",
            Self::Incomplete => "incomplete",
            Self::NotExtracted => "not-extracted",
        }
    }
}

/// The metadata of one product, as ordered `key=value` pairs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProductRecord {
    fields: Vec<(&'static str, String)>,
}

impl ProductRecord {
    /// An empty record.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a field; the value is escaped (`\\` for a backslash, `\xHH` for every octet outside
    /// printable ASCII).
    pub fn set(&mut self, key: &'static str, value: &str) {
        self.set_bytes(key, value.as_bytes());
    }

    /// Adds a field from raw octets (non-UTF-8 octets escaped like any other).
    pub fn set_bytes(&mut self, key: &'static str, value: &[u8]) {
        let mut escaped = String::with_capacity(value.len());
        for &b in value {
            match b {
                b'\\' => escaped.push_str("\\\\"),
                0x20..=0x7e => escaped.push(char::from(b)),
                _ => {
                    let _ = write!(escaped, "\\x{b:02X}");
                }
            }
        }
        self.fields.push((key, escaped));
    }

    /// Appends the fields of `other`, in order.
    pub fn extend(&mut self, other: Self) {
        self.fields.extend(other.fields);
    }

    /// The escaped value of the first field named `key`.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields
            .iter()
            .find(|(k, _)| *k == key)
            .map(|(_, v)| v.as_str())
    }

    /// The text of the record: the format line, then one `key=value` line per field.
    #[must_use]
    pub fn encode(&self) -> String {
        let mut text = format!("format={RECORD_FORMAT}\n");
        for (key, value) in &self.fields {
            let _ = writeln!(text, "{key}={value}");
        }
        text
    }
}

/// One product ready to leave the stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Product {
    /// Unit name (validated characters, at most [`MAX_PRODUCT_NAME`] octets).
    pub name: String,
    /// Product type of the unit (`<handler>-<kind>`).
    pub kind: String,
    /// The product's original bytes.
    pub bytes: Vec<u8>,
    /// Completeness.
    pub status: ProductStatus,
    /// Metadata.
    pub record: ProductRecord,
}

impl Product {
    /// A product whose record starts with the fields every product has (`product`, `type`,
    /// `status`, `reason` when given, `size`), followed by `record`.
    #[must_use]
    pub fn build(
        name: String,
        kind: String,
        bytes: Vec<u8>,
        status: ProductStatus,
        reason: Option<&str>,
        record: ProductRecord,
    ) -> Self {
        let mut fields = ProductRecord::new();
        fields.set("product", &name);
        fields.set("type", &kind);
        fields.set("status", status.name());
        if let Some(reason) = reason {
            fields.set("reason", reason);
        }
        fields.set("size", &bytes.len().to_string());
        fields.extend(record);
        Self {
            name,
            kind,
            bytes,
            status,
            record: fields,
        }
    }
}

/// The record fields that identify the file a product comes from: its name, its transport
/// identifiers and the stream time of its last packet (absent when the units carry no time).
#[must_use]
pub fn source_record(file: &ReconstructedFile) -> ProductRecord {
    let mut r = ProductRecord::new();
    r.set("source.file", &file.name);
    r.set("source.channel", &file.channel.to_string());
    r.set("source.apid", &file.apid.to_string());
    r.set("source.counter", &file.file_counter.to_string());
    if let Some(t) = file.last_time {
        r.set("received.stream_s", &format!("{:.3}", t.as_secs_f64()));
    }
    r
}

/// The product name stem: the file name without its `.lrit` extension, restricted to letters,
/// digits, `.`, `_`, `-` and to a length that leaves room for an index and an extension (at most
/// 16 octets under [`MAX_PRODUCT_NAME`]); `vc<channel>-apid<apid>-file<counter>` when nothing
/// usable is left. Names from the stream are never used as they are.
#[must_use]
pub fn stem(file: &ReconstructedFile) -> String {
    let name = file.name.as_str();
    let base = match name.len().checked_sub(5) {
        Some(cut) if name.is_char_boundary(cut) && name[cut..].eq_ignore_ascii_case(".lrit") => {
            &name[..cut]
        }
        _ => name,
    };
    let mut stem: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(MAX_PRODUCT_NAME - 16)
        .collect();
    if stem.is_empty() || stem.starts_with('.') {
        stem = format!(
            "vc{}-apid{}-file{}",
            file.channel, file.apid, file.file_counter
        );
    }
    stem
}

/// Writes `product` and its record into `output`, numbering them from `*sequence`; returns the
/// units written (2, or 0 when a unit could not be built or the output refused it).
pub fn push_product(product: &Product, output: &mut Output, sequence: &mut u64) -> usize {
    let text = product.record.encode();
    let record_name = format!("{}{RECORD_SUFFIX}", product.name);
    let (Some(item), Some(record)) = (
        file_unit(
            &product.name,
            &product.kind,
            &product.bytes,
            product.status == ProductStatus::Complete,
        ),
        file_unit(&record_name, RECORD_KIND, text.as_bytes(), true),
    ) else {
        return 0;
    };
    if output.room() < 2 {
        return 0;
    }
    let mut written = 0;
    for mut unit in [item, record] {
        unit.header.sequence = *sequence;
        *sequence += 1;
        if output.push(Unit::File(unit)).is_none() {
            written += 1;
        }
    }
    written
}

fn file_unit(name: &str, kind: &str, bytes: &[u8], complete: bool) -> Option<FileUnit> {
    let mut unit = FileUnit::with_bound(bytes.len().max(1)).ok()?;
    unit.set_name(name, kind).ok()?;
    unit.extend(bytes).ok()?;
    unit.complete = complete;
    Some(unit)
}

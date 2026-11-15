// SPDX-License-Identifier: GPL-3.0-or-later

//! Message and text product processing (task 169): the product handler of the text kind. It
//! receives the reconstructed files classified as text (GTS messages, file type 1, and
//! alphanumeric text, file type 2, that are not EMWIN) and delivers, for each one, the **original
//! bytes** of its data field as a product and a **rendition**: the same text decoded to UTF-8, with
//! the source encoding documented, invalid octets replaced visibly and control characters
//! neutralized. Each product leaves with its record ([`crate::product`]).
//!
//! A pure transformation: no disk or network I/O. Identifiers come from `docs/protocols/lrit.md`
//! (row id in brackets; `tests/protocol_rows.rs` checks that each cited row exists). Text from the
//! air is untrusted: sizes are limited ([`TextLimits`]), a name or title from the stream is
//! metadata only (the product name is built by [`crate::product::stem`] from validated characters),
//! no input panics, and nothing is dropped silently: every case is counted ([`TextStatus`]). The
//! rendition is **plain text**: no consumer may interpret it as markup.

use std::sync::Arc;

use swr_decoder::lrit::{LritHeaders, TimeStamp};
use swr_plugin::Output;

use crate::file_reconstruction::HandlerBuilder;
use crate::lrit::{FILE_TYPE_GTS, ProductHandler, ProductKind, ReconstructedFile, noaa_header};
use crate::product::{Product, ProductRecord, ProductStatus, push_product, source_record, stem};
use crate::report::Published;

/// [LRIT-PRD-03] `product_id` of the NWS products on the GOES-R stream. Implementation only (S4).
pub const PRODUCT_NWS: u16 = 6;
/// [LRIT-PRD-03] `product_id` of the EMWIN stream, whose text bulletins are NWS products in WMO heading
/// form. Confirmed on the 847 bulletins of the capture of 2026-11-14 (task 210); the stage gives EMWIN
/// files to the EMWIN handler, this only classifies a file handed to the text handler directly.
pub const PRODUCT_EMWIN_TEXT: u16 = 9;
/// [LRIT-PRD-03] `product_id` of text on the GOES-N LRIT, an NWS report when the annotation starts
/// with [`NWS_ANNOTATION_PREFIX`]. Implementation only (S4).
pub const PRODUCT_TEXT_GOES_N: u16 = 1;
/// [LRIT-PRD-03] prefix of the annotation of an NWS report. Implementation only (S4).
pub const NWS_ANNOTATION_PREFIX: &str = "NWS";
/// [LRIT-PRD-01] source encoding of the data field of a text file: UTF-8, of which 7-bit ASCII is a
/// subset. Observed on the administrative message of 2026-11-14 (task 210: en dashes as `E2 80 93`);
/// the document obtained does not state it.
pub const SOURCE_ENCODING: &str = "UTF-8";
/// [LRIT-PRD-05] days from the epoch of the time stamp record (1958-01-01) to the Unix epoch.
/// Confirmed (S1 appendix B.4).
pub const DAYS_1958_TO_1970: i64 = 4_383;

/// Product type prefix of the units of this handler (`text-<kind>`).
pub const PRODUCT_PREFIX: &str = "text";
/// Product type of a rendition.
pub const RENDITION_KIND: &str = "text-rendition";
/// Extension of the original bytes of a message.
pub const EXTENSION_RAW: &str = "raw";
/// Extension of a rendition.
pub const EXTENSION_RENDITION: &str = "txt";
/// Longest title (first line of the rendition) kept in a record, in characters.
pub const MAX_TITLE: usize = 80;
/// Longest ancillary text kept in a record, in octets.
pub const MAX_ANCILLARY: usize = 256;

/// The kinds of text product.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TextKind {
    /// An NWS text product, [LRIT-PRD-03].
    Nws,
    /// A GTS message (file type 1), [LRIT-PRD-02].
    Gts,
    /// An administrative message: any other text file, [LRIT-PRD-04].
    Admin,
}

impl TextKind {
    /// Every kind, in order.
    pub const ALL: [Self; 3] = [Self::Nws, Self::Gts, Self::Admin];

    /// Stable name (the unit type is `text-<name>`).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Nws => "nws",
            Self::Gts => "gts",
            Self::Admin => "admin",
        }
    }

    /// Index in [`Self::ALL`].
    #[must_use]
    pub fn index(self) -> usize {
        self as usize
    }
}

/// The kind of a text file from its identifying header fields ([LRIT-PRD-02] to [LRIT-PRD-04]):
/// file type 1 is a GTS message; a text file of NOAA product [`PRODUCT_NWS`], or of product
/// [`PRODUCT_TEXT_GOES_N`] whose annotation starts with [`NWS_ANNOTATION_PREFIX`], is an NWS
/// product; any other text file is an administrative message.
#[must_use]
pub fn text_kind(file_type: u8, product_id: Option<u16>, annotation: Option<&str>) -> TextKind {
    if file_type == FILE_TYPE_GTS {
        return TextKind::Gts;
    }
    let nws = match product_id {
        Some(PRODUCT_NWS | PRODUCT_EMWIN_TEXT) => true,
        Some(PRODUCT_TEXT_GOES_N) => {
            annotation.is_some_and(|a| a.starts_with(NWS_ANNOTATION_PREFIX))
        }
        _ => false,
    };
    if nws { TextKind::Nws } else { TextKind::Admin }
}

/// Size limit of a message (documented in `docs/modules/swr-plugin-goes-hrit.md`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TextLimits {
    /// Largest data field decoded, in octets; a larger message leaves as its original bytes only,
    /// `not-extracted`.
    pub max_octets: usize,
}

impl Default for TextLimits {
    /// 1 MiB (the text files of the reference recording are under 50 kB).
    fn default() -> Self {
        Self {
            max_octets: 1 << 20,
        }
    }
}

// ---- Rendition. ----

/// The rendition of a message and what it took to make it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendition {
    /// The decoded text (UTF-8, plain text).
    pub text: String,
    /// Octets outside the source encoding, each replaced by U+FFFD.
    pub replaced: u64,
    /// Control characters replaced by their control picture (U+2400 block).
    pub controls: u64,
    /// Lines of the rendition (line breaks plus a last unterminated line).
    pub lines: u64,
}

/// Decodes `data` ([`SOURCE_ENCODING`]) into a rendition. Line ends (CR LF, CR, LF) become LF and the
/// tab stays; every other C0 control and DEL becomes its control picture (U+2400 + code, U+2421 for
/// DEL), counted; a valid UTF-8 sequence becomes its character, except the C1 controls and the
/// bidirectional formatting characters, which become U+FFFD and are counted as controls; every octet
/// that does not form a valid sequence becomes U+FFFD, counted ([LRIT-PRD-01]). Nothing is dropped:
/// the rendition has one character for each ASCII or invalid octet and for each multi-octet
/// sequence, less one for each CR LF pair.
#[must_use]
pub fn render(data: &[u8]) -> Rendition {
    let mut r = Rendition {
        text: String::with_capacity(data.len()),
        ..Rendition::default()
    };
    let mut after_cr = false;
    let mut open_line = false;
    for chunk in data.utf8_chunks() {
        for c in chunk.valid().chars() {
            let was_cr = std::mem::take(&mut after_cr);
            match c {
                '\n' if was_cr => {}
                '\n' | '\r' => {
                    r.text.push('\n');
                    r.lines += 1;
                    open_line = false;
                    after_cr = c == '\r';
                }
                '\t' | ' '..='~' => {
                    r.text.push(c);
                    open_line = true;
                }
                '\u{0}'..='\u{1f}' | '\u{7f}' => {
                    let picture = if c == '\u{7f}' {
                        0x2421
                    } else {
                        0x2400 + u32::from(c)
                    };
                    r.text.push(char::from_u32(picture).unwrap_or('\u{fffd}'));
                    r.controls += 1;
                    open_line = true;
                }
                c if neutralized(c) => {
                    r.text.push('\u{fffd}');
                    r.controls += 1;
                    open_line = true;
                }
                c => {
                    r.text.push(c);
                    open_line = true;
                }
            }
        }
        for _ in chunk.invalid() {
            after_cr = false;
            r.text.push('\u{fffd}');
            r.replaced += 1;
            open_line = true;
        }
    }
    r.lines += u64::from(open_line);
    r
}

/// Characters of valid UTF-8 a plain-text rendition must not carry: the C1 controls and the
/// bidirectional formatting characters (they can reorder what a reader sees), and the byte order
/// mark.
fn neutralized(c: char) -> bool {
    matches!(
        c,
        '\u{80}'..='\u{9f}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
    )
}

/// The first non-blank line of a rendition, at most [`MAX_TITLE`] characters.
fn title(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .map(|l| l.chars().take(MAX_TITLE).collect())
}

// ---- Time stamp. ----

/// The UTC time of a time stamp record (type 5) as RFC 3339 text, or `None` for milliseconds past
/// the end of a day ([LRIT-PRD-05]; the leading octet is not checked, open item O9).
#[must_use]
pub fn time_stamp_rfc3339(stamp: &TimeStamp) -> Option<String> {
    const DAY_MS: u32 = 86_400_000;
    if stamp.milliseconds >= DAY_MS {
        return None;
    }
    let (year, month, day) = civil_from_days(i64::from(stamp.days) - DAYS_1958_TO_1970);
    let seconds = stamp.milliseconds / 1000;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60,
        stamp.milliseconds % 1000
    ))
}

/// Proleptic Gregorian date of a day count from 1970-01-01.
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let day_of_era = z.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let shifted_month = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * shifted_month + 2) / 5 + 1;
    let month = if shifted_month < 10 {
        shifted_month + 3
    } else {
        shifted_month - 9
    };
    (year_of_era + era * 400 + i64::from(month <= 2), month, day)
}

// ---- Extraction. ----

/// One text product: its kind (`None` for a rendition) and the product ready to leave the stage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextProduct {
    /// Kind of the message; `None` for the rendition product.
    pub kind: Option<TextKind>,
    /// The product (name, unit type, bytes, status, record).
    pub product: Product,
}

/// What one text file gave.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extraction {
    /// The products, in order: the original bytes, then the rendition (none for an empty message).
    pub products: Vec<TextProduct>,
    /// The kind of the message, when the headers parsed.
    pub kind: Option<TextKind>,
    /// The data field is empty: nothing is delivered (the store refuses an empty product).
    pub empty: bool,
    /// The data field is over the limit: the original bytes only, `not-extracted`.
    pub oversize: bool,
    /// The headers do not parse: the whole file, `not-extracted`.
    pub damaged: bool,
    /// Octets replaced in the rendition.
    pub replaced: u64,
    /// Control characters neutralized in the rendition.
    pub controls: u64,
}

/// The record fields of the identifying headers of `file`.
fn header_record(headers: &LritHeaders<'_>, kind: TextKind) -> ProductRecord {
    let mut r = ProductRecord::new();
    r.set("text.kind", kind.name());
    r.set("lrit.file_type", &headers.primary.file_type.to_string());
    if let Some(n) = noaa_header(headers) {
        r.set("noaa.agency", n.agency);
        r.set("noaa.product_id", &n.product_id.to_string());
        r.set("noaa.product_sub_id", &n.product_sub_id.to_string());
        r.set("noaa.parameter", &n.parameter.to_string());
        r.set("noaa.compression", &n.compression.to_string());
    }
    if let Some(a) = headers.annotation() {
        r.set("annotation", a);
    }
    if let Some(a) = headers.ancillary_text() {
        let end = (0..=MAX_ANCILLARY.min(a.len()))
            .rev()
            .find(|&i| a.is_char_boundary(i))
            .unwrap_or(0);
        r.set("ancillary", &a[..end]);
    }
    if let Some(t) = headers.time_stamp().as_ref().and_then(time_stamp_rfc3339) {
        r.set("transmitted", &t);
        r.set("transmitted.zone", "UTC");
        r.set("transmitted.source", "time stamp record (LRIT-PRD-05)");
    }
    r
}

/// The products of one text file (a pure function of the file and the limits).
#[must_use]
pub fn extract(file: &ReconstructedFile, limits: &TextLimits) -> Extraction {
    let mut out = Extraction::default();
    let stem = stem(file);
    let incomplete = !file.complete || !file.filled.is_empty();
    let Ok(headers) = file.headers() else {
        out.damaged = true;
        out.kind = Some(TextKind::Admin);
        out.products.push(TextProduct {
            kind: Some(TextKind::Admin),
            product: Product::build(
                format!("{stem}.{EXTENSION_RAW}"),
                format!("{PRODUCT_PREFIX}-{}", TextKind::Admin.name()),
                file.bytes.clone(),
                ProductStatus::NotExtracted,
                Some("lrit headers do not parse"),
                source_record(file),
            ),
        });
        return out;
    };
    let noaa = noaa_header(&headers).map(|n| n.product_id);
    let kind = text_kind(headers.primary.file_type, noaa, headers.annotation());
    out.kind = Some(kind);
    let data = file.data_field();
    if data.is_empty() {
        out.empty = true;
        return out;
    }
    let mut record = source_record(file);
    record.extend(header_record(&headers, kind));
    let unit_kind = format!("{PRODUCT_PREFIX}-{}", kind.name());
    let original_name = format!("{stem}.{EXTENSION_RAW}");
    let rendition_name = format!("{stem}.{EXTENSION_RENDITION}");
    let (status, reason) = if incomplete {
        (ProductStatus::Incomplete, Some("file incomplete"))
    } else {
        (ProductStatus::Complete, None)
    };

    if data.len() > limits.max_octets {
        out.oversize = true;
        record.set("text.octets", &data.len().to_string());
        out.products.push(TextProduct {
            kind: Some(kind),
            product: Product::build(
                original_name,
                unit_kind,
                data.to_vec(),
                ProductStatus::NotExtracted,
                Some("message over the size limit"),
                record,
            ),
        });
        return out;
    }

    let rendition = render(data);
    out.replaced = rendition.replaced;
    out.controls = rendition.controls;
    let mut original = record.clone();
    original.set("text.octets", &data.len().to_string());
    original.set("text.replaced", &rendition.replaced.to_string());
    original.set("text.controls", &rendition.controls.to_string());
    if let Some(t) = title(&rendition.text) {
        original.set("text.title", &t);
    }
    original.set("text.rendition", &rendition_name);
    out.products.push(TextProduct {
        kind: Some(kind),
        product: Product::build(
            original_name.clone(),
            unit_kind,
            data.to_vec(),
            status,
            reason,
            original,
        ),
    });

    let mut derived = record;
    derived.set("rendition.of", &original_name);
    derived.set(
        "rendition.format",
        "text/plain; charset=UTF-8; never markup",
    );
    derived.set("rendition.source_encoding", SOURCE_ENCODING);
    derived.set("rendition.replaced", &rendition.replaced.to_string());
    derived.set("rendition.controls", &rendition.controls.to_string());
    derived.set("rendition.lines", &rendition.lines.to_string());
    out.products.push(TextProduct {
        kind: None,
        product: Product::build(
            rendition_name,
            RENDITION_KIND.to_owned(),
            rendition.text.into_bytes(),
            status,
            reason,
            derived,
        ),
    });
    out
}

// ---- Handler. ----

/// Counters of the text handler.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TextStatus {
    /// Messages received (text files given to the handler).
    pub messages: u64,
    /// Messages by kind (order of [`TextKind::ALL`]), counting those delivered raw or empty.
    pub by_kind: [u64; 3],
    /// Renditions delivered.
    pub renditions: u64,
    /// Products delivered incomplete or not extracted.
    pub products_incomplete: u64,
    /// Messages not delivered decoded: over the size limit or with damaged headers.
    pub products_rejected: u64,
    /// Messages over the size limit.
    pub oversize: u64,
    /// Messages whose headers did not parse.
    pub damaged_files: u64,
    /// Messages with an empty data field: nothing delivered.
    pub empty: u64,
    /// Octets replaced in renditions (outside the source encoding).
    pub replaced_octets: u64,
    /// Control characters neutralized in renditions.
    pub neutralized_controls: u64,
    /// Units the output refused or that could not be built.
    pub output_failures: u64,
}

/// The statistics cell of the text handler.
pub type TextReport = Published<TextStatus>;

/// The text product handler.
pub struct TextHandler {
    limits: TextLimits,
    report: Arc<TextReport>,
    status: TextStatus,
    sequence: u64,
}

impl TextHandler {
    /// A handler publishing into `report`.
    #[must_use]
    pub fn new(limits: TextLimits, report: Arc<TextReport>) -> Self {
        Self {
            limits,
            report,
            status: TextStatus::default(),
            sequence: 0,
        }
    }

    /// The builder to register with `FileReconstructionFactory::with_handler`.
    #[must_use]
    pub fn builder(limits: TextLimits, report: Arc<TextReport>) -> HandlerBuilder {
        Arc::new(move || {
            Box::new(Self::new(limits, Arc::clone(&report))) as Box<dyn ProductHandler>
        })
    }
}

impl ProductHandler for TextHandler {
    fn kind(&self) -> ProductKind {
        ProductKind::Text
    }

    fn max_outputs(&self) -> usize {
        // The original bytes and the rendition, each with its record.
        4
    }

    fn max_unit(&self) -> usize {
        // A rendition has at most three UTF-8 octets per octet of the message (U+FFFD and the
        // control pictures).
        self.limits.max_octets.saturating_mul(3)
    }

    fn handle(&mut self, file: &ReconstructedFile, output: &mut Output) -> usize {
        let x = extract(file, &self.limits);
        let s = &mut self.status;
        s.messages += 1;
        if let Some(kind) = x.kind {
            s.by_kind[kind.index()] += 1;
        }
        s.empty += u64::from(x.empty);
        s.oversize += u64::from(x.oversize);
        s.damaged_files += u64::from(x.damaged);
        s.products_rejected += u64::from(x.oversize || x.damaged);
        s.replaced_octets += x.replaced;
        s.neutralized_controls += x.controls;
        let mut written = 0;
        for p in &x.products {
            s.renditions += u64::from(p.kind.is_none());
            if p.product.status != ProductStatus::Complete {
                s.products_incomplete += 1;
            }
            let n = push_product(&p.product, output, &mut self.sequence);
            if n < 2 {
                s.output_failures += 1;
            }
            written += n;
        }
        self.report.publish(&self.status);
        written
    }

    fn reset(&mut self) {
        self.status = TextStatus::default();
        self.sequence = 0;
        self.report.publish(&self.status);
    }
}

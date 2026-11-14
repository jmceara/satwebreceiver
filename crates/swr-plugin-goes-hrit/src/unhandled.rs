// SPDX-License-Identifier: GPL-3.0-or-later

//! Kinds of file whose content format is not documented (task 169): DCS files and every other kind
//! the classification does not name. The handler never decodes them — decoding by guesswork is
//! forbidden — and delivers each file as received (headers and data field, unmodified) with the
//! metadata of its headers, as a product of type `unhandled-<kind>`; each one is counted. The kind
//! is `Not Implemented` (`docs/modules/swr-plugin-goes-hrit.md#message-and-text-processing`).
//!
//! A pure transformation: no disk or network I/O, no input panics, the name is built from the stage's
//! file name, which holds validated characters only.

use std::sync::Arc;

use swr_plugin::Output;

use crate::file_reconstruction::HandlerBuilder;
use crate::lrit::{ProductHandler, ProductKind, ReconstructedFile, noaa_header};
use crate::product::{
    MAX_PRODUCT_NAME, Product, ProductRecord, ProductStatus, UNHANDLED_PREFIX, push_product,
    source_record,
};
use crate::report::Published;

/// Why the files are not decoded (the `unhandled.reason` field of every record).
pub const REASON: &str = "content format not documented";

/// Counters of the handler of one unhandled kind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UnhandledStatus {
    /// Files received and delivered raw.
    pub files: u64,
    /// Octets delivered.
    pub octets: u64,
    /// Files delivered incomplete.
    pub incomplete: u64,
    /// Units the output refused or that could not be built.
    pub output_failures: u64,
}

/// The statistics cell of one unhandled-kind handler.
pub type UnhandledReport = Published<UnhandledStatus>;

/// The record fields of the headers of `file` that identify it, for a kind that is not decoded.
fn header_record(file: &ReconstructedFile) -> ProductRecord {
    let mut r = ProductRecord::new();
    r.set("unhandled.kind", file.kind.name());
    r.set("unhandled.reason", REASON);
    let Ok(headers) = file.headers() else {
        r.set("lrit.headers", "do not parse");
        return r;
    };
    r.set("lrit.file_type", &headers.primary.file_type.to_string());
    r.set(
        "lrit.data_field_bits",
        &headers.primary.data_field_bits.to_string(),
    );
    let types: Vec<String> = headers
        .records()
        .flatten()
        .map(|h| h.header_type.to_string())
        .collect();
    r.set("lrit.records", &types.join(","));
    if let Some(n) = noaa_header(&headers) {
        r.set("noaa.agency", n.agency);
        r.set("noaa.product_id", &n.product_id.to_string());
        r.set("noaa.product_sub_id", &n.product_sub_id.to_string());
        r.set("noaa.parameter", &n.parameter.to_string());
        r.set("noaa.compression", &n.compression.to_string());
    }
    if let Some(a) = headers.annotation() {
        r.set("annotation", a);
    }
    r
}

/// The product of one file of an unhandled kind: the file as received, its record carrying the
/// header metadata. The name is the stage's file name, or the transport identifiers when it is too
/// long for a record name.
#[must_use]
pub fn deliver(file: &ReconstructedFile) -> Product {
    let name = if file.name.len() <= MAX_PRODUCT_NAME {
        file.name.clone()
    } else {
        format!(
            "vc{}-apid{}-file{}.lrit",
            file.channel, file.apid, file.file_counter
        )
    };
    let incomplete = !file.complete || !file.filled.is_empty();
    let (status, reason) = if incomplete {
        (ProductStatus::Incomplete, Some("file incomplete"))
    } else {
        (ProductStatus::Complete, None)
    };
    let mut record = source_record(file);
    record.extend(header_record(file));
    Product::build(
        name,
        format!("{UNHANDLED_PREFIX}{}", file.kind.name()),
        file.bytes.clone(),
        status,
        reason,
        record,
    )
}

/// The handler of one kind without a documented content format.
pub struct UnhandledHandler {
    kind: ProductKind,
    report: Arc<UnhandledReport>,
    status: UnhandledStatus,
    sequence: u64,
}

impl UnhandledHandler {
    /// A handler of `kind` publishing into `report`.
    #[must_use]
    pub fn new(kind: ProductKind, report: Arc<UnhandledReport>) -> Self {
        Self {
            kind,
            report,
            status: UnhandledStatus::default(),
            sequence: 0,
        }
    }

    /// The builder to register with `FileReconstructionFactory::with_handler`.
    #[must_use]
    pub fn builder(kind: ProductKind, report: Arc<UnhandledReport>) -> HandlerBuilder {
        Arc::new(move || Box::new(Self::new(kind, Arc::clone(&report))) as Box<dyn ProductHandler>)
    }
}

impl ProductHandler for UnhandledHandler {
    fn kind(&self) -> ProductKind {
        self.kind
    }

    fn max_outputs(&self) -> usize {
        // The file and its record.
        2
    }

    fn handle(&mut self, file: &ReconstructedFile, output: &mut Output) -> usize {
        let product = deliver(file);
        let s = &mut self.status;
        s.files += 1;
        s.octets += product.bytes.len() as u64;
        s.incomplete += u64::from(product.status != ProductStatus::Complete);
        let written = push_product(&product, output, &mut self.sequence);
        if written < 2 {
            s.output_failures += 1;
        }
        self.report.publish(&self.status);
        written
    }

    fn reset(&mut self) {
        self.status = UnhandledStatus::default();
        self.sequence = 0;
        self.report.publish(&self.status);
    }
}

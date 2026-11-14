// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the image handler (`swr_plugin_goes_hrit::image`, task 085): image headers from
//! the air are untrusted. The input is cut into image files whose header fields (image structure,
//! segment identification, NOAA header, annotation, ancillary text) and data field come from the
//! fuzzer; each is given to one handler as a decompressed file, as a compressed one and truncated,
//! then the handler is flushed. Properties: no panic; never more images in assembly than the limit
//! and never more sample octets than the limits allow (small limits keep each run bounded in memory
//! and time); every image unit is followed by its record, every record line is `key=value`; every
//! name follows the file unit rules; nothing is held after the flush.
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-plugin-goes-hrit/tests/image.rs`, the `proptest` case
//! `arbitrary_headers_and_data_never_panic`).
//!
//! Run, from the repository root's `fuzz/` folder: `cargo +nightly fuzz run image`

#![no_main]

use std::sync::Arc;
use std::time::Duration;

use libfuzzer_sys::fuzz_target;
use swr_core::Unit;
use swr_plugin::Output;
use swr_plugin_goes_hrit::image::{ImageHandler, ImageLimits, ImageReport};
use swr_plugin_goes_hrit::lrit::{ProductHandler, ProductKind, ReconstructedFile};

const LIMITS: ImageLimits = ImageLimits {
    max_open: 2,
    max_columns: 96,
    max_lines: 96,
    timeout: Duration::from_secs(5),
    max_encoded_octets: 1 << 20,
};

fn record(kind: u8, payload: &[u8]) -> Vec<u8> {
    let mut r = vec![kind];
    r.extend_from_slice(&((payload.len() + 3) as u16).to_be_bytes());
    r.extend_from_slice(payload);
    r
}

/// One image file from 24 octets of header fields and the rest as text and data.
fn image_file(chunk: &[u8]) -> Vec<u8> {
    let (fields, rest) = chunk.split_at(chunk.len().min(24));
    let mut f = fields.to_vec();
    f.resize(24, 0);
    let split = rest.len().min(usize::from(f[23]));
    let (text, data) = rest.split_at(split);
    let mut headers = Vec::new();
    headers.extend(record(1, &f[0..6]));
    if f[22] & 1 == 1 {
        headers.extend(record(128, &f[6..20]));
    }
    let mut noaa = b"NOAA".to_vec();
    noaa.extend_from_slice(&[0, f[20], 0, 13, 0, 0, f[21]]);
    headers.extend(record(129, &noaa));
    headers.extend(record(4, text));
    headers.extend(record(6, text));
    let mut out = vec![0, 0, 16, 0];
    out.extend_from_slice(&((16 + headers.len()) as u32).to_be_bytes());
    out.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    out.extend(headers);
    out.extend_from_slice(data);
    out
}

fn reconstructed(bytes: Vec<u8>, decompressed: bool, time: u64) -> ReconstructedFile {
    ReconstructedFile {
        channel: 1,
        apid: 0,
        file_counter: 0,
        decompressed: decompressed.then(|| bytes.clone()),
        compressed: true,
        kind: ProductKind::Image,
        name: "FUZZ.lrit".to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: Some(Duration::from_secs(time)),
        bytes,
    }
}

fn check(output: &mut Output) {
    let units: Vec<_> = output
        .drain()
        .map(|u| match u {
            Unit::File(f) => f,
            _ => panic!("not a file unit"),
        })
        .collect();
    for (i, u) in units.iter().enumerate() {
        assert!(!u.name().starts_with('.') && !u.name().contains(['/', '\\']));
        if u.kind().starts_with("image-") {
            let record = units.get(i + 1).expect("record after the image");
            assert_eq!(record.kind(), "product-record");
            let text = std::str::from_utf8(record.content()).expect("record is text");
            assert!(text.lines().all(|l| l.contains('=')));
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let report = Arc::new(ImageReport::default());
    let mut handler = ImageHandler::new(LIMITS, Arc::clone(&report));
    let mut output = Output::with_capacity(64);
    for (i, chunk) in data.chunks(400).enumerate() {
        let bytes = image_file(chunk);
        let time = i as u64 * 3;
        handler.handle(&reconstructed(bytes.clone(), true, time), &mut output);
        check(&mut output);
        handler.handle(&reconstructed(bytes.clone(), false, time), &mut output);
        check(&mut output);
        let cut = bytes.len() / 2;
        handler.handle(&reconstructed(bytes[..cut].to_vec(), true, time), &mut output);
        check(&mut output);
        handler.tick(Duration::from_secs(time), &mut output);
        check(&mut output);
        let s = handler.status();
        assert!(s.open_images <= 2);
        assert!(s.open_octets <= 2 * 96 * 96 * 2);
    }
    while handler.pending() {
        handler.flush(&mut output);
        check(&mut output);
    }
});

// SPDX-License-Identifier: GPL-3.0-or-later

//! The DCS handler of the plugin (task 377): the file is still delivered as received with its
//! header metadata, and its messages are decoded into the hub. Synthetic files only.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::{Arc, Mutex};

use swr_core::Unit;
use swr_plugin::Output;
use swr_plugin_goes_hrit::dcs::testing::{Spec, dcp_block, file, missed_block};
use swr_plugin_goes_hrit::dcs_hub::{DcsHandler, DcsHub};
use swr_plugin_goes_hrit::lrit::{ProductHandler, ProductKind, ReconstructedFile};
use swr_plugin_goes_hrit::unhandled::UnhandledReport;

/// An LRIT file of type 130 (primary header only) around `data`.
fn lrit(data: &[u8]) -> Vec<u8> {
    let mut f = vec![0, 0, 16, 130];
    f.extend_from_slice(&16_u32.to_be_bytes());
    f.extend_from_slice(&((data.len() * 8) as u64).to_be_bytes());
    f.extend_from_slice(data);
    f
}

fn reconstructed(bytes: Vec<u8>) -> ReconstructedFile {
    ReconstructedFile {
        channel: 32,
        apid: 1025,
        file_counter: 1,
        bytes,
        decompressed: None,
        compressed: false,
        kind: ProductKind::Dcs,
        name: "pH-26318172815-A.lrit".to_owned(),
        complete: true,
        missing: Vec::new(),
        filled: Vec::new(),
        first_time: None,
        last_time: None,
    }
}

#[test]
fn the_file_is_delivered_as_before_and_its_messages_reach_the_hub() {
    let hub = Arc::new(DcsHub::new());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let s = Arc::clone(&seen);
    hub.set_sink(Arc::new(move |m, _| {
        s.lock().unwrap().push((m.address_hex(), m.text()));
    }));
    let report = Arc::new(UnhandledReport::default());
    let mut handler = DcsHandler::new(Arc::clone(&report), Arc::clone(&hub));
    assert_eq!(handler.kind(), ProductKind::Dcs);
    assert_eq!(handler.max_outputs(), 2);

    let data = file(
        "pH",
        &[
            dcp_block(1, &Spec::new(0xCE12_AB34, "temp 21.4")),
            missed_block(2, 0xAB, &Spec::new(0, "")),
            dcp_block(3, &Spec::new(0x0000_00FF, "level 3.2")),
        ],
    );
    let bytes = lrit(&data);
    let mut output = Output::with_capacity(2);
    assert_eq!(
        handler.handle(&reconstructed(bytes.clone()), &mut output),
        2
    );
    let units: Vec<_> = output.drain().collect();
    // The product is the whole file as received, of the type it always had.
    let Unit::File(product) = &units[0] else {
        panic!("{:?}", units[0])
    };
    assert_eq!(product.kind(), "unhandled-dcs");
    assert_eq!(product.content(), bytes.as_slice());
    assert_eq!(report.snapshot().unwrap().files, 1);

    assert_eq!(
        seen.lock().unwrap().as_slice(),
        [
            ("CE12AB34".to_owned(), "temp 21.4".to_owned()),
            ("000000FF".to_owned(), "level 3.2".to_owned())
        ]
    );
    let status = hub.status();
    assert_eq!((status.files, status.messages, status.missed), (1, 2, 1));
}

#[test]
fn a_file_of_the_old_format_is_still_delivered_and_counted_as_unparsed() {
    let hub = Arc::new(DcsHub::new());
    let report = Arc::new(UnhandledReport::default());
    let mut handler = DcsHandler::new(report, Arc::clone(&hub));
    let mut output = Output::with_capacity(2);
    assert_eq!(
        handler.handle(&reconstructed(lrit(&[7; 500])), &mut output),
        2
    );
    let status = hub.status();
    assert_eq!((status.files, status.unparsed, status.kept), (1, 1, 0));
    handler.reset();
}

#[test]
fn a_file_decoded_for_the_index_only_is_not_delivered_but_its_messages_reach_the_hub() {
    use swr_plugin_goes_hrit::Selection;
    use swr_plugin_goes_hrit::selection::StoredKind;

    let hub = Arc::new(DcsHub::new());
    let seen = Arc::new(Mutex::new(0_u32));
    let s = Arc::clone(&seen);
    hub.set_sink(Arc::new(move |_, _| *s.lock().unwrap() += 1));
    let report = Arc::new(UnhandledReport::default());
    let mut handler = DcsHandler::new(Arc::clone(&report), Arc::clone(&hub));
    handler.set_selection(Selection::IMAGES_ONLY.decoding([StoredKind::Dcs]));
    let data = file("pH", &[dcp_block(1, &Spec::new(0xCE12_AB34, "temp 21.4"))]);
    let mut output = Output::with_capacity(2);
    assert_eq!(handler.handle(&reconstructed(lrit(&data)), &mut output), 0);
    assert_eq!(output.drain().count(), 0);
    assert_eq!(*seen.lock().unwrap(), 1);
    assert_eq!(hub.status().messages, 1);
    // The raw file was not delivered, so it is not in the unhandled report.
    assert!(report.snapshot().is_none_or(|u| u.files == 0));

    // With the DCS files stored the file is delivered again.
    handler.set_selection(Selection::of([StoredKind::Dcs]).decoding([StoredKind::Dcs]));
    assert_eq!(handler.handle(&reconstructed(lrit(&data)), &mut output), 2);
}

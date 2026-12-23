// SPDX-License-Identifier: GPL-3.0-or-later

//! The DCS decoder on real files (task 377).
//!
//! No real DCS file is kept in Git (the files are the property of the stations and the data set of
//! the repository holds none). The test reads the files the owner's own reception stored, a
//! directory given by `SWR_DCS_DIR` (the `unhandled-dcs` folder of a data directory), and runs only
//! with `--ignored`:
//!
//! ```text
//! SWR_DCS_DIR=data/products/goes-19/2026/11/18/unhandled-dcs \
//!   cargo test -p swr-plugin-goes-hrit --test dcs_real -- --ignored --nocapture
//! ```

#![allow(clippy::unwrap_used, clippy::panic)]

use swr_decoder::lrit::LritHeaders;
use swr_plugin_goes_hrit::dcs::parse;

#[test]
#[ignore = "external-data: DCS files stored by a real reception (SWR_DCS_DIR)"]
fn ext_decoding_real_dcs_files() {
    let dir = std::env::var("SWR_DCS_DIR").expect("set SWR_DCS_DIR to a folder of .lrit DCS files");
    let (mut files, mut messages, mut crc_errors, mut other, mut file_crc_bad) = (0, 0, 0, 0, 0);
    let mut printable = 0_usize;
    let mut sample = None;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("lrit") {
            continue;
        }
        let bytes = std::fs::read(&path).unwrap();
        let headers = LritHeaders::parse(&bytes).unwrap();
        let file = parse(&bytes[headers.len()..]).unwrap_or_else(|e| panic!("{path:?}: {e:?}"));
        files += 1;
        messages += file.messages.len();
        crc_errors += file.stats.crc_errors;
        other += file.stats.unknown_blocks + file.stats.malformed_blocks;
        file_crc_bad += usize::from(!file.file_crc_ok || !file.header_crc_ok);
        for m in &file.messages {
            assert_eq!(m.address_hex().len(), 8);
            assert!(m.carrier_start_ms.is_some() && m.carrier_end_ms.is_some());
            assert!(m.signal_dbm > 0.0 && m.signal_dbm < 103.0);
            assert!(m.channel < 1024 && (1..=4).contains(&m.spacecraft), "{m:?}");
            printable += usize::from(m.text().chars().filter(|c| !c.is_control()).count() > 0);
            sample.get_or_insert_with(|| format!("{m:?}"));
        }
    }
    println!(
        "{files} files, {messages} messages ({printable} with text), {crc_errors} block CRC errors, \
         {other} other blocks, {file_crc_bad} files with a bad CRC"
    );
    println!("first message: {}", sample.unwrap_or_default());
    assert!(files > 0 && messages > 0);
    assert_eq!(
        crc_errors, 0,
        "a CRC error on a complete real file means a layout error"
    );
}

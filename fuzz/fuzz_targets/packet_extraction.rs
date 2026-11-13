// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the packet extractor and the packet header parser (`swr_decoder::packet`, task
//! 082): zones from the air are untrusted. The input is cut into zones on channels and with gap
//! markers the input chooses. Properties: no panic; every packet delivered passed its CRC (when
//! one is configured), is exactly as long as its header says and within the maximum; at most
//! `max_events` events per zone.
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-decoder/tests/packet.rs`, `hostile_zones_never_panic`).
//!
//! Run, from the repository root's `fuzz/` folder: `cargo +nightly fuzz run packet_extraction`

#![no_main]

use libfuzzer_sys::fuzz_target;
use swr_decoder::packet::{
    Crc16, ExtractorConfig, PacketEvent, PacketExtractor, PacketHeader, ZoneGap,
};

const MPDU: usize = 64;

fuzz_target!(|data: &[u8]| {
    let Some((&head, rest)) = data.split_first() else {
        return;
    };
    let crc = Crc16::new(0x1021, 0xFFFF);
    let checked = head & 1 == 0;
    let max_packet = 7 + usize::from(head) * 4;
    let Ok(mut x) = PacketExtractor::new(&ExtractorConfig {
        mpdu_octets: MPDU,
        no_header_pointer: 2047,
        packet_version: 0,
        packet_type: 0,
        idle_apid: Some(2047),
        max_packet_octets: max_packet,
        crc: checked.then(|| crc.clone()),
        max_channels: 2,
        max_streams: 4,
    }) else {
        return;
    };
    let max_events = x.max_events();
    for chunk in rest.chunks(MPDU + 1) {
        let Some((&control, zone)) = chunk.split_first() else {
            continue;
        };
        let gap = (control & 0x10 != 0).then(|| ZoneGap {
            missing: (control & 0x20 != 0).then_some(u64::from(control >> 6)),
        });
        let mut events = 0;
        x.push(control & 3, zone, gap, &mut |e| {
            events += 1;
            if let PacketEvent::Packet(p) = e {
                let h = PacketHeader::parse(p.bytes).unwrap();
                assert_eq!(h.total_octets(), p.bytes.len());
                assert!(p.bytes.len() <= max_packet);
                if checked {
                    let user = &p.bytes[6..];
                    let (d, c) = user.split_at(user.len() - 2);
                    assert_eq!(crc.compute(d).to_be_bytes(), c);
                }
            }
        });
        assert!(events <= max_events);
    }
});

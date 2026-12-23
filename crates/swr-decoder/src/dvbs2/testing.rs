// SPDX-License-Identifier: GPL-3.0-or-later

//! The transmitter side of the layers of this module, for tests: written directly from the
//! equations of EN 302 307-1, without the tables and arrangements the decoder derives from them.
//! Never part of the application.

#![allow(clippy::unwrap_used, clippy::missing_panics_doc)]

use super::baseband::HEADER_OCTETS;
use super::bch::Bch;
use super::table::{ROWS_OF_3, ROWS_OF_12};
use super::{CODED_BITS, FRAME_OCTETS, LDPC_DATA_BITS, crc8, scrambling_sequence};
use crate::mpegts::TS_PACKET_OCTETS;

/// Octets of packet data in a full frame.
pub const DATA_OCTETS: usize = FRAME_OCTETS - HEADER_OCTETS;

/// Adds a header to the packet data of a frame and pads it. `first_packet` is the offset of the
/// first packet that starts in `data`.
#[must_use]
pub fn baseband_frame(data: &[u8], first_packet: Option<usize>) -> Vec<u8> {
    let bits = |octets: usize| u16::try_from(octets * 8).unwrap().to_be_bytes();
    // One transport stream, constant coding, roll-off 0.20.
    let mut frame = vec![0b1111_0010, 0];
    frame.extend_from_slice(&bits(TS_PACKET_OCTETS));
    frame.extend_from_slice(&bits(data.len()));
    frame.push(0x47);
    frame.extend_from_slice(&first_packet.map_or([0xFF; 2], bits));
    frame.push(crc8(&frame));
    frame.extend_from_slice(data);
    frame.resize(FRAME_OCTETS, 0);
    frame
}

/// The base-band frames of a transport stream; the last is filled with null packets.
#[must_use]
pub fn baseband_frames(packets: &[Vec<u8>]) -> Vec<Vec<u8>> {
    let mut null = vec![0xFF_u8; TS_PACKET_OCTETS];
    null[..4].copy_from_slice(&[0x47, 0x1F, 0xFF, 0x10]);
    let octets = (packets.len() * TS_PACKET_OCTETS).next_multiple_of(DATA_OCTETS);
    let mut previous = 0;
    let mut stream = Vec::with_capacity(octets + TS_PACKET_OCTETS);
    let mut packets = packets.iter();
    while stream.len() < octets {
        let packet = packets.next().unwrap_or(&null);
        stream.push(previous);
        stream.extend_from_slice(&packet[1..]);
        previous = crc8(&packet[1..]);
    }
    stream
        .as_chunks::<DATA_OCTETS>()
        .0
        .iter()
        .enumerate()
        .map(|(i, data)| {
            let start = (i * DATA_OCTETS).next_multiple_of(TS_PACKET_OCTETS) - i * DATA_OCTETS;
            baseband_frame(data, Some(start))
        })
        .collect()
}

/// Codes a base-band frame of [`FRAME_OCTETS`] octets: scrambling, BCH, LDPC. One octet per bit.
#[must_use]
pub fn encode(frame: &[u8]) -> Vec<u8> {
    let mut octets: Vec<u8> = frame
        .iter()
        .zip(scrambling_sequence(FRAME_OCTETS))
        .map(|(o, s)| o ^ s)
        .collect();
    assert_eq!(octets.len(), FRAME_OCTETS);
    for word in Bch::new().parity(&octets) {
        octets.extend_from_slice(&word.to_be_bytes());
    }
    let mut bits: Vec<u8> = (0..LDPC_DATA_BITS)
        .map(|i| octets[i / 8] >> (7 - i % 8) & 1)
        .collect();
    let mut parity = parity_sums(&bits);
    // p_i = p_i + p_(i-1), clause 5.3.2.1.
    for i in 1..parity.len() {
        parity[i] ^= parity[i - 1];
    }
    bits.append(&mut parity);
    bits
}

/// The accumulators of clause 5.3.2.1 for the information bits of a frame.
fn parity_sums(data: &[u8]) -> Vec<u8> {
    let rows: Vec<&[u16]> = ROWS_OF_12
        .iter()
        .map(|r| &r[..])
        .chain(ROWS_OF_3.iter().map(|r| &r[..]))
        .collect();
    let checks = CODED_BITS - LDPC_DATA_BITS;
    let mut sums = vec![0; checks];
    for (m, &bit) in data.iter().enumerate() {
        for &x in rows[m / 360] {
            sums[(usize::from(x) + m % 360 * (checks / 360)) % checks] ^= bit;
        }
    }
    sums
}

/// Whether the bits (one octet each) satisfy every parity check of the LDPC code.
#[must_use]
pub fn satisfies_parity(bits: &[u8]) -> bool {
    let (data, parity) = bits.split_at(LDPC_DATA_BITS);
    let mut previous = 0;
    parity_sums(data).iter().zip(parity).all(|(sum, &p)| {
        let satisfied = sum ^ previous ^ p == 0;
        previous = p;
        satisfied
    })
}

/// The addresses of the code table, one row per group of 360 information bits.
#[must_use]
pub fn table_rows() -> Vec<Vec<u16>> {
    ROWS_OF_12
        .iter()
        .map(|r| r.to_vec())
        .chain(ROWS_OF_3.iter().map(|r| r.to_vec()))
        .collect()
}

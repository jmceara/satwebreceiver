// SPDX-License-Identifier: GPL-3.0-or-later

//! The sender's side of the service, **synthetic**, for the tests of this crate and of the
//! application (feature `test-support`): files to datagrams laid out as the received ones, and to the
//! samples of a carrier. It is the project's own reading of the protocol, not a reference.
//!
//! The functions panic on arguments that a datagram cannot hold: they are for tests.

#![allow(clippy::unwrap_used, clippy::missing_panics_doc)]

use swr_core::Cf32;
use swr_decoder::dvbs2::testing::{baseband_frames, encode};
use swr_decoder::mpegts::NULL_PID;
use swr_decoder::mpegts::testing::{datagram_section, ip_udp, multiplex, packet};
use swr_dsp::dvbs2::Header;
use swr_dsp::dvbs2::testing::{Channel, frame_symbols};

use crate::protocol::{DESTINATION, PID, PORT, SYMBOL_RATE};

/// An information datagram laid out as the received ones [HC-FZ-03].
#[must_use]
pub fn information(file: u32, name: &str, length: usize, parts_sent: u32) -> Vec<u8> {
    let path = format!("\\HRIT_in\\{name}");
    let mut d = vec![0; 84 + name.len() + 72 + path.len() + 1 + 14];
    d[1] = 3;
    let size = u16::try_from(d.len()).unwrap();
    d[2..4].copy_from_slice(&size.to_le_bytes());
    d[4..8].copy_from_slice(&file.to_le_bytes());
    d[56..60].copy_from_slice(&1411_u32.to_le_bytes());
    d[60..64].copy_from_slice(&1_594_028_309_u32.to_le_bytes());
    d[72..76].copy_from_slice(&parts_sent.to_le_bytes());
    d[84..84 + name.len()].copy_from_slice(name.as_bytes());
    let end = 84 + name.len();
    d[end + 56..end + 64].copy_from_slice(&(length as u64).to_le_bytes());
    d[end + 72..end + 72 + path.len()].copy_from_slice(path.as_bytes());
    d
}

/// A content datagram laid out as the received ones [HC-FZ-02].
#[must_use]
pub fn content(file: u32, part: u32, data: &[u8]) -> Vec<u8> {
    let mut d = vec![0; 16];
    d[1] = 1;
    d[2..4].copy_from_slice(&u16::try_from(16 + data.len()).unwrap().to_le_bytes());
    d[4..8].copy_from_slice(&file.to_le_bytes());
    d[8..12].copy_from_slice(&part.to_le_bytes());
    d.extend_from_slice(data);
    d
}

/// The content datagrams of a file: every part full (the last padded with zeros), then
/// `redundant` further parts.
#[must_use]
pub fn contents(file: u32, data: &[u8], redundant: usize) -> Vec<Vec<u8>> {
    let needed = data.len().div_ceil(1411);
    (0..needed + redundant)
        .map(|part| {
            let mut octets = vec![if part < needed { 0 } else { 0xA5 }; 1411];
            if let Some(tail) = data.get(part * 1411..) {
                let size = tail.len().min(1411);
                octets[..size].copy_from_slice(&tail[..size]);
            }
            content(file, u32::try_from(part).unwrap(), &octets)
        })
        .collect()
}

/// An uncompressed image segment laid out as the received ones [HC-FILE-05 to -07], whose sample at
/// column `x` and line `y` of the whole image is `sample(x, y)`.
#[must_use]
pub fn image_segment(
    number: u8,
    segments: u8,
    columns: u16,
    lines: u16,
    sample: impl Fn(u16, u16) -> u16,
) -> Vec<u8> {
    let first = u16::from(number - 1) * lines;
    let mut records = vec![1, 0, 9, 16];
    records.extend_from_slice(&columns.to_be_bytes());
    records.extend_from_slice(&lines.to_be_bytes());
    records.extend_from_slice(&[0, 2, 0, 51]);
    records.extend_from_slice(format!("{:32}", "GEOS(140.70)").as_bytes());
    // The scaling of the 4 km images, for the number of columns.
    let scaling = i32::try_from(10_233_137 * i64::from(columns) / 2750).unwrap();
    for value in [scaling, scaling] {
        records.extend_from_slice(&value.to_be_bytes());
    }
    for value in [columns / 2, columns / 2] {
        records.extend_from_slice(&i32::from(value).to_be_bytes());
    }
    records.extend_from_slice(&[128, 0, 7, number, segments]);
    records.extend_from_slice(&(first + 1).to_be_bytes());
    let function = b"$HALFTONE:=16\r_NAME:=INFRARED\r_UNIT:=KELVIN\r0:=330.00\r1023:=130.00\r";
    records.push(3);
    records.extend_from_slice(&u16::try_from(3 + function.len()).unwrap().to_be_bytes());
    records.extend_from_slice(function);
    let mut file = vec![0, 0, 16, 0];
    file.extend_from_slice(&u32::try_from(16 + records.len()).unwrap().to_be_bytes());
    let bits = u64::from(columns) * u64::from(lines) * 16;
    file.extend_from_slice(&bits.to_be_bytes());
    file.extend_from_slice(&records);
    for y in first..first + lines {
        for x in 0..columns {
            file.extend_from_slice(&sample(x, y).to_be_bytes());
        }
    }
    file
}

/// The samples of a carrier that sends `files` one after the other, at `rate` samples per second:
/// datagrams, sections, transport stream, frames, inverted spectrum, 100 kHz off, Es/N0 8 dB. Null
/// packets come first, for the receiver to settle.
#[must_use]
pub fn transmission(files: &[(String, Vec<u8>)], rate: f64) -> Vec<Cf32> {
    let mut sections = Vec::new();
    for (file, (name, data)) in (1..).zip(files) {
        let contents = contents(file, data, 1);
        let parts = u32::try_from(contents.len()).unwrap();
        let first = information(file, name, data.len(), parts);
        for datagram in std::iter::once(first).chain(contents) {
            sections.push(datagram_section(&ip_udp(DESTINATION, PORT, &datagram, 0)));
        }
    }
    let null = packet(NULL_PID, false, 0, &[0xFF; 184]);
    let mut packets = vec![null.clone(); 18 * 26];
    multiplex(PID, &sections, &mut packets);
    packets.extend(vec![null; 2 * 26]);

    let header = Header {
        modcod: 5,
        short_frames: false,
        pilots: true,
    };
    let symbols: Vec<_> = baseband_frames(&packets)
        .iter()
        .flat_map(|f| frame_symbols(header, &encode(f)))
        .collect();
    Channel {
        samples_per_symbol: rate / SYMBOL_RATE,
        es_n0_db: Some(8.0),
        offset: 100_000.0 / SYMBOL_RATE,
        inverted: true,
        ..Channel::default()
    }
    .samples(&symbols)
}

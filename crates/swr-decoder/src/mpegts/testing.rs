// SPDX-License-Identifier: GPL-3.0-or-later

//! A multiplexer for tests: UDP datagrams to sections to transport stream packets, written from
//! ISO/IEC 13818-1 and EN 301 192 clause 7. Never part of the application.

#![allow(clippy::unwrap_used, clippy::missing_panics_doc)]

use std::net::Ipv4Addr;

use super::{STUFFING, TS_PACKET_OCTETS, TS_SYNC, crc32_mpeg2};

/// An IPv4 datagram with UDP; `options` octets of header options follow the fixed header.
#[must_use]
pub fn ip_udp(destination: Ipv4Addr, port: u16, payload: &[u8], options: usize) -> Vec<u8> {
    let header = 20 + options;
    let mut ip = vec![0_u8; header];
    ip[0] = 0x40 | u8::try_from(header / 4).unwrap();
    let total = u16::try_from(header + 8 + payload.len()).unwrap();
    ip[2..4].copy_from_slice(&total.to_be_bytes());
    ip[8] = 16;
    ip[9] = 17;
    ip[12..16].copy_from_slice(&[10, 0, 0, 1]);
    ip[16..20].copy_from_slice(&destination.octets());
    set_checksum(&mut ip);
    ip.extend_from_slice(&[0x10, 0]);
    ip.extend_from_slice(&port.to_be_bytes());
    let length = u16::try_from(8 + payload.len()).unwrap();
    ip.extend_from_slice(&length.to_be_bytes());
    ip.extend_from_slice(&[0, 0]);
    ip.extend_from_slice(payload);
    ip
}

/// Writes the header checksum of an IPv4 datagram.
pub fn set_checksum(ip: &mut [u8]) {
    let header = usize::from(ip[0] & 0x0F) * 4;
    ip[10..12].copy_from_slice(&[0, 0]);
    let mut sum: u32 = ip[..header]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&w| u32::from(u16::from_be_bytes(w)))
        .sum();
    while sum > 0xFFFF {
        sum = (sum & 0xFFFF) + (sum >> 16);
    }
    let checksum = !u16::try_from(sum).unwrap();
    ip[10..12].copy_from_slice(&checksum.to_be_bytes());
}

/// A datagram section around an IP datagram.
#[must_use]
pub fn datagram_section(ip: &[u8]) -> Vec<u8> {
    let mut section = vec![0x3E, 0, 0, 1, 0, 0xC1, 0, 0, 0, 0x5E, 0, 1];
    section.extend_from_slice(ip);
    let length = u16::try_from(section.len() + 4 - 3).unwrap().to_be_bytes();
    section[1] = 0xB0 | length[0];
    section[2] = length[1];
    let crc = crc32_mpeg2(&section);
    section.extend_from_slice(&crc.to_be_bytes());
    section
}

/// One packet, its payload filled up with stuffing octets.
#[must_use]
pub fn packet(pid: u16, unit_start: bool, continuity: usize, payload: &[u8]) -> Vec<u8> {
    let [high, low] = pid.to_be_bytes();
    let start = if unit_start { 0x40 } else { 0 };
    let continuity = u8::try_from(continuity % 16).unwrap();
    let mut packet = vec![TS_SYNC, high | start, low, 0x10 | continuity];
    packet.extend_from_slice(payload);
    packet.resize(TS_PACKET_OCTETS, STUFFING);
    packet
}

/// Packs sections one right after the other and appends the packets; the continuity counter goes
/// on from the number of packets already there.
pub fn multiplex(pid: u16, sections: &[Vec<u8>], packets: &mut Vec<Vec<u8>>) {
    let stream = sections.concat();
    let mut starts = Vec::with_capacity(sections.len());
    let mut at = 0;
    for section in sections {
        starts.push(at);
        at += section.len();
    }
    let mut at = 0;
    while at < stream.len() {
        // The first section that starts from here on.
        let next = starts.iter().copied().find(|&s| s >= at);
        if let Some(start) = next.filter(|&s| s < at + 183) {
            let size = (stream.len() - at).min(183);
            let mut payload = vec![u8::try_from(start - at).unwrap()];
            payload.extend_from_slice(&stream[at..at + size]);
            packets.push(packet(pid, true, packets.len(), &payload));
            at += size;
            continue;
        }
        // A section that starts in the last octet would need a pointer: end before it, and fill
        // the packet with an adaptation field of one octet.
        let end = next.unwrap_or(stream.len()).min(at + 184);
        let mut one = packet(pid, false, packets.len(), &stream[at..end]);
        if next == Some(end) && end - at == 183 {
            one[3] |= 0x20;
            one.insert(4, 0);
            one.truncate(TS_PACKET_OCTETS);
        }
        packets.push(one);
        at = end;
    }
}

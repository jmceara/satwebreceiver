// SPDX-License-Identifier: GPL-3.0-or-later

//! Protocol parameters of the broadcast, from the rows of `docs/protocols/himawaricast.md`.

use std::net::Ipv4Addr;

/// Channel symbols per second [HC-CAR-04].
pub const SYMBOL_RATE: f64 = 2_586_148.0;
/// Roll-off of the pulse [HC-CAR-03].
pub const ROLL_OFF: f64 = 0.20;
/// Symbols of a frame, with normal frames and pilots [HC-CAR-05, HC-CAR-06, HC-PL-01].
pub const FRAME_SYMBOLS: usize = 33_282;
/// PID of the service in the transport stream [HC-TS-01].
pub const PID: u16 = 1001;
/// Address of the datagrams [HC-TS-03].
pub const DESTINATION: Ipv4Addr = Ipv4Addr::new(239, 0, 0, 1);
/// UDP port of the datagrams [HC-TS-03].
pub const PORT: u16 = 8001;
/// Octets of file data in one content datagram [HC-FZ-02].
pub const PART_OCTETS: usize = 1411;
/// Octets of a content datagram before its file data [HC-FZ-02].
pub const CONTENT_HEADER_OCTETS: usize = 16;
/// Offset of the file name in an information datagram [HC-FZ-03].
pub const NAME_OFFSET: usize = 84;
/// Offsets counted from the zero that ends the file name [HC-FZ-03]: file length, path.
pub const LENGTH_AFTER_NAME: usize = 56;
/// See [`LENGTH_AFTER_NAME`].
pub const PATH_AFTER_NAME: usize = 72;
/// Largest file accepted, octets [HC-FZ-07]: the largest segment announced by JMA is 7.5 MB (75 MB
/// for the ten segments of the 1 km band), kept with a factor of two.
pub const MAX_FILE_OCTETS: usize = 16 << 20;
/// Largest decompressed file, octets: a segment of the 1 km band is 11 000 × 1 100 samples of 16
/// bits (24.2 MB) [HC-FILE-02, HC-FILE-05].
pub const MAX_DECOMPRESSED_OCTETS: usize = 32 << 20;
/// Content datagrams per second at the net rate of the carrier, 3 Mbit/s [HC-CAR-07], rounded up.
pub const DATAGRAMS_PER_SECOND: u64 = 263;
/// Start of the name of an image segment, a full disk; the band code follows it [HC-FILE-02].
pub const FULL_DISK: &str = "IMG_DK01";
/// The band codes of the names [HC-FILE-02], as JMA writes them.
pub const BANDS: [&str; 15] = [
    "VIS", "IR1", "IR2", "IR3", "IR4", "B04", "B05", "B06", "B07", "B09", "B10", "B11", "B12",
    "B14", "B16",
];
/// Header type of the segment record [HC-FILE-06].
pub const SEGMENT_RECORD: u8 = 128;
/// Most segments accepted in an image (every one received has 10 [HC-FILE-06]).
pub const MAX_SEGMENTS: u16 = 40;
/// Bits a count of a 16-bit sample uses [HC-FILE-07].
pub const COUNT_BITS: u8 = 10;
/// The satellite of the images: the operational Himawari since 2022-12-13. No header of a file
/// names the satellite.
pub const SATELLITE: &str = "HIMAWARI-9";

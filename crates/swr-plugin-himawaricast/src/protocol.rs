// SPDX-License-Identifier: GPL-3.0-or-later

//! Protocol parameters of the broadcast, from the rows of `docs/protocols/himawaricast.md`.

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

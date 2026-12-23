// SPDX-License-Identifier: GPL-3.0-or-later

//! The reference sets of `tests/data/himawaricast` (task 368).

#![allow(dead_code, clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

/// A file of a reference set.
pub fn set_file(set: &str, path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/data/himawaricast")
        .join(set)
        .join(path)
}

/// The datagrams of a file of the received set, one after the other.
pub fn datagrams(name: &str) -> Vec<Vec<u8>> {
    let data =
        std::fs::read(set_file("himawaricast-fazzt-2020-07-06", "input").join(name)).unwrap();
    let mut rest = &data[..];
    let mut found = Vec::new();
    while !rest.is_empty() {
        let length = usize::from(u16::from_le_bytes([rest[2], rest[3]]));
        let (one, tail) = rest.split_at(length);
        found.push(one.to_vec());
        rest = tail;
    }
    found
}

/// The three received files: name and octets, still compressed.
pub fn received_segments() -> Vec<(String, Vec<u8>)> {
    let folder = set_file("himawaricast-hrit-segments-2020-09-20", "input");
    let mut files: Vec<_> = std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            (name, std::fs::read(p).unwrap())
        })
        .collect();
    files.sort();
    files
}

/// The SHA-256 the manifest of `set` expects of `output/<name>`, read as text (one field).
pub fn expected_sha256(set: &str, name: &str) -> String {
    let manifest = std::fs::read_to_string(set_file(set, "manifest.json")).unwrap();
    let after = manifest
        .split(&format!("\"output/{name}\""))
        .nth(1)
        .unwrap();
    let value = after.split("\"sha256\": \"").nth(1).unwrap();
    value[..64].to_owned()
}

/// SHA-256 in lowercase hexadecimal.
pub fn sha256(data: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(data)
        .iter()
        .fold(String::new(), |mut text, octet| {
            let _ = write!(text, "{octet:02x}");
            text
        })
}

/// An information datagram laid out as the received ones [HC-FZ-03].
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

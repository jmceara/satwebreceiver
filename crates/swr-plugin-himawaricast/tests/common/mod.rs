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

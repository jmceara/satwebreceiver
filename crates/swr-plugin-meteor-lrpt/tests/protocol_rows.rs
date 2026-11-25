// SPDX-License-Identifier: GPL-3.0-or-later

//! Every protocol constant and type of `src/protocol.rs` cites a row of
//! `docs/protocols/meteor-lrpt.md` that exists (task 289: parameters come from the document,
//! never from memory).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::PathBuf;

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Row identifiers cited as `[LRPT-…]` in a line.
fn cited(line: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find("[LRPT-") {
        let Some(end) = rest[start..].find(']') else {
            break;
        };
        ids.push(rest[start + 1..start + end].to_owned());
        rest = &rest[start + end..];
    }
    ids
}

#[test]
fn every_protocol_item_cites_an_existing_row() {
    let document =
        std::fs::read_to_string(crate_dir().join("../../docs/protocols/meteor-lrpt.md")).unwrap();
    let source = std::fs::read_to_string(crate_dir().join("src/protocol.rs")).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let mut checked = 0;
    for (index, line) in lines.iter().enumerate() {
        let top_level = ["pub const ", "pub enum ", "pub struct "]
            .iter()
            .any(|p| line.starts_with(p));
        if !top_level {
            continue;
        }
        let mut ids = Vec::new();
        for above in lines[..index].iter().rev() {
            let above = above.trim_start();
            if above.starts_with("///") {
                ids.extend(cited(above));
            } else if !above.starts_with("#[") {
                break;
            }
        }
        assert!(!ids.is_empty(), "no row cited for `{line}`");
        for id in ids {
            assert!(
                document.contains(&format!("| {id} |")),
                "`{line}` cites {id}, which is not a row of meteor-lrpt.md"
            );
        }
        checked += 1;
    }
    assert!(checked >= 20, "only {checked} items checked");
}

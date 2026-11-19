// SPDX-License-Identifier: GPL-3.0-or-later

//! Every protocol constant of the parameter set cites its row of `docs/protocols/goes-hrit.md` (and
//! those of `src/lrit.rs`, `src/decompression.rs` and `src/emwin.rs` their rows of `lrit.md` and
//! `emwin.md`),
//! and no protocol value is written outside it (task 078 acceptance criteria).

#![allow(clippy::unwrap_used, clippy::panic)]

use std::path::{Path, PathBuf};

fn crate_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn protocol_document() -> String {
    std::fs::read_to_string(crate_dir().join("../../docs/protocols/goes-hrit.md")).unwrap()
}

/// Row identifiers cited as `[ID]` in a doc comment.
fn cited(line: &str) -> Vec<String> {
    let mut ids = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find('[') {
        let Some(end) = rest[start..].find(']') else {
            break;
        };
        let id = &rest[start + 1..start + end];
        if !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '-')
        {
            ids.push(id.to_owned());
        }
        rest = &rest[start + end..];
    }
    ids
}

#[test]
fn every_protocol_constant_cites_an_existing_row() {
    let document = protocol_document();
    let source = std::fs::read_to_string(crate_dir().join("src/protocol.rs")).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let mut checked = 0;
    for (index, line) in lines.iter().enumerate() {
        // Top-level items; the associated `HritSignal::GOES_R` is built from the cited ones.
        let item = *line;
        if !(item.starts_with("pub const ") || item.starts_with("pub enum ")) {
            continue;
        }
        // The doc comment directly above the item.
        let mut ids = Vec::new();
        for above in lines[..index].iter().rev() {
            let above = above.trim_start();
            if above.starts_with("///") {
                ids.extend(cited(above));
            } else if !above.starts_with("#[") {
                break;
            }
        }
        assert!(!ids.is_empty(), "`{item}` cites no row");
        for id in ids {
            assert!(
                document.contains(&format!("| {id} |")),
                "`{item}` cites {id}, which is not a row of goes-hrit.md"
            );
        }
        checked += 1;
    }
    assert!(checked >= 8, "{checked} items checked");
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

#[test]
fn no_protocol_value_is_written_outside_the_parameter_set() {
    // The literal values of the parameter set (symbol rate, working rate, tolerance, marker, code
    // polynomials, randomizer, Reed-Solomon field and basis, frame lengths) appear only in
    // src/protocol.rs.
    let mut files = Vec::new();
    rust_files(&crate_dir().join("src"), &mut files);
    for file in files {
        if file.ends_with("protocol.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        for value in [
            "927", "1_854", "1854", "0.002", "1ACF", "1acf", "0x5B", "0x79", "0x187", "0x1A9",
            "0x1a9", "117", "1020", "1_020", "892",
        ] {
            assert!(
                !text.contains(value),
                "{} writes the protocol value {value}",
                file.display()
            );
        }
    }
}

#[test]
fn every_lrit_constant_cites_an_existing_row() {
    let document =
        std::fs::read_to_string(crate_dir().join("../../docs/protocols/lrit.md")).unwrap();
    let source = std::fs::read_to_string(crate_dir().join("src/lrit.rs")).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let mut checked = 0;
    for (index, line) in lines.iter().enumerate() {
        if !line.starts_with("pub const ") {
            continue;
        }
        let mut ids = Vec::new();
        for above in lines[..index].iter().rev() {
            let above = above.trim_start();
            if above.starts_with("///") {
                ids.extend(cited(above));
            } else {
                break;
            }
        }
        if line.contains("FILL_OCTET") {
            // The fill value is the project's recovery rule (docs/modules/swr-plugin-goes-hrit.md).
            continue;
        }
        assert!(!ids.is_empty(), "`{line}` cites no row");
        for id in ids {
            assert!(
                document.contains(&format!("| {id} |")),
                "`{line}` cites {id}, which is not a row of lrit.md"
            );
        }
        checked += 1;
    }
    assert!(checked >= 10, "{checked} items checked");
}

#[test]
fn every_emwin_constant_cites_an_existing_row() {
    let document =
        std::fs::read_to_string(crate_dir().join("../../docs/protocols/emwin.md")).unwrap();
    let source = std::fs::read_to_string(crate_dir().join("src/emwin.rs")).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let mut checked = 0;
    for (index, line) in lines.iter().enumerate() {
        // The unit type prefix is the project's naming, not a protocol value.
        if !line.starts_with("pub const ") || line.contains("PRODUCT_PREFIX") {
            continue;
        }
        let mut ids = Vec::new();
        for above in lines[..index].iter().rev() {
            let above = above.trim_start();
            if above.starts_with("///") {
                ids.extend(cited(above));
            } else {
                break;
            }
        }
        assert!(!ids.is_empty(), "`{line}` cites no row");
        for id in ids {
            assert!(
                document.contains(&format!("| {id} |")),
                "`{line}` cites {id}, which is not a row of emwin.md"
            );
        }
        checked += 1;
    }
    assert!(checked >= 15, "{checked} items checked");
}

#[test]
fn every_text_constant_cites_an_existing_row() {
    let document =
        std::fs::read_to_string(crate_dir().join("../../docs/protocols/lrit.md")).unwrap();
    let source = std::fs::read_to_string(crate_dir().join("src/text.rs")).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let mut checked = 0;
    for (index, line) in lines.iter().enumerate() {
        // Unit types, extensions and record limits are the project's naming and bounds, not
        // protocol values.
        if !line.starts_with("pub const ")
            || ["PRODUCT_PREFIX", "RENDITION_KIND", "EXTENSION_", "MAX_"]
                .iter()
                .any(|name| line.contains(name))
        {
            continue;
        }
        let mut ids = Vec::new();
        for above in lines[..index].iter().rev() {
            let above = above.trim_start();
            if above.starts_with("///") {
                ids.extend(cited(above));
            } else {
                break;
            }
        }
        assert!(!ids.is_empty(), "`{line}` cites no row");
        for id in ids {
            assert!(
                document.contains(&format!("| {id} |")),
                "`{line}` cites {id}, which is not a row of lrit.md"
            );
        }
        checked += 1;
    }
    assert!(checked >= 5, "{checked} items checked");
}

#[test]
fn every_decompression_constant_cites_an_existing_row() {
    let document =
        std::fs::read_to_string(crate_dir().join("../../docs/protocols/lrit.md")).unwrap();
    let source = std::fs::read_to_string(crate_dir().join("src/decompression.rs")).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let mut checked = 0;
    for (index, line) in lines.iter().enumerate() {
        if !line.starts_with("pub const ") {
            continue;
        }
        let mut ids = Vec::new();
        for above in lines[..index].iter().rev() {
            let above = above.trim_start();
            if above.starts_with("///") {
                ids.extend(cited(above));
            } else {
                break;
            }
        }
        assert!(!ids.is_empty(), "`{line}` cites no row");
        for id in ids {
            assert!(
                document.contains(&format!("| {id} |")),
                "`{line}` cites {id}, which is not a row of lrit.md"
            );
        }
        checked += 1;
    }
    assert_eq!(checked, 6);
}

#[test]
fn every_image_constant_cites_an_existing_row() {
    let document =
        std::fs::read_to_string(crate_dir().join("../../docs/protocols/lrit.md")).unwrap();
    let source = std::fs::read_to_string(crate_dir().join("src/image.rs")).unwrap();
    let lines: Vec<&str> = source.lines().collect();
    let mut checked = 0;
    for (index, line) in lines.iter().enumerate() {
        // Unit types, the fill value and record limits are the project's naming and rules, not
        // protocol values.
        if !line.starts_with("pub const ")
            || [
                "PRODUCT_ABI",
                "PRODUCT_NWS_IMAGE",
                "PRODUCT_OTHER",
                "ORIGINAL_KIND",
                "FILL_VALUE",
                "MAX_RANGES",
                "MAX_DISCARD_NOTES",
            ]
            .iter()
            .any(|name| line.contains(name))
        {
            continue;
        }
        let mut ids = Vec::new();
        for above in lines[..index].iter().rev() {
            let above = above.trim_start();
            if above.starts_with("///") {
                ids.extend(cited(above));
            } else {
                break;
            }
        }
        assert!(!ids.is_empty(), "`{line}` cites no row");
        for id in ids {
            assert!(
                document.contains(&format!("| {id} |")),
                "`{line}` cites {id}, which is not a row of lrit.md"
            );
        }
        checked += 1;
    }
    assert!(checked >= 12, "{checked} items checked");
}

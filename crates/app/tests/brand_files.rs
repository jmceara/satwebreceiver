// SPDX-License-Identifier: GPL-3.0-or-later

//! The pictures served by the interface are copies of those in `branding/` ("Current use" in
//! `branding/README.md`): one replaced alone would leave the program with two marks.

use std::fs;
use std::path::Path;

const COPIES: [(&str, &str); 5] = [
    ("icon.svg", "svg/icon-small.svg"),
    ("icon-192.png", "web/icon-192.png"),
    ("icon-512.png", "web/icon-512.png"),
    ("icon-maskable-512.png", "web/icon-maskable-512.png"),
    ("apple-touch-icon-180.png", "web/apple-touch-icon.png"),
];

#[test]
fn the_icons_of_the_interface_are_those_of_the_brand() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    for (used, source) in COPIES {
        let copy = fs::read(root.join("frontend/public/icons").join(used)).expect(used);
        let original = fs::read(root.join("branding").join(source)).expect(source);
        assert!(copy == original, "{used} differs from branding/{source}");
    }
}

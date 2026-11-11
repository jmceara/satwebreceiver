// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the configuration document: parse and validate a candidate text
//! (`swr_config::Validator::dry_run_text`). Any input must be accepted or rejected without a
//! panic, with a bounded number of issues, and a text without errors must give a typed document
//! that passes the same gate again.
//!
//! Seed corpus: the samples of `tests/data/config/` (valid, historical and `invalid/`), passed as
//! extra corpus directories; the working corpus of `fuzz/corpus/` is not committed.
//!
//! Run, from the repository root's `fuzz/` folder:
//! `cargo +nightly fuzz run config_document corpus/config_document ../tests/data/config ../tests/data/config/invalid`

#![no_main]

use libfuzzer_sys::fuzz_target;
use swr_config::{MAX_ISSUES, Validator};

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let validator = Validator::default();
    let report = validator.dry_run_text(text);
    assert!(report.issues().len() <= MAX_ISSUES);
    if !report.has_errors() {
        if let Ok(document) = serde_json::from_str::<serde_json::Value>(
            text.strip_prefix('\u{feff}').unwrap_or(text),
        ) {
            let valid = validator.validate(&document).expect("no error was reported");
            assert!(validator.validate_settings(&valid.settings).is_ok());
        }
    }
});

// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of the backup archive reader and of its manifest (task 030): any input must be
//! refused or read without a panic, writing only into the staging directory, and the manifest
//! parser must accept or refuse any text.
//!
//! Seed corpus: the archives of `tests/data/backup/` (valid and malicious).
//!
//! Run, from the repository root's `fuzz/` folder:
//! `cargo +nightly fuzz run backup_archive corpus/backup_archive ../tests/data/backup`

#![no_main]

use std::sync::OnceLock;

use libfuzzer_sys::fuzz_target;
use swr_storage::backup::archive::{Limits, read_from};
use swr_storage::backup::manifest::Manifest;

fn staging() -> &'static std::path::Path {
    static DIR: OnceLock<std::path::PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::env::temp_dir().join(format!("swr-fuzz-backup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("staging directory");
        dir
    })
}

fuzz_target!(|data: &[u8]| {
    let limits = Limits {
        max_archive_bytes: 1 << 20,
        max_total_bytes: 4 << 20,
        ..Limits::default()
    };
    let dir = staging();
    for name in ["configuration.json", "database.jsonl"] {
        let _ = std::fs::remove_file(dir.join(name));
    }
    if let Ok(extracted) = read_from(data, data.len() as u64, &limits, dir) {
        let _ = Manifest::parse(&extracted.manifest);
    }
    let _ = Manifest::parse(data);
});

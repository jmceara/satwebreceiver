// SPDX-License-Identifier: GPL-3.0-or-later

//! The directories of the data tree are created `0750` whatever the umask (task 385). One test in
//! its own process: the umask belongs to the process.

#![cfg(target_os = "linux")]
#![allow(unsafe_code, reason = "the umask is set with one libc call")]
#![allow(clippy::unwrap_used)]

use std::fs;
use std::os::unix::fs::PermissionsExt;

use swr_core::permissions::create_data_dirs;

fn mode(path: &std::path::Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_fresh_data_tree_is_0750_whatever_the_umask() {
    for umask in [0o000, 0o022, 0o002] {
        // SAFETY: `umask` takes a scalar and cannot fail; this test is the only one in the process.
        let previous = unsafe { libc::umask(umask) };
        let root = tempfile::tempdir().unwrap();
        let products = root.path().join("data/products/sub/deeper");
        create_data_dirs(&products).unwrap();
        // SAFETY: as above.
        unsafe { libc::umask(previous) };
        for part in [
            "data",
            "data/products",
            "data/products/sub",
            "data/products/sub/deeper",
        ] {
            assert_eq!(
                mode(&root.path().join(part)),
                0o750,
                "{part} under umask {umask:o}"
            );
        }
        // An existing directory is left as it is (the audit warns; the owner runs `chmod`).
        let existing = root.path().join("old");
        fs::create_dir(&existing).unwrap();
        fs::set_permissions(&existing, fs::Permissions::from_mode(0o775)).unwrap();
        create_data_dirs(&existing).unwrap();
        assert_eq!(mode(&existing), 0o775);
    }
}

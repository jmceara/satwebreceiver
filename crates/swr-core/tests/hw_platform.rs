// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): platform detection on the board the test runs on.
//!
//! Run on the board itself:
//!
//! ```text
//! SWR_HW_EXPECTED_PROFILE=raspberry_pi_4 cargo test -p swr-core --test hw_platform -- --ignored hw_ --nocapture
//! ```
//!
//! `SWR_HW_EXPECTED_PROFILE` is the profile the board must get (`raspberry_pi_3`,
//! `raspberry_pi_4`, `raspberry_pi_5`, `linux_computer`, `windows_computer`). The test prints the
//! description and a capture of the sources in the format of `tests/data/platform/`; when
//! `SWR_HW_CAPTURE` names a file, the capture is also written there, to be committed as a recorded
//! sample. `SWR_HW_DATA_DIR` names the data directory whose storage is classified (default: the
//! current directory). The result is recorded in the Execution log of the task and in `docs/hardware/`.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

mod common;

use swr_core::{Board, OsFamily, Platform, ProfileId, ProfileOverrides, StorageClass};

#[test]
#[ignore = "hardware: raspberry pi or target computer"]
fn hw_detects_the_board_and_selects_its_profile() {
    let expected = std::env::var("SWR_HW_EXPECTED_PROFILE")
        .expect("set SWR_HW_EXPECTED_PROFILE to the profile this machine must get");
    let expected = ProfileId::ALL
        .into_iter()
        .find(|id| id.name() == expected)
        .unwrap_or_else(|| panic!("unknown profile {expected}"));
    // The storage class is the one of the data directory: a checkout on a memory file system
    // (`/tmp` is `tmpfs` on Raspberry Pi OS) has none, so the directory can be named apart.
    let data_dir = std::env::var_os("SWR_HW_DATA_DIR").map_or_else(
        || std::env::current_dir().unwrap(),
        std::path::PathBuf::from,
    );
    let platform = Platform::detect(&data_dir, &ProfileOverrides::new());
    let description = platform.description();
    println!("{description:#?}");
    println!(
        "profile {} ({}), fallback {}",
        platform.profile().id().name(),
        platform.profile().reason().name(),
        platform.profile().is_fallback()
    );
    let capture = common::capture(&data_dir);
    println!("{capture}");
    if let Some(path) = std::env::var_os("SWR_HW_CAPTURE") {
        std::fs::write(path, &capture).unwrap();
    }

    assert_eq!(platform.profile().id(), expected);
    assert!(!platform.profile().is_fallback());
    assert!(description.logical_cores().is_some_and(|n| n > 0));
    assert!(description.physical_cores().is_some_and(|n| n > 0));
    assert!(description.total_memory_bytes().is_some_and(|n| n > 0));
    if matches!(
        description.board(),
        Board::RaspberryPi3 | Board::RaspberryPi4 | Board::RaspberryPi5
    ) {
        assert!(
            description.simd().neon,
            "every supported Raspberry Pi has NEON"
        );
        assert_eq!(description.logical_cores(), Some(4));
        assert_ne!(
            description.storage(),
            StorageClass::Unknown,
            "the data directory {} is not on a block device; set SWR_HW_DATA_DIR to a directory \
             on the board storage",
            data_dir.display()
        );
    }
    // On Linux the capture holds every source, so it reads back into the same description (on
    // other systems the values come from operating system calls, which a capture does not hold).
    if description.family() != OsFamily::Linux {
        return;
    }
    let recorded = common::Recorded::parse(&capture);
    let replayed = recorded.describe();
    assert_eq!(replayed.board(), description.board());
    assert_eq!(replayed.logical_cores(), description.logical_cores());
    assert_eq!(replayed.storage(), description.storage());
}

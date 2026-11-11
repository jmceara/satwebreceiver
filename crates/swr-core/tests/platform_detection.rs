// SPDX-License-Identifier: GPL-3.0-or-later

//! Platform detection and profile selection on recorded samples of each target
//! (`tests/data/platform/`), with the SIMD probe given by the sample.

#![allow(clippy::unwrap_used)]

mod common;

use common::Recorded;
use swr_core::{
    Board, OsFamily, Parameter, PerformanceProfile, Platform, PlatformDescription, PlatformInfo,
    ProfileId, ProfileOverrides, SelectionReason, StorageClass,
};

struct Expected {
    sample: &'static str,
    board: Board,
    logical: Option<usize>,
    physical: Option<usize>,
    memory: Option<u64>,
    simd: &'static [&'static str],
    storage: StorageClass,
    profile: ProfileId,
    reason: SelectionReason,
}

const EXPECTED: &[Expected] = &[
    Expected {
        sample: "raspberry-pi-3-model-b",
        board: Board::RaspberryPi3,
        logical: Some(4),
        physical: Some(4),
        memory: Some(922_260 * 1024),
        simd: &["neon"],
        storage: StorageClass::SdCard,
        profile: ProfileId::RaspberryPi3,
        reason: SelectionReason::Board,
    },
    Expected {
        sample: "raspberry-pi-3-model-b-plus",
        board: Board::RaspberryPi3,
        logical: Some(4),
        physical: Some(4),
        memory: Some(926_640 * 1024),
        simd: &["neon"],
        storage: StorageClass::SdCard,
        profile: ProfileId::RaspberryPi3,
        reason: SelectionReason::Board,
    },
    Expected {
        sample: "raspberry-pi-4-model-b",
        board: Board::RaspberryPi4,
        logical: Some(4),
        physical: Some(4),
        memory: Some(1_888_908 * 1024),
        simd: &["neon"],
        storage: StorageClass::SdCard,
        profile: ProfileId::RaspberryPi4,
        reason: SelectionReason::Board,
    },
    Expected {
        sample: "raspberry-pi-4-usb-ssd",
        board: Board::RaspberryPi4,
        logical: Some(4),
        physical: Some(4),
        memory: Some(3_884_512 * 1024),
        simd: &["neon"],
        storage: StorageClass::Usb,
        profile: ProfileId::RaspberryPi4,
        reason: SelectionReason::Board,
    },
    Expected {
        sample: "raspberry-pi-5-model-b",
        board: Board::RaspberryPi5,
        logical: Some(4),
        physical: Some(4),
        memory: Some(8_245_728 * 1024),
        simd: &["neon"],
        storage: StorageClass::Ssd,
        profile: ProfileId::RaspberryPi5,
        reason: SelectionReason::Board,
    },
    Expected {
        sample: "unknown-arm64-board",
        board: Board::Other,
        logical: Some(6),
        physical: Some(6),
        memory: Some(3_969_876 * 1024),
        simd: &["neon"],
        storage: StorageClass::SdCard,
        profile: ProfileId::RaspberryPi3,
        reason: SelectionReason::UnknownArm64Board,
    },
    Expected {
        sample: "linux-x86-64-desktop",
        board: Board::Other,
        logical: Some(8),
        physical: Some(4),
        memory: Some(16_303_856 * 1024),
        simd: &["sse4.2", "avx2"],
        storage: StorageClass::Ssd,
        profile: ProfileId::LinuxComputer,
        reason: SelectionReason::OperatingSystem,
    },
    Expected {
        sample: "linux-x86-64-server",
        board: Board::Other,
        logical: Some(4),
        physical: Some(4),
        memory: Some(65_861_516 * 1024),
        simd: &["sse4.2", "avx2", "avx512f"],
        storage: StorageClass::Hdd,
        profile: ProfileId::LinuxComputer,
        reason: SelectionReason::OperatingSystem,
    },
    Expected {
        sample: "raspberry-pi-4-restricted",
        board: Board::RaspberryPi4,
        logical: None,
        physical: None,
        memory: None,
        simd: &["neon"],
        storage: StorageClass::Unknown,
        profile: ProfileId::RaspberryPi4,
        reason: SelectionReason::Board,
    },
    Expected {
        sample: "arm64-no-sources",
        board: Board::Unknown,
        logical: None,
        physical: None,
        memory: None,
        simd: &[],
        storage: StorageClass::Unknown,
        profile: ProfileId::RaspberryPi3,
        reason: SelectionReason::UnknownArm64Board,
    },
];

#[test]
fn each_recorded_machine_is_described_and_gets_its_profile() {
    for expected in EXPECTED {
        let recorded = Recorded::load(expected.sample);
        let description = recorded.describe();
        let name = expected.sample;
        assert_eq!(description.family(), OsFamily::Linux, "{name}");
        assert_eq!(description.board(), expected.board, "{name}");
        assert_eq!(description.logical_cores(), expected.logical, "{name}");
        assert_eq!(description.physical_cores(), expected.physical, "{name}");
        assert_eq!(description.total_memory_bytes(), expected.memory, "{name}");
        assert_eq!(description.simd().names(), expected.simd, "{name}");
        assert_eq!(description.storage(), expected.storage, "{name}");
        let profile = PerformanceProfile::select(&description);
        assert_eq!(profile.id(), expected.profile, "{name}");
        assert_eq!(profile.reason(), expected.reason, "{name}");
        assert_eq!(
            profile.is_fallback(),
            expected.reason.is_fallback(),
            "{name}"
        );
    }
}

#[test]
fn an_unknown_arm64_board_never_gets_values_of_a_larger_board() {
    let description = Recorded::load("unknown-arm64-board").describe();
    let selected = PerformanceProfile::select(&description);
    let pi3 = PerformanceProfile::catalog(ProfileId::RaspberryPi3, SelectionReason::Board, Some(6));
    for parameter in Parameter::ALL {
        assert_eq!(
            selected.value(*parameter),
            pi3.value(*parameter),
            "{}",
            parameter.key()
        );
    }
}

#[test]
fn computer_profiles_scale_with_the_recorded_cores() {
    let desktop = PerformanceProfile::select(&Recorded::load("linux-x86-64-desktop").describe());
    assert_eq!(desktop.value(Parameter::RuntimeWorkerThreads), 4);
    assert_eq!(desktop.value(Parameter::DspWorkerCount), 4);
    assert_eq!(desktop.value(Parameter::ImageWorkerCount), 2);
}

#[test]
fn windows_and_other_systems_are_selected_by_operating_system() {
    let mut recorded = Recorded::load("arm64-no-sources");
    recorded.family = OsFamily::Windows;
    recorded.architecture = "x86_64";
    let profile = PerformanceProfile::select(&recorded.describe());
    assert_eq!(profile.id(), ProfileId::WindowsComputer);
    assert!(!profile.is_fallback());

    // A 64-bit system outside the supported list: the conservative fallback.
    recorded.family = OsFamily::Other;
    let profile = PerformanceProfile::select(&recorded.describe());
    assert_eq!(profile.id(), ProfileId::RaspberryPi3);
    assert_eq!(profile.reason(), SelectionReason::UnsupportedPlatform);
    recorded.family = OsFamily::Windows;
    recorded.architecture = "aarch64";
    let profile = PerformanceProfile::select(&recorded.describe());
    assert_eq!(profile.reason(), SelectionReason::UnsupportedPlatform);
}

#[test]
fn the_platform_applies_the_overrides_on_the_selected_profile() {
    let mut overrides = ProfileOverrides::new();
    overrides.set(Parameter::FftMaxSize, 2048).unwrap();
    let platform = Platform::from_description(
        Recorded::load("raspberry-pi-4-model-b").describe(),
        &overrides,
    );
    assert_eq!(platform.profile().id(), ProfileId::RaspberryPi4);
    assert_eq!(platform.profile().value(Parameter::FftMaxSize), 2048);
    assert_eq!(
        platform.profile().profile_value(Parameter::FftMaxSize),
        8192
    );
    assert_eq!(platform.description().board(), Board::RaspberryPi4);
}

#[test]
fn garbled_sources_leave_fields_unknown_and_never_panic() {
    let text = "@family linux\n@architecture aarch64\n@data_dir /d\n\
                === /proc/cpuinfo\n\u{0}\u{1}processor:\n:::\n\
                === /proc/meminfo\nMemTotal: lots kB\n\
                === /proc/self/mountinfo\n1 2 3\nx y 9:z / / - \n\
                === /sys/firmware/devicetree/base/model\n\\0\\0\n";
    let description = Recorded::parse(text).describe();
    assert_eq!(description.board(), Board::Unknown);
    assert_eq!(description.logical_cores(), None);
    assert_eq!(description.total_memory_bytes(), None);
    assert_eq!(description.storage(), StorageClass::Unknown);
    assert!(PerformanceProfile::select(&description).is_fallback());
}

#[test]
fn the_description_keeps_the_identification() {
    let description = Recorded::load("raspberry-pi-3-model-b").describe();
    let info: &PlatformInfo = description.info();
    assert_eq!(info.architecture(), "aarch64");
    assert_eq!(
        info.hardware_model(),
        Some("Raspberry Pi 3 Model B Rev 1.2")
    );
    let _: &PlatformDescription = &description;
}

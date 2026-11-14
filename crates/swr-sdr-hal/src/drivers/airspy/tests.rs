// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the Airspy driver against the mock library: call sequences, error mapping,
//! capabilities from unit replies, the stream path with its loss counters, release on stop and
//! drop, and the contract suite.

use std::sync::Arc;
use std::time::Duration;

use swr_core::{Cf32, Cs16, SampleFormat};

use super::device::RingSize;
use super::library::LibCode;
use super::mock::{MockLibrary, UnitReplies};
use super::{Driver, path_of};
use crate::contract::{
    AgcSetting, BiasTeeOrigin, ConnectionState, Device, DeviceDescriptor, DeviceSetting,
    DeviceSettings, GainLevel, GainMode, Hertz, LossOrigin, Operation, SampleBuffer,
    SamplesPerSecond, SettingValue, StageGain, StreamError, StreamReader, StreamState,
};
use crate::error::SdrHalError;
use crate::registry::DriverId;

const SERIAL: u64 = 0x4404_64C8_3833_444F;
const TIMEOUT: Duration = Duration::from_secs(2);

fn driver_with(ring: RingSize) -> (Arc<Driver<MockLibrary>>, MockLibrary) {
    let library = MockLibrary::default();
    library.plug(SERIAL, UnitReplies::airspy());
    let driver = Arc::new(Driver::with_ring(library.clone(), ring));
    (driver, library)
}

fn driver() -> (Arc<Driver<MockLibrary>>, MockLibrary) {
    driver_with(RingSize::default())
}

fn unit(serial: u64) -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::Airspy,
        manufacturer: String::new(),
        model: String::new(),
        serial: None,
        path: path_of(serial),
        simulated: false,
    }
}

fn connect(driver: &Arc<Driver<MockLibrary>>) -> Box<dyn Device> {
    Driver::connect(driver, &unit(SERIAL)).expect("the mock unit opens")
}

fn settings(format: SampleFormat) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(2_500_000),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "lna".into(),
            level: GainLevel::Index(5),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format,
        device_settings: Vec::new(),
    }
}

fn read_cs16(
    reader: &mut dyn StreamReader,
    len: usize,
) -> Result<(Vec<Cs16>, crate::contract::ReadInfo), StreamError> {
    let mut buffer = vec![Cs16::default(); len];
    let info = reader.read(SampleBuffer::from(&mut buffer[..]), TIMEOUT)?;
    buffer.truncate(info.samples);
    Ok((buffer, info))
}

fn ramp(start: i16, len: usize) -> Vec<i16> {
    (0..len)
        .map(|k| start.wrapping_add(i16::try_from(k).unwrap_or(0)))
        .collect()
}

fn loss(device: &dyn Device, origin: LossOrigin) -> (Option<u64>, Option<u64>) {
    let counter = device
        .status()
        .sample_loss
        .into_iter()
        .find(|c| c.origin == origin)
        .expect("counter of the origin");
    (counter.events, counter.samples)
}

// --- Discovery and Connect ---------------------------------------------------------------------

#[test]
fn discovery_identifies_each_listed_unit_and_leaves_nothing_open() {
    let (driver, library) = driver();
    library.plug(
        2,
        UnitReplies {
            firmware: "Custom firmware v1.0.0".into(),
            ..UnitReplies::airspy()
        },
    );
    let found = driver.discover().unwrap();
    assert_eq!(found.len(), 2);
    let airspy = found.iter().find(|d| d.path == path_of(SERIAL)).unwrap();
    assert_eq!(airspy.driver, DriverId::Airspy);
    assert_eq!(airspy.manufacturer, "Airspy");
    assert_eq!(airspy.model, "Airspy R0/R2");
    assert_eq!(airspy.serial.as_deref(), Some("440464C83833444F"));
    assert!(!airspy.simulated);
    let other = found.iter().find(|d| d.path == path_of(2)).unwrap();
    assert!(other.model.contains("Custom firmware"), "{}", other.model);
    assert!(other.model.contains("not a supported model"));
    assert!(!library.is_open(SERIAL) && !library.is_open(2));
    let calls = library.calls();
    assert_eq!(calls[0], "airspy_list_devices");
    assert_eq!(
        calls
            .iter()
            .filter(|c| c.starts_with("airspy_open_sn"))
            .count(),
        2
    );
    assert_eq!(calls.iter().filter(|c| *c == "airspy_close").count(), 2);
}

#[test]
fn discovery_reports_open_and_busy_units_without_opening_them() {
    let (driver, library) = driver();
    library.plug(3, UnitReplies::airspy());
    library.set_busy_elsewhere(3, true);
    let device = connect(&driver);
    library.clear_calls();
    let found = driver.discover().unwrap();
    assert_eq!(
        &found.iter().find(|d| d.path == path_of(SERIAL)).unwrap(),
        &device.descriptor()
    );
    assert!(
        !library
            .calls()
            .contains(&format!("airspy_open_sn({SERIAL:X})"))
    );
    let busy = found.iter().find(|d| d.path == path_of(3)).unwrap();
    assert_eq!(busy.manufacturer, "Unidentified");
    assert!(busy.model.contains("in use by another program"));
}

#[test]
fn discovery_failures_are_mapped() {
    let (driver, library) = driver();
    library.fail_list(Some(LibCode::Usb));
    assert_eq!(driver.discover(), Err(SdrHalError::DriverUnavailable));
    library.fail_list(Some(LibCode::NotFound));
    let error = driver.discover().unwrap_err();
    assert!(matches!(
        error,
        SdrHalError::LibraryError {
            operation: Operation::Discovery,
            code: "not_found",
            ..
        }
    ));
    library.fail_list(None);
    library.unplug(SERIAL);
    assert_eq!(driver.discover(), Ok(Vec::new()));
}

#[test]
fn connect_identifies_reads_the_rates_and_switches_everything_off() {
    let (driver, library) = driver();
    let device = connect(&driver);
    assert_eq!(
        library.calls(),
        [
            format!("airspy_open_sn({SERIAL:X})"),
            "airspy_board_id_read".into(),
            "airspy_version_string_read".into(),
            "airspy_get_samplerates".into(),
            "airspy_set_rf_bias(0)".into(),
            "airspy_set_lna_agc(0)".into(),
            "airspy_set_mixer_agc(0)".into(),
            "airspy_set_lna_gain(0)".into(),
            "airspy_set_mixer_gain(0)".into(),
            "airspy_set_vga_gain(0)".into(),
        ]
    );
    let status = device.status();
    assert_eq!(status.connection, ConnectionState::Connected);
    assert_eq!(status.applied, None);
    let bias = status.bias_tee.unwrap();
    assert!(!bias.enabled);
    assert_eq!(bias.origin, BiasTeeOrigin::LastCommanded);
    assert_eq!(status.temperature, None);
    assert_eq!(device.descriptor().model, "Airspy R0/R2");
}

#[test]
fn the_capabilities_follow_the_unit_replies() {
    let (driver, library) = driver();
    library.plug(
        4,
        UnitReplies {
            firmware: "Custom firmware v1.0.0".into(),
            rates: Ok(vec![3_000_000, 6_000_000]),
            ..UnitReplies::airspy()
        },
    );
    let airspy = connect(&driver);
    assert_eq!(
        airspy.capabilities().sample_rates,
        crate::contract::ValueSet::List(vec![
            SamplesPerSecond(2_500_000),
            SamplesPerSecond(10_000_000)
        ])
    );
    assert!(airspy.capabilities().has_bias_tee());
    let other = Driver::connect(&driver, &unit(4)).unwrap();
    assert_eq!(
        other.capabilities().sample_rates,
        crate::contract::ValueSet::List(vec![
            SamplesPerSecond(3_000_000),
            SamplesPerSecond(6_000_000)
        ])
    );
    assert!(!other.capabilities().has_bias_tee());
    assert_eq!(other.status().bias_tee, None);
    // The RF bias of an unrecognized unit is switched off all the same.
    assert!(
        library
            .calls()
            .contains(&"airspy_set_rf_bias(0)".to_owned())
    );
}

#[test]
fn connect_errors_are_mapped_and_a_half_open_unit_is_closed() {
    let (driver, library) = driver();
    let device = connect(&driver);
    assert_eq!(
        Driver::connect(&driver, &unit(SERIAL)).err(),
        Some(SdrHalError::DeviceBusy)
    );
    drop(device);
    assert!(!library.is_open(SERIAL));

    library.set_busy_elsewhere(SERIAL, true);
    assert_eq!(
        Driver::connect(&driver, &unit(SERIAL)).err(),
        Some(SdrHalError::DeviceBusy)
    );
    library.set_busy_elsewhere(SERIAL, false);

    assert_eq!(
        Driver::connect(&driver, &unit(99)).err(),
        Some(SdrHalError::DeviceNotFound)
    );
    let mut foreign = unit(SERIAL);
    foreign.driver = DriverId::RtlSdr;
    assert_eq!(
        Driver::connect(&driver, &foreign).err(),
        Some(SdrHalError::DeviceNotFound)
    );

    library.fail_next("airspy_open_sn", LibCode::Usb);
    assert!(matches!(
        Driver::connect(&driver, &unit(SERIAL)).err(),
        Some(SdrHalError::LibraryError {
            operation: Operation::Connect,
            code: "usb_error",
            ..
        })
    ));

    library.fail_next("airspy_set_rf_bias", LibCode::Usb);
    assert!(Driver::connect(&driver, &unit(SERIAL)).is_err());
    assert!(
        !library.is_open(SERIAL),
        "a unit that failed to initialize is closed"
    );

    library.plug(
        5,
        UnitReplies {
            rates: Err(LibCode::Other),
            ..UnitReplies::airspy()
        },
    );
    assert!(matches!(
        Driver::connect(&driver, &unit(5)).err(),
        Some(SdrHalError::LibraryError {
            code: "other_error",
            ..
        })
    ));
    assert!(!library.is_open(5));
    // Nothing stays registered after a failed Connect.
    assert!(Driver::connect(&driver, &unit(SERIAL)).is_ok());
}

#[test]
fn every_library_code_has_a_stable_contract_code() {
    let codes = [
        LibCode::InvalidParam,
        LibCode::NotFound,
        LibCode::Busy,
        LibCode::NoMemory,
        LibCode::Unsupported,
        LibCode::Usb,
        LibCode::Thread,
        LibCode::StreamingThread,
        LibCode::StreamingStopped,
        LibCode::Other,
        LibCode::Unknown(-77),
    ];
    let mut names: Vec<_> = codes.iter().map(|c| c.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), codes.len());
    let error = super::library_error(
        Operation::SetFrequency,
        super::library::LibError::new("airspy_set_freq", LibCode::Unknown(-77)),
    );
    let SdrHalError::LibraryError { code, context, .. } = error else {
        unreachable!("a library error")
    };
    assert_eq!(code, "unknown_error");
    assert_eq!(context, "airspy_set_freq returned -77");
}

// --- Control operations -------------------------------------------------------------------------

#[test]
fn configure_applies_the_whole_set_in_order() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    library.clear_calls();
    let mut wanted = settings(SampleFormat::Cs16);
    wanted.agc = AgcSetting::Mode("mixer".into());
    wanted.bias_tee = true;
    wanted.device_settings = vec![DeviceSetting {
        key: "packing".into(),
        value: SettingValue::Bool(true),
    }];
    let applied = device.configure(&wanted).unwrap();
    assert_eq!(
        library.calls(),
        [
            "airspy_set_samplerate(2500000)",
            "airspy_set_packing(1)",
            "airspy_set_freq(137100000)",
            "airspy_set_lna_gain(5)",
            "airspy_set_mixer_gain(0)",
            "airspy_set_vga_gain(0)",
            "airspy_set_lna_agc(0)",
            "airspy_set_mixer_agc(1)",
            "airspy_set_rf_bias(1)",
        ]
    );
    assert_eq!(
        applied.gain,
        GainMode::Stages(vec![
            StageGain {
                stage: "lna".into(),
                level: GainLevel::Index(5)
            },
            StageGain {
                stage: "mixer".into(),
                level: GainLevel::Index(0)
            },
            StageGain {
                stage: "vga".into(),
                level: GainLevel::Index(0)
            },
        ])
    );
    assert!(applied.bias_tee);
    assert_eq!(applied.bandwidth, None);
    assert_eq!(device.status().applied, Some(applied));
    assert!(device.status().bias_tee.unwrap().enabled);
}

#[test]
fn a_refused_set_reaches_no_library_call() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    library.clear_calls();
    let mut wanted = settings(SampleFormat::Cs16);
    wanted.sample_rate = SamplesPerSecond(3_000_000);
    assert!(matches!(
        device.configure(&wanted),
        Err(SdrHalError::OutOfRange { .. })
    ));
    wanted.sample_rate = SamplesPerSecond(2_500_000);
    wanted.format = SampleFormat::Cu8;
    assert!(device.configure(&wanted).is_err());
    assert_eq!(library.calls(), Vec::<String>::new());
    assert!(device.status().last_error.is_some());
}

#[test]
fn a_library_failure_during_configure_forgets_the_applied_settings() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    library.fail_next("airspy_set_freq", LibCode::Other);
    let error = device.configure(&settings(SampleFormat::Cf32)).unwrap_err();
    assert!(matches!(
        error,
        SdrHalError::LibraryError {
            operation: Operation::Configure,
            code: "other_error",
            ..
        }
    ));
    assert_eq!(device.status().applied, None);
    assert!(matches!(
        device.start_stream().err(),
        Some(SdrHalError::InvalidState { .. })
    ));
}

#[test]
fn stage_commands_write_every_stage_and_report_them() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    library.clear_calls();
    let applied = device
        .set_gain(&GainMode::Stages(vec![StageGain {
            stage: "vga".into(),
            level: GainLevel::Index(15),
        }]))
        .unwrap();
    assert_eq!(
        library.calls(),
        [
            "airspy_set_lna_gain(5)",
            "airspy_set_mixer_gain(0)",
            "airspy_set_vga_gain(15)",
            "airspy_set_lna_agc(0)",
            "airspy_set_mixer_agc(0)",
        ]
    );
    let GainMode::Stages(stages) = applied else {
        unreachable!("stages")
    };
    assert_eq!(stages.len(), 3);
    assert_eq!(stages[2].level, GainLevel::Index(15));
    // The LNA stops at 14, as the library applies it.
    assert!(matches!(
        device.set_gain(&GainMode::Stages(vec![StageGain {
            stage: "lna".into(),
            level: GainLevel::Index(15)
        }])),
        Err(SdrHalError::OutOfRange { .. })
    ));
}

#[test]
fn presets_keep_the_agc_setting() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    let mut wanted = settings(SampleFormat::Cs16);
    wanted.agc = AgcSetting::Mode("lna_mixer".into());
    device.configure(&wanted).unwrap();
    library.clear_calls();
    let preset = GainMode::Preset {
        name: "linearity".into(),
        index: 21,
    };
    assert_eq!(device.set_gain(&preset).unwrap(), preset);
    assert_eq!(
        library.calls(),
        [
            "airspy_set_linearity_gain(21)",
            "airspy_set_lna_agc(1)",
            "airspy_set_mixer_agc(1)"
        ]
    );
    library.clear_calls();
    device
        .set_gain(&GainMode::Preset {
            name: "sensitivity".into(),
            index: 0,
        })
        .unwrap();
    assert_eq!(library.calls()[0], "airspy_set_sensitivity_gain(0)");
    assert!(matches!(
        device.set_gain(&GainMode::Preset {
            name: "linearity".into(),
            index: 22
        }),
        Err(SdrHalError::OutOfRange { .. })
    ));
    let applied = device.status().applied.unwrap();
    assert_eq!(applied.agc, AgcSetting::Mode("lna_mixer".into()));
    assert!(matches!(applied.gain, GainMode::Preset { index: 0, .. }));
}

#[test]
fn agc_modes_drive_the_two_switches() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    for (mode, lna, mixer) in [("lna", 1, 0), ("mixer", 0, 1), ("lna_mixer", 1, 1)] {
        library.clear_calls();
        device.set_agc(&AgcSetting::Mode(mode.into())).unwrap();
        assert_eq!(
            library.calls(),
            [
                format!("airspy_set_lna_agc({lna})"),
                format!("airspy_set_mixer_agc({mixer})")
            ]
        );
    }
    library.clear_calls();
    assert_eq!(device.set_agc(&AgcSetting::Off), Ok(AgcSetting::Off));
    assert_eq!(
        library.calls(),
        ["airspy_set_lna_agc(0)", "airspy_set_mixer_agc(0)"]
    );
    assert!(device.set_agc(&AgcSetting::Mode("vga".into())).is_err());
}

#[test]
fn frequency_bias_tee_and_bandwidth() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    assert!(matches!(
        device.set_frequency(Hertz(100_000_000)),
        Err(SdrHalError::InvalidState { .. })
    ));
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    library.clear_calls();
    assert_eq!(
        device.set_frequency(Hertz(1_694_100_000)),
        Ok(Hertz(1_694_100_000))
    );
    assert!(matches!(
        device.set_frequency(Hertz(1_700_000_001)),
        Err(SdrHalError::OutOfRange { .. })
    ));
    assert!(matches!(
        device.set_frequency(Hertz(23_999_999)),
        Err(SdrHalError::OutOfRange { .. })
    ));
    assert_eq!(device.set_bias_tee(true), Ok(true));
    assert_eq!(device.set_bias_tee(false), Ok(false));
    assert_eq!(
        library.calls(),
        [
            "airspy_set_freq(1694100000)",
            "airspy_set_rf_bias(1)",
            "airspy_set_rf_bias(0)"
        ]
    );
    assert_eq!(
        device.set_bandwidth(None),
        Err(SdrHalError::Unsupported {
            operation: Operation::SetBandwidth,
            feature: "bandwidth"
        })
    );
}

#[test]
fn the_bias_tee_of_an_unrecognized_unit_is_unsupported() {
    let (driver, library) = driver();
    library.plug(
        6,
        UnitReplies {
            firmware: "Something else".into(),
            ..UnitReplies::airspy()
        },
    );
    let mut device = Driver::connect(&driver, &unit(6)).unwrap();
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    assert!(matches!(
        device.set_bias_tee(false),
        Err(SdrHalError::Unsupported {
            feature: "bias_tee",
            ..
        })
    ));
    let mut on = settings(SampleFormat::Cs16);
    on.bias_tee = true;
    assert!(device.configure(&on).is_err());
}

// --- Airspy Mini (task 042) --------------------------------------------------------------------

const MINI: u64 = 0x4D49_4E49_0000_0042;

fn with_mini(replies: UnitReplies) -> (Arc<Driver<MockLibrary>>, MockLibrary) {
    let (driver, library) = driver();
    library.plug(MINI, replies);
    (driver, library)
}

fn mini_settings(rate: u64) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(1_694_100_000),
        sample_rate: SamplesPerSecond(rate),
        ..settings(SampleFormat::Cs16)
    }
}

#[test]
fn the_airspy_mini_is_identified_and_named() {
    let (driver, _library) = with_mini(UnitReplies::airspy_mini());
    let found = driver.discover().unwrap();
    let mini = found.iter().find(|d| d.path == path_of(MINI)).unwrap();
    assert_eq!(mini.manufacturer, "Airspy");
    assert_eq!(mini.model, "Airspy Mini");
    let airspy = found.iter().find(|d| d.path == path_of(SERIAL)).unwrap();
    assert_eq!(airspy.model, "Airspy R0/R2");
    let device = Driver::connect(&driver, &unit(MINI)).unwrap();
    assert_eq!(device.descriptor().model, "Airspy Mini");
    assert_eq!(device.descriptor().manufacturer, "Airspy");
}

#[test]
fn the_mini_capabilities_come_from_its_replies_not_from_the_airspy() {
    let (driver, _library) = with_mini(UnitReplies::airspy_mini());
    let mini = Driver::connect(&driver, &unit(MINI)).unwrap();
    let airspy = connect(&driver);
    let caps = mini.capabilities();
    assert_eq!(
        caps.sample_rates,
        crate::contract::ValueSet::List(vec![
            SamplesPerSecond(3_000_000),
            SamplesPerSecond(6_000_000)
        ])
    );
    assert_ne!(caps.sample_rates, airspy.capabilities().sample_rates);
    assert!(caps.has_bias_tee());
    assert_eq!(caps.frequencies.max(), Some(Hertz(1_700_000_000)));
    assert!(caps.device_setting("packing").is_some());
    // A Mini that lists another set of rates is described by that set.
    let (driver, _library) = with_mini(UnitReplies {
        rates: Ok(vec![10_000_000, 6_000_000, 3_000_000]),
        ..UnitReplies::airspy_mini()
    });
    let three = Driver::connect(&driver, &unit(MINI)).unwrap();
    assert!(matches!(
        &three.capabilities().sample_rates,
        crate::contract::ValueSet::List(list) if list.len() == 3
    ));
}

#[test]
fn a_rate_of_the_other_model_is_out_of_range() {
    let (driver, library) = with_mini(UnitReplies::airspy_mini());
    let mut mini = Driver::connect(&driver, &unit(MINI)).unwrap();
    let mut airspy = connect(&driver);
    library.clear_calls();
    for rate in [2_500_000, 10_000_000] {
        assert!(matches!(
            mini.configure(&mini_settings(rate)),
            Err(SdrHalError::OutOfRange { ref setting, .. }) if setting == "sample_rate"
        ));
    }
    for rate in [3_000_000, 6_000_000] {
        assert!(matches!(
            airspy.configure(&mini_settings(rate)),
            Err(SdrHalError::OutOfRange { ref setting, .. }) if setting == "sample_rate"
        ));
    }
    assert_eq!(library.calls(), Vec::<String>::new());
    for rate in [3_000_000, 6_000_000] {
        assert!(mini.configure(&mini_settings(rate)).is_ok());
    }
}

#[test]
fn packing_on_a_firmware_without_it_is_unsupported_and_never_called() {
    let (driver, library) = with_mini(UnitReplies {
        firmware: "AirSpy MINI v1.0.0-rc5 2015-01-01".into(),
        ..UnitReplies::airspy_mini()
    });
    let mut mini = Driver::connect(&driver, &unit(MINI)).unwrap();
    assert_eq!(mini.capabilities().device_settings, Vec::new());
    library.clear_calls();
    let mut wanted = mini_settings(6_000_000);
    wanted.device_settings = vec![DeviceSetting {
        key: "packing".into(),
        value: SettingValue::Bool(false),
    }];
    assert_eq!(
        mini.configure(&wanted),
        Err(SdrHalError::Unsupported {
            operation: Operation::Configure,
            feature: "packing"
        })
    );
    assert_eq!(library.calls(), Vec::<String>::new());
    let applied = mini.configure(&mini_settings(6_000_000)).unwrap();
    assert_eq!(applied.device_settings, Vec::new());
    assert!(
        !library
            .calls()
            .iter()
            .any(|c| c.starts_with("airspy_set_packing"))
    );
}

#[test]
fn the_mini_loss_counters_work_at_each_rate_it_lists() {
    let (driver, library) = with_mini(UnitReplies::airspy_mini());
    let mut mini = Driver::connect(&driver, &unit(MINI)).unwrap();
    let rates: Vec<u64> = match &mini.capabilities().sample_rates {
        crate::contract::ValueSet::List(list) => list.iter().map(|r| r.0).collect(),
        crate::contract::ValueSet::Ranges(_) => unreachable!("the driver lists rates"),
    };
    let mut expected = 0;
    for rate in rates {
        mini.configure(&mini_settings(rate)).unwrap();
        let mut reader = mini.start_stream().unwrap();
        library.deliver(MINI, &ramp(0, 10), 0);
        library.deliver(MINI, &ramp(0, 10), 4_096);
        let (_, first) = read_cs16(reader.as_mut(), 100).unwrap();
        assert!(!first.discontinuity);
        let (_, second) = read_cs16(reader.as_mut(), 100).unwrap();
        assert!(second.discontinuity, "rate {rate}");
        assert_eq!(second.samples_lost, Some(4_096));
        expected += 1;
        assert_eq!(
            loss(mini.as_ref(), LossOrigin::ReportedByLibrary),
            (Some(expected), Some(4_096 * expected))
        );
        drop(reader);
        mini.stop_stream().unwrap();
    }
}

// --- Stream path --------------------------------------------------------------------------------

#[test]
fn samples_flow_from_the_callback_to_the_reader_in_order() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    library.clear_calls();
    let mut reader = device.start_stream().unwrap();
    assert_eq!(
        library.calls(),
        ["airspy_set_sample_type(Int16Iq)", "airspy_start_rx"]
    );
    assert_eq!(reader.format(), SampleFormat::Cs16);
    assert_eq!(device.status().stream, StreamState::Streaming);
    assert_eq!(library.deliver(SERIAL, &ramp(0, 100), 0), Some(true));
    assert_eq!(library.deliver(SERIAL, &ramp(100, 50), 0), Some(true));
    let (first, info) = read_cs16(reader.as_mut(), 60).unwrap();
    assert_eq!(first.len(), 60);
    assert_eq!((first[0].i, first[0].q, first[59].i), (0, 0, 59));
    assert_eq!(info.sequence, 0);
    assert!(!info.discontinuity && info.samples_lost.is_none());
    assert!(info.received_at.is_some());
    let (rest, info) = read_cs16(reader.as_mut(), 1000).unwrap();
    assert_eq!((rest.len(), rest[0].i, info.sequence), (40, 60, 1));
    assert_eq!(info.received_at, None, "the read continues a block");
    let (next, _) = read_cs16(reader.as_mut(), 1000).unwrap();
    assert_eq!((next.len(), next[0].i), (50, 100));
    assert_eq!(
        reader.read(
            SampleBuffer::from(&mut [Cs16::default(); 4][..]),
            Duration::from_millis(20)
        ),
        Err(StreamError::Timeout)
    );
    assert_eq!(
        reader.read(SampleBuffer::from(&mut [Cf32::default(); 4][..]), TIMEOUT),
        Err(StreamError::FormatMismatch {
            expected: SampleFormat::Cs16,
            found: SampleFormat::Cf32
        })
    );
    let mut empty: [Cs16; 0] = [];
    assert_eq!(
        reader.read(SampleBuffer::from(&mut empty[..]), TIMEOUT),
        Err(StreamError::EmptyBuffer)
    );
}

#[test]
fn the_float_format_is_delivered_as_cf32() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cf32)).unwrap();
    let mut reader = device.start_stream().unwrap();
    assert!(
        library
            .calls()
            .contains(&"airspy_set_sample_type(Float32Iq)".to_owned())
    );
    library.deliver(SERIAL, &[7, 8], 0);
    let mut buffer = [Cf32::default(); 8];
    let info = reader
        .read(SampleBuffer::from(&mut buffer[..]), TIMEOUT)
        .unwrap();
    assert_eq!(info.samples, 2);
    assert_eq!(buffer[1], Cf32::new(8.0, -8.0));
}

#[test]
fn a_reader_waiting_on_another_thread_is_woken_by_the_callback() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    let waiting = std::thread::spawn(move || {
        let result = read_cs16(reader.as_mut(), 16).map(|(s, _)| s.len());
        (result, reader)
    });
    std::thread::sleep(Duration::from_millis(50));
    library.deliver(SERIAL, &ramp(0, 16), 0);
    let (result, _reader) = waiting.join().unwrap();
    assert_eq!(result, Ok(16));
}

#[test]
fn library_reported_loss_is_counted_with_its_origin() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.deliver(SERIAL, &ramp(0, 10), 0);
    library.deliver(SERIAL, &ramp(0, 10), 65_536);
    let (_, first) = read_cs16(reader.as_mut(), 100).unwrap();
    assert!(!first.discontinuity);
    let (_, second) = read_cs16(reader.as_mut(), 100).unwrap();
    assert!(second.discontinuity);
    assert_eq!(second.samples_lost, Some(65_536));
    assert_eq!(
        loss(device.as_ref(), LossOrigin::ReportedByLibrary),
        (Some(1), Some(65_536))
    );
    assert_eq!(
        loss(device.as_ref(), LossOrigin::DetectedByDriver),
        (Some(0), Some(0))
    );
}

#[test]
fn a_full_ring_drops_and_counts_whole_transfers() {
    let (driver, library) = driver_with(RingSize {
        blocks: 2,
        block_samples: 64,
    });
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    for start in [0, 100, 200, 300] {
        assert_eq!(library.deliver(SERIAL, &ramp(start, 64), 0), Some(true));
    }
    assert_eq!(
        loss(device.as_ref(), LossOrigin::DetectedByDriver),
        (Some(2), Some(128))
    );
    let (a, info) = read_cs16(reader.as_mut(), 64).unwrap();
    assert_eq!((a[0].i, info.discontinuity), (0, false));
    let (b, _) = read_cs16(reader.as_mut(), 64).unwrap();
    assert_eq!(b[0].i, 100);
    // The next queued block carries the loss before it.
    library.deliver(SERIAL, &ramp(400, 64), 0);
    let (c, info) = read_cs16(reader.as_mut(), 64).unwrap();
    assert_eq!(c[0].i, 400);
    assert!(info.discontinuity);
    assert_eq!(info.samples_lost, Some(128));
    // A transfer longer than a block spans several blocks; when the ring fills, the rest is lost.
    library.deliver(SERIAL, &ramp(0, 200), 0);
    assert_eq!(
        loss(device.as_ref(), LossOrigin::DetectedByDriver),
        (Some(3), Some(128 + 72))
    );
}

#[test]
fn stop_stream_ends_the_reader_and_joins_the_library_stream() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.deliver(SERIAL, &ramp(0, 10), 0);
    library.clear_calls();
    device.stop_stream().unwrap();
    assert_eq!(library.calls(), ["airspy_stop_rx"]);
    assert!(!library.is_streaming(SERIAL));
    assert_eq!(
        read_cs16(reader.as_mut(), 10).err(),
        Some(StreamError::Stopped)
    );
    assert_eq!(device.status().stream, StreamState::Stopped);
    device.stop_stream().unwrap();
    // A new stream starts its sequence at 0.
    let mut reader = device.start_stream().unwrap();
    library.deliver(SERIAL, &ramp(0, 10), 0);
    assert_eq!(read_cs16(reader.as_mut(), 10).unwrap().1.sequence, 0);
    assert!(matches!(
        device.start_stream().err(),
        Some(SdrHalError::InvalidState { .. })
    ));
}

#[test]
fn settings_while_streaming_follow_the_declared_changes() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let _reader = device.start_stream().unwrap();
    assert!(device.set_frequency(Hertz(137_900_000)).is_ok());
    assert!(device.set_bias_tee(true).is_ok());
    assert!(device.set_agc(&AgcSetting::Mode("lna".into())).is_ok());
    assert!(matches!(
        device.set_sample_rate(SamplesPerSecond(10_000_000)),
        Err(SdrHalError::InvalidState { .. })
    ));
    assert!(matches!(
        device.configure(&settings(SampleFormat::Cs16)),
        Err(SdrHalError::InvalidState { .. })
    ));
    assert!(library.is_streaming(SERIAL));
}

#[test]
fn dropping_the_reader_stops_the_stream() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let reader = device.start_stream().unwrap();
    drop(reader);
    assert_eq!(device.status().stream, StreamState::Stopped);
    // The next transfer asks the library to stop.
    assert_eq!(library.deliver(SERIAL, &ramp(0, 10), 0), Some(false));
    assert!(!library.is_streaming(SERIAL));
    // The device completes the stop before a new stream.
    library.clear_calls();
    let _reader = device.start_stream().unwrap();
    assert_eq!(
        library.calls(),
        [
            "airspy_stop_rx",
            "airspy_set_sample_type(Int16Iq)",
            "airspy_start_rx"
        ]
    );
}

#[test]
fn dropping_or_disconnecting_the_device_releases_everything() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.clear_calls();
    drop(device);
    assert_eq!(library.calls(), ["airspy_stop_rx", "airspy_close"]);
    assert!(!library.is_open(SERIAL));
    assert_eq!(
        read_cs16(reader.as_mut(), 10).err(),
        Some(StreamError::Stopped)
    );
    // Reopening works; disconnect is idempotent.
    let mut device = connect(&driver);
    device.disconnect().unwrap();
    device.disconnect().unwrap();
    assert_eq!(device.status().connection, ConnectionState::Closed);
    assert!(matches!(
        device.configure(&settings(SampleFormat::Cs16)),
        Err(SdrHalError::InvalidState { .. })
    ));
    assert!(!library.is_open(SERIAL));
    assert!(Driver::connect(&driver, &unit(SERIAL)).is_ok());
}

#[test]
fn removal_while_streaming_becomes_disconnected() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.unplug(SERIAL);
    assert_eq!(
        read_cs16(reader.as_mut(), 10).err(),
        Some(StreamError::Disconnected)
    );
    let status = device.status();
    assert_eq!(status.connection, ConnectionState::Lost);
    assert_eq!(status.last_error, Some(SdrHalError::Disconnected));
    assert_eq!(
        device.set_frequency(Hertz(137_000_000)),
        Err(SdrHalError::Disconnected)
    );
    assert_eq!(device.disconnect(), Ok(()));
    assert!(!library.is_open(SERIAL));
}

#[test]
fn a_callback_fault_ends_the_reader_with_fault() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.panic_in_callback(SERIAL);
    assert_eq!(
        read_cs16(reader.as_mut(), 10).err(),
        Some(StreamError::Fault)
    );
    assert_eq!(device.status().stream, StreamState::Stopped);
    // A new stream can be started after the fault.
    assert!(device.start_stream().is_ok());
}

#[test]
fn a_failed_start_releases_the_stream() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    library.fail_next("airspy_start_rx", LibCode::Thread);
    assert!(matches!(
        device.start_stream().err(),
        Some(SdrHalError::LibraryError {
            operation: Operation::StartStream,
            code: "thread_error",
            ..
        })
    ));
    assert_eq!(device.status().stream, StreamState::Stopped);
    assert!(device.start_stream().is_ok());
}

// --- Contract suite ---------------------------------------------------------------------------

#[cfg(feature = "test-support")]
mod suite {
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    use super::super::Driver;
    use super::super::mock::{Auto, MockLibrary, UnitReplies};
    use super::unit;
    use crate::contract::{ConnectFn, Device, DeviceDescriptor, DiscoverFn, DriverEntryPoint};
    use crate::error::SdrHalError;
    use crate::testing::{ContractTarget, run_contract_suite};

    const AIRSPY: u64 = 0xA1;
    const UNRECOGNIZED: u64 = 0xA2;
    const MINI: u64 = 0xA3;

    type Shared = OnceLock<Arc<Driver<MockLibrary>>>;

    /// One mock library per suite run: Discovery briefly opens every unit of its library, which a
    /// suite running in parallel on the same library would see as a busy unit.
    fn driver_of(
        cell: &'static Shared,
        serial: u64,
        replies: fn() -> UnitReplies,
    ) -> &'static Arc<Driver<MockLibrary>> {
        cell.get_or_init(|| {
            let library = MockLibrary::default();
            library.plug(serial, replies());
            library.set_auto(
                serial,
                Some(Auto {
                    samples: 4_096,
                    interval: Duration::from_millis(1),
                }),
            );
            Arc::new(Driver::new(library))
        })
    }

    fn unrecognized() -> UnitReplies {
        UnitReplies {
            firmware: "Custom firmware v1.0.0".into(),
            rates: Ok(vec![6_000_000, 3_000_000]),
            ..UnitReplies::airspy()
        }
    }

    fn airspy() -> &'static Arc<Driver<MockLibrary>> {
        static DRIVER: Shared = OnceLock::new();
        driver_of(&DRIVER, AIRSPY, UnitReplies::airspy)
    }

    fn mini() -> &'static Arc<Driver<MockLibrary>> {
        static DRIVER: Shared = OnceLock::new();
        driver_of(&DRIVER, MINI, UnitReplies::airspy_mini)
    }

    fn other() -> &'static Arc<Driver<MockLibrary>> {
        static DRIVER: Shared = OnceLock::new();
        driver_of(&DRIVER, UNRECOGNIZED, unrecognized)
    }

    // The signatures are the contract's `DiscoverFn` and `ConnectFn`.
    #[allow(clippy::unnecessary_wraps)]
    fn discover_airspy() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        airspy().discover()
    }
    fn connect_airspy(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        Driver::connect(airspy(), descriptor)
    }
    #[allow(clippy::unnecessary_wraps)]
    fn discover_mini() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        mini().discover()
    }
    fn connect_mini(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        Driver::connect(mini(), descriptor)
    }
    #[allow(clippy::unnecessary_wraps)]
    fn discover_other() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        other().discover()
    }
    fn connect_other(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        Driver::connect(other(), descriptor)
    }

    fn run(serial: u64, name: &str, discover: DiscoverFn, connect: ConnectFn) {
        let entry = DriverEntryPoint::new(discover, connect).validated();
        let descriptor = discover()
            .unwrap()
            .into_iter()
            .find(|d| d.path == unit(serial).path)
            .unwrap();
        let report = run_contract_suite(&ContractTarget::new(name, entry, &descriptor));
        assert!(report.passed(), "{report}");
    }

    #[test]
    fn the_driver_passes_the_contract_suite_with_the_mock_airspy() {
        run(
            AIRSPY,
            "airspy (mock library)",
            discover_airspy,
            connect_airspy,
        );
    }

    #[test]
    fn the_driver_passes_the_contract_suite_with_the_mock_airspy_mini() {
        run(
            MINI,
            "airspy mini (mock library)",
            discover_mini,
            connect_mini,
        );
    }

    #[test]
    fn the_driver_passes_the_contract_suite_with_an_unrecognized_unit() {
        run(
            UNRECOGNIZED,
            "unrecognized libairspy unit (mock library)",
            discover_other,
            connect_other,
        );
    }
}

#[test]
fn a_unit_seen_before_and_left_out_of_the_list_while_busy_is_in_use_elsewhere() {
    let (driver, library) = driver();
    assert_eq!(driver.discover().unwrap().len(), 1);
    library.set_busy_elsewhere(SERIAL, true);
    library.set_unlisted_when_busy(SERIAL, true);
    assert_eq!(
        Driver::connect(&driver, &unit(SERIAL)).err(),
        Some(SdrHalError::DeviceBusy)
    );
    // A serial never seen stays "not found".
    assert_eq!(
        Driver::connect(&driver, &unit(99)).err(),
        Some(SdrHalError::DeviceNotFound)
    );
}

#[test]
fn a_unit_lost_while_open_is_not_found_afterwards_not_busy() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.unplug(SERIAL);
    assert_eq!(
        read_cs16(reader.as_mut(), 10).err(),
        Some(StreamError::Disconnected)
    );
    assert_eq!(device.disconnect(), Ok(()));
    assert_eq!(
        Driver::connect(&driver, &unit(SERIAL)).err(),
        Some(SdrHalError::DeviceNotFound)
    );
}

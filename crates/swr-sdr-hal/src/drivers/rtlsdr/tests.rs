// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the RTL-SDR driver against the mock library: call sequences, error mapping,
//! identification and capabilities from unit replies, the sampling input, the forced Bias-T, the
//! stream path with its loss counters, release on stop and drop, and the contract suite.

use std::sync::Arc;
use std::time::Duration;

use swr_core::{Cs16, Cu8, SampleFormat};

use super::device::RingSize;
use super::library::LibCode;
use super::mock::{Held, MockLibrary, UnitReplies};
use super::{Driver, path_of};
use crate::contract::{
    AgcSetting, BiasTeeOrigin, ConnectionState, Decibels, Device, DeviceDescriptor, DeviceSetting,
    DeviceSettings, GainMode, Hertz, LossCounter, LossOrigin, Operation, SampleBuffer,
    SamplesPerSecond, SettingValue, StreamError, StreamReader, StreamState, ValueSet,
};
use crate::error::SdrHalError;
use crate::registry::DriverId;

const A: u32 = 1;
const B: u32 = 2;
const TIMEOUT: Duration = Duration::from_secs(2);

fn driver_with(ring: RingSize) -> (Arc<Driver<MockLibrary>>, MockLibrary) {
    let library = MockLibrary::default();
    library.plug(A, UnitReplies::r820t("00000001"));
    let driver = Arc::new(Driver::with_ring(library.clone(), true, ring));
    (driver, library)
}

fn driver() -> (Arc<Driver<MockLibrary>>, MockLibrary) {
    driver_with(RingSize::default())
}

fn unit(index: u32, serial: Option<&str>) -> DeviceDescriptor {
    DeviceDescriptor {
        driver: DriverId::RtlSdr,
        manufacturer: String::new(),
        model: String::new(),
        serial: serial.map(str::to_owned),
        path: path_of(index),
        simulated: false,
    }
}

fn connect(driver: &Arc<Driver<MockLibrary>>) -> Box<dyn Device> {
    Driver::connect(driver, &unit(0, Some("00000001"))).expect("the mock unit opens")
}

fn settings() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(2_400_000),
        bandwidth: None,
        gain: GainMode::Overall(Decibels(29.7)),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

fn read(
    reader: &mut dyn StreamReader,
    len: usize,
) -> Result<(Vec<Cu8>, crate::contract::ReadInfo), StreamError> {
    let mut buffer = vec![Cu8::default(); len];
    let info = reader.read(SampleBuffer::from(&mut buffer[..]), TIMEOUT)?;
    buffer.truncate(info.samples);
    Ok((buffer, info))
}

fn ramp(start: u8, len: usize) -> Vec<u8> {
    (0..len)
        .map(|k| start.wrapping_add(u8::try_from(k % 256).unwrap_or(0)))
        .collect()
}

fn counter(device: &dyn Device, origin: LossOrigin) -> LossCounter {
    device
        .status()
        .sample_loss
        .into_iter()
        .find(|c| c.origin == origin)
        .expect("counter of the origin")
}

fn choice(key: &str, value: &str) -> DeviceSetting {
    DeviceSetting {
        key: key.into(),
        value: SettingValue::Choice(value.into()),
    }
}

// --- Discovery and Connect ---------------------------------------------------------------------

#[test]
fn discovery_names_each_unit_by_its_strings_and_opens_nothing() {
    let (driver, library) = driver();
    library.plug(B, UnitReplies::e4000("SAT_B"));
    let found = driver.discover();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].driver, DriverId::RtlSdr);
    assert_eq!(found[0].manufacturer, "Realtek");
    assert_eq!(found[0].model, "RTL2838UHIDIR (RTL2832U)");
    assert_eq!(found[0].serial.as_deref(), Some("00000001"));
    assert_eq!(found[0].path, "rtlsdr:0");
    assert!(!found[0].simulated);
    assert_eq!(found[1].path, "rtlsdr:1");
    assert_eq!(found[1].serial.as_deref(), Some("SAT_B"));
    assert!(!library.calls().iter().any(|c| c.starts_with("rtlsdr_open")));
    assert!(!library.is_open(A) && !library.is_open(B));
}

#[test]
fn discovery_reports_open_and_held_units_without_opening_them() {
    let (driver, library) = driver();
    library.plug(B, UnitReplies::r820t("B"));
    library.hold(B, Held::Access);
    let device = connect(&driver);
    library.clear_calls();
    let found = driver.discover();
    assert_eq!(&found[0], device.descriptor());
    assert!(found[0].model.contains("R820T tuner"), "{}", found[0].model);
    assert!(!library.calls().iter().any(|c| c.starts_with("rtlsdr_open")));
    assert_eq!(found[1].manufacturer, "Unidentified");
    assert!(found[1].model.contains("in use by another program"));
    assert_eq!(found[1].serial, None);
}

#[test]
fn an_empty_list_is_no_unit() {
    let (driver, library) = driver();
    library.unplug(A);
    assert_eq!(driver.discover(), Vec::new());
    assert_eq!(
        Driver::connect(&driver, &unit(0, Some("00000001"))).err(),
        Some(SdrHalError::DeviceNotFound)
    );
}

#[test]
fn connect_reads_the_unit_and_switches_everything_off() {
    let (driver, library) = driver();
    library.clear_calls();
    let device = connect(&driver);
    let calls = library.calls();
    let from_open: Vec<_> = calls
        .iter()
        .skip_while(|c| !c.starts_with("rtlsdr_open"))
        .cloned()
        .collect();
    assert_eq!(
        from_open,
        [
            "rtlsdr_open(0)",
            "rtlsdr_get_usb_strings",
            "rtlsdr_get_tuner_type",
            "rtlsdr_get_tuner_gains",
            "rtlsdr_read_eeprom(7)",
            "rtlsdr_set_bias_tee(0)",
            "rtlsdr_set_agc_mode(0)",
            "rtlsdr_set_testmode(0)",
            "rtlsdr_set_tuner_gain_mode(1)",
            "rtlsdr_set_tuner_gain(0)",
        ]
    );
    let status = device.status();
    assert_eq!(status.connection, ConnectionState::Connected);
    assert_eq!(status.applied, None);
    let bias = status.bias_tee.unwrap();
    assert!(!bias.enabled);
    assert_eq!(bias.origin, BiasTeeOrigin::LastCommanded);
    assert_eq!(status.temperature, None);
    assert_eq!(
        device.descriptor().model,
        "RTL2838UHIDIR (RTL2832U, R820T tuner)"
    );
    assert_eq!(device.capabilities().revision, 1);
}

#[test]
fn a_unit_is_found_by_its_serial_after_the_indices_moved() {
    let (driver, library) = driver();
    library.plug(B, UnitReplies::r820t("B"));
    let listed = driver.discover();
    assert_eq!(listed[1].path, "rtlsdr:1");
    library.unplug(A);
    let device = Driver::connect(&driver, &listed[1]).unwrap();
    assert_eq!(device.descriptor().serial.as_deref(), Some("B"));
    assert_eq!(device.descriptor().path, "rtlsdr:0");
    assert!(library.is_open(B));
}

#[test]
fn units_with_the_same_serial_are_told_apart_by_index() {
    let (driver, library) = driver();
    library.plug(B, UnitReplies::r820t("00000001"));
    let listed = driver.discover();
    let second = Driver::connect(&driver, &listed[1]).unwrap();
    assert!(library.is_open(B) && !library.is_open(A));
    let first = Driver::connect(&driver, &listed[0]).unwrap();
    assert!(library.is_open(A));
    assert_ne!(first.descriptor().path, second.descriptor().path);
    // Asked again by the second index: it is open here.
    assert_eq!(
        Driver::connect(&driver, &listed[1]).err(),
        Some(SdrHalError::DeviceBusy)
    );
}

#[test]
fn connect_errors_are_mapped_and_a_half_open_unit_is_closed() {
    let (driver, library) = driver();
    let device = connect(&driver);
    assert_eq!(
        Driver::connect(&driver, &unit(0, Some("00000001"))).err(),
        Some(SdrHalError::DeviceBusy)
    );
    drop(device);
    assert!(!library.is_open(A));

    library.hold(A, Held::Busy);
    assert_eq!(
        Driver::connect(&driver, &unit(0, Some("00000001"))).err(),
        Some(SdrHalError::DeviceBusy)
    );
    library.hold(A, Held::No);

    assert_eq!(
        Driver::connect(&driver, &unit(5, None)).err(),
        Some(SdrHalError::DeviceNotFound)
    );
    assert_eq!(
        Driver::connect(&driver, &unit(0, Some("other"))).err(),
        Some(SdrHalError::DeviceNotFound)
    );
    let mut foreign = unit(0, Some("00000001"));
    foreign.driver = DriverId::Airspy;
    assert_eq!(
        Driver::connect(&driver, &foreign).err(),
        Some(SdrHalError::DeviceNotFound)
    );
    let mut bad_path = unit(0, None);
    bad_path.path = "airspy:00".into();
    assert_eq!(
        Driver::connect(&driver, &bad_path).err(),
        Some(SdrHalError::DeviceNotFound)
    );

    library.fail_next("rtlsdr_open", LibCode::Unknown(-12));
    assert!(matches!(
        Driver::connect(&driver, &unit(0, None)).err(),
        Some(SdrHalError::LibraryError {
            operation: Operation::Connect,
            code: "unknown_error",
            ..
        })
    ));
    library.fail_next("rtlsdr_open", LibCode::Failed);
    assert_eq!(
        Driver::connect(&driver, &unit(0, None)).err(),
        Some(SdrHalError::DeviceNotFound)
    );

    library.fail_next("rtlsdr_get_tuner_gains", LibCode::Failed);
    assert!(Driver::connect(&driver, &unit(0, None)).is_err());
    assert!(
        !library.is_open(A),
        "a unit that failed to identify is closed"
    );
    library.fail_next("rtlsdr_set_bias_tee", LibCode::Failed);
    assert!(Driver::connect(&driver, &unit(0, None)).is_err());
    assert!(
        !library.is_open(A),
        "a unit that failed to initialize is closed"
    );
    // Nothing stays registered after a failed Connect.
    assert!(Driver::connect(&driver, &unit(0, None)).is_ok());
}

#[test]
fn a_unit_open_here_is_busy_when_its_strings_cannot_be_read() {
    // Found on a real unit (Windows): the library cannot read the strings of a unit this process
    // holds, so a second Connect must not take it for an unplugged unit.
    let (driver, library) = driver();
    library.windows_strings();
    let device = connect(&driver);
    let listed = driver.discover();
    assert_eq!(
        &listed[0],
        device.descriptor(),
        "reported from its descriptor"
    );
    assert_eq!(
        Driver::connect(&driver, &unit(0, Some("00000001"))).err(),
        Some(SdrHalError::DeviceBusy)
    );
    drop(device);
    assert!(Driver::connect(&driver, &unit(0, Some("00000001"))).is_ok());
}

#[test]
fn a_unit_held_elsewhere_is_busy_by_platform() {
    let (driver, library) = driver();
    library.plug(B, UnitReplies::r820t("B"));
    library.hold(B, Held::Access);
    // Windows: the strings cannot be read and the open is refused with an access error.
    assert_eq!(
        Driver::connect(&driver, &unit(1, Some("B"))).err(),
        Some(SdrHalError::DeviceBusy)
    );
    let linux = Arc::new(Driver::new(library.clone(), false));
    assert!(matches!(
        Driver::connect(&linux, &unit(1, None)).err(),
        Some(SdrHalError::LibraryError {
            code: "access_denied",
            ..
        })
    ));
    library.hold(B, Held::Busy);
    assert_eq!(
        Driver::connect(&linux, &unit(1, Some("B"))).err(),
        Some(SdrHalError::DeviceBusy)
    );
}

#[test]
fn every_library_code_has_a_stable_contract_code() {
    let codes = [
        LibCode::Failed,
        LibCode::Refused,
        LibCode::Access,
        LibCode::NoDevice,
        LibCode::NotFound,
        LibCode::Busy,
        LibCode::Timeout,
        LibCode::InvalidValue,
        LibCode::Thread,
        LibCode::Unknown(-77),
    ];
    let mut names: Vec<_> = codes.iter().map(|c| c.as_str()).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), codes.len());
    let error = super::library_error(
        Operation::SetFrequency,
        super::library::LibError::new("rtlsdr_set_center_freq", LibCode::Unknown(-77)),
    );
    let SdrHalError::LibraryError { code, context, .. } = error else {
        unreachable!("a library error")
    };
    assert_eq!(code, "unknown_error");
    assert_eq!(context, "rtlsdr_set_center_freq returned -77");
}

// --- Control operations -------------------------------------------------------------------------

#[test]
fn configure_applies_the_whole_set_in_order() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    library.clear_calls();
    let mut wanted = settings();
    wanted.agc = AgcSetting::Mode("tuner_rtl".into());
    wanted.bias_tee = true;
    wanted.bandwidth = Some(Hertz(6_000_000));
    wanted.device_settings = vec![DeviceSetting {
        key: "frequency_correction".into(),
        value: SettingValue::Integer(-3),
    }];
    let applied = device.configure(&wanted).unwrap();
    assert_eq!(
        library.calls(),
        [
            "rtlsdr_set_center_freq(137100000)",
            "rtlsdr_set_sample_rate(2400000)",
            "rtlsdr_set_tuner_bandwidth(6000000)",
            "rtlsdr_set_freq_correction(-3)",
            "rtlsdr_set_tuner_gain_mode(1)",
            "rtlsdr_set_tuner_gain(297)",
            "rtlsdr_set_tuner_gain_mode(0)",
            "rtlsdr_set_agc_mode(1)",
            "rtlsdr_set_bias_tee(1)",
            "rtlsdr_set_testmode(0)",
        ]
    );
    assert_eq!(applied.gain, GainMode::Overall(Decibels(29.7)));
    assert_eq!(applied.sample_rate, SamplesPerSecond(2_400_000));
    assert_eq!(applied.bandwidth, Some(Hertz(6_000_000)));
    assert!(applied.bias_tee);
    assert_eq!(
        applied.device_settings,
        vec![
            DeviceSetting {
                key: "frequency_correction".into(),
                value: SettingValue::Integer(-3)
            },
            choice("direct_sampling", "normal"),
            DeviceSetting {
                key: "test_mode".into(),
                value: SettingValue::Bool(false)
            },
        ]
    );
    assert_eq!(device.status().applied, Some(applied));
    assert!(device.status().bias_tee.unwrap().enabled);
}

#[test]
fn a_refused_set_reaches_no_library_call() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    library.clear_calls();
    for rate in [500_000, 225_000, 3_200_001] {
        let mut wanted = settings();
        wanted.sample_rate = SamplesPerSecond(rate);
        assert!(matches!(
            device.configure(&wanted),
            Err(SdrHalError::OutOfRange { .. })
        ));
    }
    let mut wanted = settings();
    wanted.format = SampleFormat::Cs16;
    assert!(device.configure(&wanted).is_err());
    let mut wanted = settings();
    wanted.gain = GainMode::Overall(Decibels(30.0));
    assert!(
        device.configure(&wanted).is_err(),
        "not a value of the table"
    );
    let mut wanted = settings();
    wanted.frequency = Hertz(1_766_000_001);
    assert!(device.configure(&wanted).is_err());
    let mut wanted = settings();
    wanted.device_settings = vec![DeviceSetting {
        key: "frequency_correction".into(),
        value: SettingValue::Integer(1_001),
    }];
    assert!(device.configure(&wanted).is_err());
    let mut wanted = settings();
    wanted.device_settings = vec![DeviceSetting {
        key: "offset_tuning".into(),
        value: SettingValue::Bool(true),
    }];
    assert!(
        device.configure(&wanted).is_err(),
        "not offered on an R820T"
    );
    assert_eq!(library.calls(), Vec::<String>::new());
    assert!(device.status().last_error.is_some());
}

#[test]
fn a_library_failure_during_configure_forgets_the_applied_settings() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    library.fail_next("rtlsdr_set_sample_rate", LibCode::InvalidValue);
    let error = device.configure(&settings()).unwrap_err();
    assert!(matches!(
        error,
        SdrHalError::LibraryError {
            operation: Operation::Configure,
            code: "invalid_value",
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
fn the_sampling_input_changes_the_frequency_range_and_the_revision() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    let mut hf = settings();
    hf.frequency = Hertz(10_000_000);
    hf.device_settings = vec![choice("direct_sampling", "q_branch")];
    // The range of the input asked for applies to the whole set.
    assert_eq!(
        device.capabilities_for(&hf).frequencies.max(),
        Some(Hertz(28_800_000))
    );
    assert_eq!(
        device.capabilities().frequencies.max(),
        Some(Hertz(1_766_000_000))
    );
    library.clear_calls();
    device.configure(&hf).unwrap();
    assert_eq!(library.calls()[0], "rtlsdr_set_direct_sampling(2)");
    assert_eq!(library.calls()[1], "rtlsdr_set_center_freq(10000000)");
    assert_eq!(device.capabilities().revision, 2);
    assert_eq!(device.status().capabilities_revision, 2);
    assert_eq!(
        device.capabilities().frequencies.max(),
        Some(Hertz(28_800_000))
    );
    assert!(matches!(
        device.set_frequency(Hertz(137_100_000)),
        Err(SdrHalError::OutOfRange { .. })
    ));
    // The same input again writes nothing more.
    library.clear_calls();
    device.configure(&hf).unwrap();
    assert!(
        !library
            .calls()
            .iter()
            .any(|c| c.starts_with("rtlsdr_set_direct_sampling"))
    );
    // Back to the tuner.
    device.configure(&settings()).unwrap();
    assert_eq!(device.capabilities().revision, 3);
    assert_eq!(
        device.capabilities().frequencies.min(),
        Some(Hertz(500_000))
    );
}

#[test]
fn gain_and_agc_commands_write_the_tuner_and_the_rtl2832() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    library.clear_calls();
    let applied = device.set_gain(&GainMode::Overall(Decibels(49.6))).unwrap();
    assert_eq!(applied, GainMode::Overall(Decibels(49.6)));
    assert_eq!(
        library.calls(),
        [
            "rtlsdr_set_tuner_gain_mode(1)",
            "rtlsdr_set_tuner_gain(496)",
            "rtlsdr_set_agc_mode(0)"
        ]
    );
    for (mode, tuner_auto, rtl) in [
        ("tuner", true, 0),
        ("rtl", false, 1),
        ("tuner_rtl", true, 1),
    ] {
        library.clear_calls();
        device.set_agc(&AgcSetting::Mode(mode.into())).unwrap();
        let mut expected = vec![
            "rtlsdr_set_tuner_gain_mode(1)".to_owned(),
            "rtlsdr_set_tuner_gain(496)".to_owned(),
        ];
        if tuner_auto {
            expected.push("rtlsdr_set_tuner_gain_mode(0)".to_owned());
        }
        expected.push(format!("rtlsdr_set_agc_mode({rtl})"));
        assert_eq!(library.calls(), expected, "{mode}");
    }
    // A gain change keeps the AGC mode.
    library.clear_calls();
    device.set_gain(&GainMode::Overall(Decibels(0.0))).unwrap();
    assert_eq!(
        library.calls(),
        [
            "rtlsdr_set_tuner_gain_mode(1)",
            "rtlsdr_set_tuner_gain(0)",
            "rtlsdr_set_tuner_gain_mode(0)",
            "rtlsdr_set_agc_mode(1)"
        ]
    );
    assert_eq!(device.set_agc(&AgcSetting::Off), Ok(AgcSetting::Off));
    assert!(device.set_agc(&AgcSetting::Mode("lna".into())).is_err());
    assert!(matches!(
        device.set_gain(&GainMode::Preset {
            name: "linearity".into(),
            index: 1
        }),
        Err(SdrHalError::Unsupported { .. })
    ));
}

#[test]
fn bandwidth_follows_the_tuner_settings() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    assert!(matches!(
        device.set_bandwidth(Some(Hertz(6_000_000))),
        Err(SdrHalError::InvalidState { .. })
    ));
    device.configure(&settings()).unwrap();
    library.clear_calls();
    assert_eq!(
        device.set_bandwidth(Some(Hertz(6_000_000))),
        Ok(Some(Hertz(6_000_000)))
    );
    assert_eq!(device.set_bandwidth(None), Ok(None));
    // 7 and 8 MHz raise the IF beyond what the tuner can reach at the top of the range.
    for refused in [2_000_000, 7_000_000, 8_000_000] {
        assert!(matches!(
            device.set_bandwidth(Some(Hertz(refused))),
            Err(SdrHalError::OutOfRange { .. })
        ));
    }
    assert_eq!(
        library.calls(),
        [
            "rtlsdr_set_tuner_bandwidth(6000000)",
            "rtlsdr_set_tuner_bandwidth(0)"
        ]
    );

    library.plug(B, UnitReplies::e4000("E"));
    let mut e4000 = Driver::connect(&driver, &unit(1, Some("E"))).unwrap();
    let mut wanted = settings();
    wanted.gain = GainMode::Overall(Decibels(4.0));
    e4000.configure(&wanted).unwrap();
    assert_eq!(
        e4000.set_bandwidth(None),
        Err(SdrHalError::Unsupported {
            operation: Operation::SetBandwidth,
            feature: "bandwidth"
        })
    );
}

#[test]
fn offset_tuning_is_offered_and_written_only_off_the_r82xx_tuners() {
    let (driver, library) = driver();
    library.plug(B, UnitReplies::e4000("E"));
    let mut e4000 = Driver::connect(&driver, &unit(1, Some("E"))).unwrap();
    assert!(
        e4000
            .capabilities()
            .device_setting("offset_tuning")
            .is_some()
    );
    let mut wanted = settings();
    wanted.gain = GainMode::Overall(Decibels(4.0));
    wanted.device_settings = vec![DeviceSetting {
        key: "offset_tuning".into(),
        value: SettingValue::Bool(true),
    }];
    library.clear_calls();
    let applied = e4000.configure(&wanted).unwrap();
    assert!(
        library
            .calls()
            .contains(&"rtlsdr_set_offset_tuning(1)".to_owned())
    );
    assert!(applied.device_settings.contains(&DeviceSetting {
        key: "offset_tuning".into(),
        value: SettingValue::Bool(true)
    }));
    // The RTL-SDR Blog library switches the Bias-T of an R82xx unit instead: never called there.
    let mut r820t = connect(&driver);
    library.clear_calls();
    r820t.configure(&settings()).unwrap();
    assert!(
        !library
            .calls()
            .iter()
            .any(|c| c.starts_with("rtlsdr_set_offset_tuning"))
    );
}

#[test]
fn a_bias_tee_forced_by_the_eeprom_is_reported_on_and_cannot_be_switched_off() {
    let library = MockLibrary::default();
    library.plug(
        A,
        UnitReplies {
            eeprom_config: Ok(0xA5 & !0x02),
            ..UnitReplies::r820t("F")
        },
    );
    let driver = Arc::new(Driver::new(library.clone(), true));
    let mut device = Driver::connect(&driver, &unit(0, Some("F"))).unwrap();
    assert!(device.status().bias_tee.unwrap().enabled);
    let mut off = settings();
    off.bias_tee = false;
    assert_eq!(
        device.configure(&off),
        Err(SdrHalError::Unsupported {
            operation: Operation::Configure,
            feature: "bias_tee_off"
        })
    );
    let mut on = settings();
    on.bias_tee = true;
    device.configure(&on).unwrap();
    assert_eq!(
        device.set_bias_tee(false),
        Err(SdrHalError::Unsupported {
            operation: Operation::SetBiasTee,
            feature: "bias_tee_off"
        })
    );
    assert_eq!(device.set_bias_tee(true), Ok(true));
    // An EEPROM that cannot be read claims nothing.
    library.plug(
        B,
        UnitReplies {
            eeprom_config: Err(LibCode::Unknown(-3)),
            ..UnitReplies::r820t("G")
        },
    );
    let other = Driver::connect(&driver, &unit(1, Some("G"))).unwrap();
    assert!(!other.status().bias_tee.unwrap().enabled);
}

#[test]
fn a_unit_without_a_tuner_samples_directly_and_has_no_gain() {
    let library = MockLibrary::default();
    library.plug(A, UnitReplies::no_tuner("N"));
    let driver = Arc::new(Driver::new(library.clone(), true));
    library.clear_calls();
    let mut device = Driver::connect(&driver, &unit(0, Some("N"))).unwrap();
    assert!(
        !library
            .calls()
            .iter()
            .any(|c| c.starts_with("rtlsdr_set_tuner_gain"))
    );
    assert!(device.capabilities().gain.overall.is_none());
    let mut wanted = settings();
    wanted.frequency = Hertz(7_000_000);
    wanted.gain = GainMode::Stages(Vec::new());
    let applied = device.configure(&wanted).unwrap();
    assert_eq!(applied.gain, GainMode::Stages(Vec::new()));
    assert!(
        applied
            .device_settings
            .contains(&choice("direct_sampling", "i_branch"))
    );
    assert!(matches!(
        device.set_gain(&GainMode::Overall(Decibels(0.0))),
        Err(SdrHalError::Unsupported { .. })
    ));
}

#[test]
fn the_sample_rate_is_reported_as_the_library_applied_it() {
    let (driver, _library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    assert_eq!(
        device.set_sample_rate(SamplesPerSecond(900_001)),
        Ok(SamplesPerSecond(900_001))
    );
    assert_eq!(
        device.status().applied.map(|a| a.sample_rate),
        Some(SamplesPerSecond(900_001))
    );
    assert!(matches!(
        device.set_sample_rate(SamplesPerSecond(600_000)),
        Err(SdrHalError::OutOfRange { .. })
    ));
}

// --- Stream path --------------------------------------------------------------------------------

#[test]
fn samples_flow_from_the_callback_to_the_reader_in_order() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    library.clear_calls();
    let mut reader = device.start_stream().unwrap();
    assert_eq!(
        library.calls(),
        ["rtlsdr_reset_buffer", "rtlsdr_read_async"]
    );
    assert_eq!(reader.format(), SampleFormat::Cu8);
    assert_eq!(device.status().stream, StreamState::Streaming);
    assert_eq!(library.deliver(A, &ramp(0, 100)), Some(true));
    assert_eq!(library.deliver(A, &ramp(100, 50)), Some(true));
    let (first, info) = read(reader.as_mut(), 60).unwrap();
    assert_eq!(first.len(), 60);
    assert_eq!((first[0].i, first[0].q, first[59].i), (0, 255, 59));
    assert_eq!(info.sequence, 0);
    assert!(!info.discontinuity && info.samples_lost.is_none());
    assert!(info.received_at.is_some());
    let (rest, info) = read(reader.as_mut(), 1000).unwrap();
    assert_eq!((rest.len(), rest[0].i, info.sequence), (40, 60, 1));
    assert_eq!(info.received_at, None, "the read continues a block");
    let (next, _) = read(reader.as_mut(), 1000).unwrap();
    assert_eq!((next.len(), next[0].i), (50, 100));
    assert_eq!(
        reader.read(
            SampleBuffer::from(&mut [Cu8::default(); 4][..]),
            Duration::from_millis(20)
        ),
        Err(StreamError::Timeout)
    );
    assert_eq!(
        reader.read(SampleBuffer::from(&mut [Cs16::default(); 4][..]), TIMEOUT),
        Err(StreamError::FormatMismatch {
            expected: SampleFormat::Cu8,
            found: SampleFormat::Cs16
        })
    );
    let mut empty: [Cu8; 0] = [];
    assert_eq!(
        reader.read(SampleBuffer::from(&mut empty[..]), TIMEOUT),
        Err(StreamError::EmptyBuffer)
    );
}

#[test]
fn a_reader_waiting_on_another_thread_is_woken_by_the_callback() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    let mut reader = device.start_stream().unwrap();
    let waiting = std::thread::spawn(move || {
        let result = read(reader.as_mut(), 16).map(|(s, _)| s.len());
        (result, reader)
    });
    std::thread::sleep(Duration::from_millis(50));
    library.deliver(A, &ramp(0, 16));
    let (result, _reader) = waiting.join().unwrap();
    assert_eq!(result, Ok(16));
}

#[test]
fn a_full_ring_drops_and_counts_and_the_library_side_is_not_observable() {
    let (driver, library) = driver_with(RingSize {
        blocks: 2,
        block_samples: 64,
    });
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    let mut reader = device.start_stream().unwrap();
    for start in [0, 100, 200, 30] {
        assert_eq!(library.deliver(A, &ramp(start, 64)), Some(true));
    }
    let driver_side = counter(device.as_ref(), LossOrigin::DetectedByDriver);
    assert_eq!(
        (driver_side.events, driver_side.samples),
        (Some(2), Some(128))
    );
    assert_eq!(
        counter(device.as_ref(), LossOrigin::NotObservable),
        LossCounter::NOT_OBSERVABLE
    );
    let (a, info) = read(reader.as_mut(), 64).unwrap();
    assert_eq!((a[0].i, info.discontinuity), (0, false));
    let (b, _) = read(reader.as_mut(), 64).unwrap();
    assert_eq!(b[0].i, 100);
    // The next queued block carries the loss before it.
    library.deliver(A, &ramp(40, 64));
    let (c, info) = read(reader.as_mut(), 64).unwrap();
    assert_eq!(c[0].i, 40);
    assert!(info.discontinuity);
    assert_eq!(info.samples_lost, Some(128));
    // A buffer longer than a block spans several blocks; when the ring fills, the rest is lost.
    library.deliver(A, &ramp(0, 200));
    let driver_side = counter(device.as_ref(), LossOrigin::DetectedByDriver);
    assert_eq!(
        (driver_side.events, driver_side.samples),
        (Some(3), Some(128 + 72))
    );
}

#[test]
fn stop_stream_ends_the_reader_and_joins_the_stream_thread() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.deliver(A, &ramp(0, 10));
    library.clear_calls();
    device.stop_stream().unwrap();
    assert_eq!(library.calls(), ["rtlsdr_cancel_async"]);
    assert!(!library.is_streaming(A));
    assert_eq!(read(reader.as_mut(), 10).err(), Some(StreamError::Stopped));
    assert_eq!(device.status().stream, StreamState::Stopped);
    device.stop_stream().unwrap();
    // A new stream starts its sequence at 0.
    let mut reader = device.start_stream().unwrap();
    library.deliver(A, &ramp(0, 10));
    assert_eq!(read(reader.as_mut(), 10).unwrap().1.sequence, 0);
    assert!(matches!(
        device.start_stream().err(),
        Some(SdrHalError::InvalidState { .. })
    ));
}

#[test]
fn settings_while_streaming_follow_the_declared_changes() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    let _reader = device.start_stream().unwrap();
    assert!(device.set_frequency(Hertz(137_900_000)).is_ok());
    assert!(device.set_bias_tee(true).is_ok());
    assert!(device.set_agc(&AgcSetting::Mode("rtl".into())).is_ok());
    assert!(device.set_gain(&GainMode::Overall(Decibels(0.0))).is_ok());
    assert!(matches!(
        device.set_sample_rate(SamplesPerSecond(1_024_000)),
        Err(SdrHalError::InvalidState { .. })
    ));
    assert!(matches!(
        device.set_bandwidth(Some(Hertz(6_000_000))),
        Err(SdrHalError::InvalidState { .. })
    ));
    assert!(matches!(
        device.configure(&settings()),
        Err(SdrHalError::InvalidState { .. })
    ));
    assert!(library.is_streaming(A));
}

#[test]
fn dropping_the_reader_stops_the_stream() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    let reader = device.start_stream().unwrap();
    drop(reader);
    assert_eq!(device.status().stream, StreamState::Stopped);
    // The next buffer cancels the read loop.
    assert_eq!(library.deliver(A, &ramp(0, 10)), Some(false));
    assert!(!library.is_streaming(A));
    // The device completes the stop before a new stream.
    library.clear_calls();
    let _reader = device.start_stream().unwrap();
    assert_eq!(
        library.calls(),
        [
            "rtlsdr_cancel_async",
            "rtlsdr_reset_buffer",
            "rtlsdr_read_async"
        ]
    );
}

#[test]
fn dropping_or_disconnecting_the_device_releases_everything() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.clear_calls();
    drop(device);
    assert_eq!(library.calls(), ["rtlsdr_cancel_async", "rtlsdr_close"]);
    assert!(!library.is_open(A));
    assert_eq!(read(reader.as_mut(), 10).err(), Some(StreamError::Stopped));
    // Reopening works; disconnect is idempotent.
    let mut device = connect(&driver);
    device.disconnect().unwrap();
    device.disconnect().unwrap();
    assert_eq!(device.status().connection, ConnectionState::Closed);
    assert!(matches!(
        device.configure(&settings()),
        Err(SdrHalError::InvalidState { .. })
    ));
    assert!(!library.is_open(A));
    assert!(Driver::connect(&driver, &unit(0, Some("00000001"))).is_ok());
}

#[test]
fn removal_while_streaming_becomes_disconnected() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.unplug(A);
    assert_eq!(
        read(reader.as_mut(), 10).err(),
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
    assert!(!library.is_open(A));
    assert_eq!(
        Driver::connect(&driver, &unit(0, Some("00000001"))).err(),
        Some(SdrHalError::DeviceNotFound)
    );
}

#[test]
fn a_unit_reported_gone_by_a_control_call_is_disconnected() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    library.fail_next("rtlsdr_set_center_freq", LibCode::NoDevice);
    assert_eq!(
        device.set_frequency(Hertz(137_000_000)),
        Err(SdrHalError::Disconnected)
    );
    assert_eq!(device.status().connection, ConnectionState::Lost);
}

#[test]
fn a_callback_fault_ends_the_reader_with_fault() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.panic_in_callback(A);
    assert_eq!(read(reader.as_mut(), 10).err(), Some(StreamError::Fault));
    assert_eq!(device.status().stream, StreamState::Stopped);
    // A new stream can be started after the fault.
    assert!(device.start_stream().is_ok());
}

#[test]
fn a_failed_start_releases_the_stream() {
    let (driver, library) = driver();
    let mut device = connect(&driver);
    device.configure(&settings()).unwrap();
    library.fail_next("rtlsdr_read_async", LibCode::Thread);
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

#[test]
fn the_declared_capabilities_are_well_formed_for_each_tuner() {
    let library = MockLibrary::default();
    library.plug(A, UnitReplies::r820t("R"));
    library.plug(B, UnitReplies::e4000("E"));
    library.plug(3, UnitReplies::no_tuner("N"));
    let driver = Arc::new(Driver::new(library, true));
    for (index, serial) in [(0, "R"), (1, "E"), (2, "N")] {
        let device = Driver::connect(&driver, &unit(index, Some(serial))).unwrap();
        assert_eq!(
            crate::contract::check_capabilities(device.capabilities()),
            Vec::<String>::new(),
            "{serial}"
        );
        assert!(matches!(
            device.capabilities().sample_rates,
            ValueSet::Ranges(ref r) if r.len() == 2
        ));
    }
}

// --- Contract suite ---------------------------------------------------------------------------

#[cfg(feature = "test-support")]
mod suite {
    use std::sync::{Arc, OnceLock};
    use std::time::Duration;

    use super::super::Driver;
    use super::super::mock::{Auto, MockLibrary, UnitReplies};
    use crate::contract::{Device, DeviceDescriptor, DriverEntryPoint};
    use crate::error::SdrHalError;
    use crate::testing::{ContractTarget, run_contract_suite};

    fn driver() -> &'static Arc<Driver<MockLibrary>> {
        static DRIVER: OnceLock<Arc<Driver<MockLibrary>>> = OnceLock::new();
        DRIVER.get_or_init(|| {
            let library = MockLibrary::default();
            let auto = Some(Auto {
                samples: 8_192,
                interval: Duration::from_millis(1),
            });
            for (id, replies) in [
                (1, UnitReplies::r820t("R820T")),
                (2, UnitReplies::e4000("E4000")),
                (3, UnitReplies::no_tuner("NONE")),
            ] {
                library.plug(id, replies);
                library.set_auto(id, auto);
            }
            Arc::new(Driver::new(library, true))
        })
    }

    #[allow(clippy::unnecessary_wraps)] // the signature is the contract's `DiscoverFn`
    fn discover() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        Ok(driver().discover())
    }

    fn connect(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        Driver::connect(driver(), descriptor)
    }

    fn run(serial: &str, name: &str) {
        let entry = DriverEntryPoint::new(discover, connect).validated();
        let descriptor = discover()
            .unwrap()
            .into_iter()
            .find(|d| d.serial.as_deref() == Some(serial))
            .unwrap();
        let report = run_contract_suite(&ContractTarget::new(name, entry, &descriptor));
        assert!(report.passed(), "{report}");
    }

    #[test]
    fn the_driver_passes_the_contract_suite_with_an_r820t_unit() {
        run("R820T", "rtlsdr R820T (mock library)");
    }

    #[test]
    fn the_driver_passes_the_contract_suite_with_an_e4000_unit() {
        run("E4000", "rtlsdr E4000 (mock library)");
    }

    #[test]
    fn the_driver_passes_the_contract_suite_with_a_unit_without_a_tuner() {
        run("NONE", "rtlsdr without tuner (mock library)");
    }
}

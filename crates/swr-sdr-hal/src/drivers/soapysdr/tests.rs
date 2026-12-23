// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the SoapySDR driver against the mock library: Discovery and Connect, read-back of
//! applied values, the stream path with its loss counters, the ends of a stream, and the contract
//! suite.

use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_core::{Cs16, SampleFormat};

use super::Driver;
use super::capabilities::Answers;
use super::capabilities::tests::{minimal_module, rtlsdr_module};
use super::library::{LibCode, SettingInfo};
use super::mock::{Feed, MockLibrary, args_of};
use crate::contract::{
    AgcSetting, BiasTeeOrigin, ConnectionState, Decibels, Device, DeviceDescriptor, DeviceSettings,
    GainLevel, GainMode, Hertz, LossOrigin, Operation, ReadInfo, SampleBuffer, SamplesPerSecond,
    StageGain, StreamError, StreamReader, StreamState,
};
use crate::error::SdrHalError;

const TIMEOUT: Duration = Duration::from_secs(10);
const RTL: [(&str, &str); 4] = [
    ("driver", "rtlsdr"),
    ("label", "Generic RTL2832U OEM :: 00000020"),
    ("product", "Blog V3"),
    ("serial", "00000020"),
];

type TestDriver = Arc<Driver<MockLibrary>>;

fn driver_of(answers: Answers) -> (TestDriver, MockLibrary) {
    let library = MockLibrary::with(&RTL, answers);
    (Arc::new(Driver::new(library.clone())), library)
}

fn only_unit(driver: &TestDriver) -> DeviceDescriptor {
    let mut found = driver.discover().unwrap();
    assert_eq!(found.len(), 1);
    found.remove(0)
}

fn connect(driver: &TestDriver) -> Box<dyn Device> {
    Driver::connect(driver, &only_unit(driver)).expect("the mock unit opens")
}

fn stages(level: f32) -> GainMode {
    GainMode::Stages(vec![StageGain {
        stage: "tuner".into(),
        level: GainLevel::Decibels(Decibels(level)),
    }])
}

fn settings(format: SampleFormat) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: SamplesPerSecond(2_400_000),
        bandwidth: None,
        gain: stages(20.0),
        agc: AgcSetting::Off,
        bias_tee: false,
        format,
        device_settings: Vec::new(),
    }
}

fn streaming() -> (Box<dyn Device>, Box<dyn StreamReader>, MockLibrary) {
    let (driver, library) = driver_of(rtlsdr_module());
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let reader = device.start_stream().unwrap();
    (device, reader, library)
}

fn read(reader: &mut dyn StreamReader, len: usize) -> Result<(Vec<i16>, ReadInfo), StreamError> {
    let mut buffer = vec![Cs16::default(); len];
    let info = reader.read(SampleBuffer::from(&mut buffer[..]), TIMEOUT)?;
    buffer.truncate(info.samples);
    Ok((buffer.iter().map(|s| s.i).collect(), info))
}

fn loss(device: &dyn Device, origin: LossOrigin) -> (Option<u64>, Option<u64>) {
    let status = device.status();
    let counter = status.sample_loss.iter().find(|c| c.origin == origin);
    let counter = counter.expect("counter of the origin");
    (counter.events, counter.samples)
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(1));
    }
}

// --- Discovery and Connect ---------------------------------------------------------------------

#[test]
fn discovery_opens_nothing_and_reports_an_open_unit_its_module_leaves_out() {
    let (driver, library) = driver_of(rtlsdr_module());
    let unit = only_unit(&driver);
    assert!(library.calls().is_empty());
    let mut device = Driver::connect(&driver, &unit).unwrap();
    library.list(Vec::new());
    assert_eq!(only_unit(&driver), unit);
    device.disconnect().unwrap();
    assert_eq!(driver.discover(), Ok(Vec::new()));
}

#[test]
fn discovery_failures_are_mapped() {
    let (driver, library) = driver_of(rtlsdr_module());
    library.fail_next("enumerate", LibCode::AbiMismatch);
    assert_eq!(driver.discover(), Err(SdrHalError::DriverUnavailable));
    library.fail_next("enumerate", LibCode::CallFailed);
    assert!(matches!(
        driver.discover(),
        Err(SdrHalError::LibraryError {
            operation: Operation::Discovery,
            code: "call_failed",
            ..
        })
    ));
}

#[test]
fn connect_switches_power_and_agc_off_and_gains_down() {
    let mut answers = rtlsdr_module();
    answers.settings.push(SettingInfo {
        key: "bias_tx".into(),
        is_bool: true,
        channel: false,
    });
    let (driver, library) = driver_of(answers);
    let device = connect(&driver);
    assert_eq!(
        library.calls(),
        [
            "make(00000020)",
            "writeSetting(biastee=false)",
            "writeSetting(bias_tx=false)",
            "setGainMode(false)",
            "setGainElement(TUNER=0)",
        ]
    );
    let status = device.status();
    assert_eq!(status.connection, ConnectionState::Connected);
    assert_eq!(status.applied, None);
    let bias = status.bias_tee.unwrap();
    assert_eq!(
        (bias.enabled, bias.origin),
        (false, BiasTeeOrigin::LastCommanded)
    );
    assert_eq!(loss(device.as_ref(), LossOrigin::ReportedByLibrary).1, None);
}

#[test]
fn a_unit_is_opened_once_and_released_on_every_failure() {
    let (driver, library) = driver_of(rtlsdr_module());
    let unit = only_unit(&driver);
    let device = Driver::connect(&driver, &unit).unwrap();
    assert_eq!(
        Driver::connect(&driver, &unit).err(),
        Some(SdrHalError::DeviceBusy)
    );
    assert_eq!(library.held(), (1, 0));
    drop(device);
    for call in ["make", "getFrequencyRange", "writeSetting", "setGainMode"] {
        library.fail_next(call, LibCode::CallFailed);
        assert!(matches!(
            Driver::connect(&driver, &unit).err(),
            Some(SdrHalError::LibraryError {
                operation: Operation::Connect,
                ..
            })
        ));
        assert_eq!(library.held(), (0, 0), "{call}");
    }
    library.set_channels(0);
    assert!(matches!(
        Driver::connect(&driver, &unit).err(),
        Some(SdrHalError::LibraryError {
            code: "no_receive_channel",
            ..
        })
    ));
    library.set_channels(1);
    drop(Driver::connect(&driver, &unit).unwrap());
    library.unplug();
    assert_eq!(
        Driver::connect(&driver, &unit).err(),
        Some(SdrHalError::DeviceNotFound)
    );
}

// --- Control -----------------------------------------------------------------------------------

#[test]
fn configure_writes_every_setting_and_reports_what_the_module_uses() {
    let (driver, library) = driver_of(rtlsdr_module());
    let mut device = connect(&driver);
    library.clear_calls();
    library.fix("getFrequency", 137_100_050.0);
    library.fix("getGainElement", 19.7);
    let mut wanted = settings(SampleFormat::Cf32);
    wanted.bandwidth = Some(Hertz(1_000_000));
    wanted.bias_tee = true;
    let applied = device.configure(&wanted).unwrap();
    assert_eq!(
        library.calls(),
        [
            "setSampleRate(2400000)",
            "setBandwidth(1000000)",
            "setFrequency(137100000)",
            "setGainMode(false)",
            "setGainElement(TUNER=20)",
            "writeSetting(biastee=true)",
        ]
    );
    assert_eq!(applied.frequency, Hertz(137_100_050));
    assert_eq!(applied.gain, stages(19.7));
    assert!(applied.bias_tee);
    assert_eq!(device.status().applied, Some(applied));
    // "The driver chooses" gives back the bandwidth the module was opened with (0 here).
    library.clear_calls();
    assert_eq!(device.set_bandwidth(None), Ok(None));
    assert_eq!(library.calls(), ["setBandwidth(0)"]);
}

#[test]
fn a_command_the_module_ignores_is_a_failure() {
    let (driver, library) = driver_of(rtlsdr_module());
    let mut device = connect(&driver);
    library.fix("getSampleRate", 0.0);
    assert!(matches!(
        device.configure(&settings(SampleFormat::Cs16)),
        Err(SdrHalError::LibraryError {
            operation: Operation::Configure,
            code: "invalid_reply",
            ..
        })
    ));
    assert_eq!(device.status().applied, None);
    // Rounding outside the declared set is reported as the commanded value.
    library.fix("getSampleRate", 3_200_000.4);
    let mut wanted = settings(SampleFormat::Cs16);
    wanted.sample_rate = SamplesPerSecond(3_200_000);
    assert_eq!(
        device.configure(&wanted).unwrap().sample_rate,
        wanted.sample_rate
    );
}

#[test]
fn the_manual_gain_is_written_again_around_the_agc() {
    let (driver, library) = driver_of(rtlsdr_module());
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    library.clear_calls();
    let auto = AgcSetting::Mode("auto".into());
    assert_eq!(device.set_agc(&auto), Ok(auto));
    let written = [
        "setGainMode(false)",
        "setGainElement(TUNER=20)",
        "setGainMode(true)",
    ];
    assert_eq!(library.calls(), written);
    library.clear_calls();
    device.set_agc(&AgcSetting::Off).unwrap();
    assert_eq!(library.calls(), written[..2]);
    let overall = GainMode::Overall(Decibels(30.0));
    assert_eq!(device.set_gain(&overall), Ok(overall));
    assert!(library.calls().contains(&"setGain(30)".to_owned()));
}

#[test]
fn a_bias_tee_command_that_fails_is_not_reported_as_applied() {
    let (driver, library) = driver_of(rtlsdr_module());
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    library.fail_next("writeSetting", LibCode::CallFailed);
    assert!(device.set_bias_tee(true).is_err());
    assert!(!device.status().bias_tee.unwrap().enabled);
    assert_eq!(device.set_bias_tee(true), Ok(true));
    assert!(device.status().bias_tee.unwrap().enabled);
}

// --- Stream ------------------------------------------------------------------------------------

#[test]
fn samples_arrive_in_order_across_reads_of_any_size() {
    let (_device, mut reader, library) = streaming();
    library.feed(Feed::Samples(vec![1, 2, 3, 4, 5], false));
    library.feed(Feed::Samples(vec![6, 7], false));
    let (values, first) = read(reader.as_mut(), 3).unwrap();
    assert_eq!(values, [1, 2, 3]);
    assert!(first.received_at.is_some());
    assert_eq!(read(reader.as_mut(), 9).unwrap().0, [4, 5]);
    let (values, last) = read(reader.as_mut(), 9).unwrap();
    assert_eq!(values, [6, 7]);
    assert_eq!((last.sequence, last.discontinuity), (2, false));
}

#[test]
fn a_loss_the_library_reports_is_a_discontinuity_without_a_count() {
    let (device, mut reader, library) = streaming();
    library.feed(Feed::Samples(vec![1], true));
    library.feed(Feed::Samples(vec![2], false));
    library.feed(Feed::Overflow);
    library.feed(Feed::Corruption);
    library.feed(Feed::Samples(vec![3], false));
    library.feed(Feed::Samples(vec![4], false));
    let mut seen = Vec::new();
    for _ in 0..4 {
        let (_, info) = read(reader.as_mut(), 1).unwrap();
        assert_eq!(info.samples_lost, None);
        seen.push(info.discontinuity);
    }
    assert_eq!(seen, [false, true, true, false]);
    assert_eq!(
        loss(device.as_ref(), LossOrigin::ReportedByLibrary),
        (Some(3), None)
    );
    assert_eq!(
        loss(device.as_ref(), LossOrigin::DetectedByDriver),
        (Some(0), Some(0))
    );
}

#[test]
fn a_full_ring_drops_and_counts_without_stopping_the_library() {
    let (driver, library) = driver_of(rtlsdr_module());
    library.set_mtu(Some(65_536)); // 16 blocks
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    for value in 0..19 {
        library.feed(Feed::Samples(vec![value; 10], false));
    }
    wait_until("three reads dropped", || {
        loss(device.as_ref(), LossOrigin::DetectedByDriver) == (Some(3), Some(30))
    });
    for value in 0..16 {
        assert_eq!(read(reader.as_mut(), 10).unwrap().0[0], value);
    }
    library.feed(Feed::Samples(vec![99], false));
    let (values, info) = read(reader.as_mut(), 10).unwrap();
    assert_eq!(values, [99]);
    assert_eq!((info.discontinuity, info.samples_lost), (true, Some(30)));
}

#[test]
fn signed_bytes_are_converted() {
    let (driver, library) = driver_of(minimal_module());
    let mut device = connect(&driver);
    let wanted = DeviceSettings {
        frequency: Hertz(1_500_000),
        sample_rate: SamplesPerSecond(48_000),
        gain: GainMode::Stages(Vec::new()),
        ..settings(SampleFormat::Cs16)
    };
    device.configure(&wanted).unwrap();
    let mut reader = device.start_stream().unwrap();
    assert!(library.calls().contains(&"setupStream(CS8)".to_owned()));
    library.feed(Feed::Samples(vec![-128, 0, 127], false));
    assert_eq!(read(reader.as_mut(), 3).unwrap().0, [-32_768, 0, 127 * 256]);
}

#[test]
fn stop_closes_the_stream_and_the_unit_streams_again() {
    let (mut device, mut reader, library) = streaming();
    assert_eq!(library.held(), (1, 1));
    device.stop_stream().unwrap();
    assert_eq!(library.held(), (1, 0));
    assert_eq!(read(reader.as_mut(), 1).err(), Some(StreamError::Stopped));
    assert_eq!(device.status().stream, StreamState::Stopped);
    // A dropped reader closes the stream too, without a call to the device.
    drop(device.start_stream().unwrap());
    wait_until("the stream is closed", || library.held() == (1, 0));
    let _reader = device.start_stream().unwrap();
    device.disconnect().unwrap();
    assert_eq!(library.held(), (0, 0));
}

#[test]
fn a_stream_that_does_not_start_leaves_nothing_open() {
    let (driver, library) = driver_of(rtlsdr_module());
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    for call in ["setupStream", "activateStream"] {
        library.fail_next(call, LibCode::NotSupported);
        assert!(device.start_stream().is_err());
        assert_eq!(library.held(), (1, 0), "{call}");
    }
    assert!(device.start_stream().is_ok());
}

#[test]
fn an_unplugged_unit_is_lost_and_found_again_only_when_listed() {
    let (driver, library) = driver_of(rtlsdr_module());
    let unit = only_unit(&driver);
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    library.unplug();
    assert_eq!(
        read(reader.as_mut(), 1).err(),
        Some(StreamError::Disconnected)
    );
    let status = device.status();
    assert_eq!(status.connection, ConnectionState::Lost);
    assert_eq!(status.last_error, Some(SdrHalError::Disconnected));
    assert_eq!(
        device.set_frequency(Hertz(100_000_000)),
        Err(SdrHalError::Disconnected)
    );
    assert_eq!(driver.discover(), Ok(Vec::new()));
    assert_eq!(device.disconnect(), Ok(()));
    library.list(vec![args_of(&RTL)]);
    assert_eq!(only_unit(&driver), unit);
}

#[test]
fn a_silent_stream_is_taken_for_a_lost_unit() {
    let library = MockLibrary::with(&RTL, rtlsdr_module());
    let driver = Arc::new(Driver::with_silence_limit(
        library.clone(),
        Duration::from_millis(300),
    ));
    let mut device = connect(&driver);
    device.configure(&settings(SampleFormat::Cs16)).unwrap();
    let mut reader = device.start_stream().unwrap();
    assert_eq!(
        read(reader.as_mut(), 1).err(),
        Some(StreamError::Disconnected)
    );
    assert_eq!(device.status().connection, ConnectionState::Lost);
}

#[test]
fn a_failure_of_the_library_or_of_the_thread_is_a_fault_with_its_cause() {
    for (feed, code) in [
        (Feed::Fail(LibCode::NotSupported), "not_supported_by_module"),
        (Feed::Panic, "invalid_reply"),
    ] {
        let (mut device, mut reader, library) = streaming();
        library.feed(feed);
        assert_eq!(read(reader.as_mut(), 1).err(), Some(StreamError::Fault));
        let has_cause = |device: &dyn Device| {
            matches!(
                device.status().last_error,
                Some(SdrHalError::LibraryError {
                    operation: Operation::ReadSamples,
                    code: found,
                    ..
                }) if found == code
            )
        };
        assert!(has_cause(device.as_ref()));
        assert_eq!(device.status().connection, ConnectionState::Connected);
        // The unit is still there: a new stream starts, and the cause stays in the status.
        let _reader = device.start_stream().unwrap();
        assert!(has_cause(device.as_ref()));
        assert_eq!(library.held(), (1, 1));
    }
}

// --- Contract suite ------------------------------------------------------------------------------

#[cfg(feature = "test-support")]
mod suite {
    use std::sync::OnceLock;

    use super::*;
    use crate::contract::{ConnectFn, DiscoverFn, DriverEntryPoint};
    use crate::testing::{ContractTarget, run_contract_suite};

    fn produce(answers: Answers) -> TestDriver {
        let (driver, library) = driver_of(answers);
        library.set_auto(Some((4_096, Duration::from_millis(1))));
        driver
    }

    fn rtl() -> &'static TestDriver {
        static DRIVER: OnceLock<TestDriver> = OnceLock::new();
        DRIVER.get_or_init(|| produce(rtlsdr_module()))
    }
    fn minimal() -> &'static TestDriver {
        static DRIVER: OnceLock<TestDriver> = OnceLock::new();
        DRIVER.get_or_init(|| produce(minimal_module()))
    }

    fn discover_rtl() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        rtl().discover()
    }
    fn connect_rtl(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        Driver::connect(rtl(), descriptor)
    }
    fn discover_minimal() -> Result<Vec<DeviceDescriptor>, SdrHalError> {
        minimal().discover()
    }
    fn connect_minimal(descriptor: &DeviceDescriptor) -> Result<Box<dyn Device>, SdrHalError> {
        Driver::connect(minimal(), descriptor)
    }

    fn run(name: &str, discover: DiscoverFn, connect: ConnectFn) {
        let entry = DriverEntryPoint::new(discover, connect).validated();
        let descriptor = discover().unwrap().remove(0);
        let report = run_contract_suite(&ContractTarget::new(name, entry, &descriptor));
        assert!(report.passed(), "{report}");
    }

    #[test]
    fn the_driver_passes_the_contract_suite_with_an_rtlsdr_module() {
        run("soapysdr rtlsdr (mock library)", discover_rtl, connect_rtl);
    }

    #[test]
    fn the_driver_passes_the_contract_suite_with_a_minimal_module() {
        run(
            "soapysdr minimal (mock library)",
            discover_minimal,
            connect_minimal,
        );
    }
}

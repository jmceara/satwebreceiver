// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the `rtl_tcp` driver: capabilities per greeting, and the device against the scriptable
//! test server on loopback (commands on the wire, stream, failures at Connect and while
//! connected). The contract suite runs in `tests/contract_rtltcp.rs`.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::Duration;

use swr_core::{Cu8, SampleFormat};

use super::capabilities::{GainTable, R82XX_GAINS, ServerFacts, build};
use super::protocol::{COMMAND_BYTES, Command, Greeting, Tuner};
use super::{ENTRY_POINT, MANUFACTURER, connect_remote};
use crate::contract::{
    AgcSetting, BiasTeeSupport, ConnectionState, Decibels, DeviceSetting, DeviceSettings,
    GainLevel, GainMode, GainScale, Hertz, LossOrigin, RemoteEndpoint, SampleBuffer,
    SamplesPerSecond, SettingValue, StageGain, StreamError, StreamState, check_capabilities,
};
use crate::error::SdrHalError;
use crate::registry::DriverId;
use crate::testing::net_server::{ServerScript, TestServer};

const LIMIT: Duration = Duration::from_secs(10);

fn facts(tuner: Tuner, gain_count: u32, bias_tee: bool) -> ServerFacts {
    let options = if bias_tee {
        vec![DeviceSetting {
            key: "rtltcp.biasTeeFork".into(),
            value: SettingValue::Bool(true),
        }]
    } else {
        Vec::new()
    };
    ServerFacts::new(Greeting { tuner, gain_count }, &options)
}

#[test]
fn each_known_tuner_gets_its_table_when_the_gain_count_matches() {
    for (tuner, count, lowest, highest) in [
        (Tuner::E4000, 14, -1.0, 42.0),
        (Tuner::Fc0012, 5, -9.9, 19.2),
        (Tuner::Fc0013, 23, -9.9, 19.7),
        (Tuner::R820t, 29, 0.0, 49.6),
        (Tuner::R828d, 29, 0.0, 49.6),
    ] {
        let facts = facts(tuner, count, false);
        let caps = build(&facts, facts.initial_input(), 1);
        assert_eq!(check_capabilities(&caps), Vec::<String>::new(), "{tuner:?}");
        let overall = caps.gain.overall.as_ref().unwrap();
        assert_eq!(overall.min(), Some(Decibels(lowest)), "{tuner:?}");
        assert_eq!(overall.max(), Some(Decibels(highest)), "{tuner:?}");
        assert_eq!(caps.gain.stages, []);
        assert_eq!(caps.agc_modes, ["tuner", "rtl", "tuner_rtl"]);
        assert_eq!(caps.bandwidths, None, "rtl_tcp has no bandwidth command");
        assert_eq!(caps.bias_tee, BiasTeeSupport::Unsupported);
        assert_eq!(caps.formats.len(), 1);
        assert_eq!(caps.formats[0].format, SampleFormat::Cu8);
    }
    assert_eq!(R82XX_GAINS.len(), 29);
}

#[test]
fn an_unknown_table_or_a_count_that_differs_gives_gain_indices_only() {
    for (tuner, count) in [
        (Tuner::R820t, 30),
        (Tuner::E4000, 29),
        (Tuner::Other(9), 10),
    ] {
        let facts = facts(tuner, count, false);
        assert_eq!(facts.gain_table(), GainTable::Index(count), "{tuner:?}");
        let caps = build(&facts, facts.initial_input(), 1);
        assert_eq!(check_capabilities(&caps), Vec::<String>::new());
        assert_eq!(caps.gain.overall, None);
        assert_eq!(caps.gain.stages.len(), 1);
        assert_eq!(caps.gain.stages[0].name, "tuner");
        assert_eq!(
            caps.gain.stages[0].scale,
            GainScale::Index { max: count - 1 }
        );
    }
    // Placeholder tables and fewer than two values: no gain, only the RTL2832's AGC.
    for (tuner, count) in [
        (Tuner::Fc2580, 1),
        (Tuner::Fc2580, 8),
        (Tuner::Unknown, 1),
        (Tuner::Unknown, 12),
        (Tuner::Other(9), 1),
        (Tuner::R820t, 0),
    ] {
        let facts = facts(tuner, count, false);
        assert_eq!(facts.gain_table(), GainTable::None, "{tuner:?} {count}");
        let caps = build(&facts, facts.initial_input(), 1);
        assert_eq!(check_capabilities(&caps), Vec::<String>::new());
        assert_eq!(caps.agc_modes, ["rtl"]);
    }
}

#[test]
fn frequencies_follow_the_tuner_and_the_sampling_input() {
    let r820t = facts(Tuner::R820t, 29, false);
    let caps = build(&r820t, r820t.initial_input(), 1);
    assert_eq!(caps.frequencies.min(), Some(Hertz(500_000)));
    assert_eq!(caps.frequencies.max(), Some(Hertz(1_766_000_000)));
    assert!(caps.device_setting("offset_tuning").is_none());
    let none = facts(Tuner::Unknown, 0, false);
    let caps = build(&none, none.initial_input(), 1);
    assert_eq!(caps.frequencies.max(), Some(Hertz(28_800_000)));
    let e4000 = facts(Tuner::E4000, 14, false);
    let caps = build(&e4000, e4000.initial_input(), 1);
    assert_eq!(caps.frequencies.max(), Some(Hertz(u64::from(u32::MAX))));
    assert!(caps.device_setting("offset_tuning").is_some());
    assert!(caps.sample_rates.contains(SamplesPerSecond(2_400_000)));
    assert!(!caps.sample_rates.contains(SamplesPerSecond(500_000)));
}

#[test]
fn the_bias_tee_is_supported_only_when_the_operator_declares_it() {
    let declared = facts(Tuner::R820t, 29, true);
    let caps = build(&declared, declared.initial_input(), 1);
    assert!(matches!(
        caps.bias_tee,
        BiasTeeSupport::Supported {
            readback: false,
            ..
        }
    ));
    let other = ServerFacts::new(
        Greeting {
            tuner: Tuner::R820t,
            gain_count: 29,
        },
        &[DeviceSetting {
            key: "rtltcp.biasTeeFork".into(),
            value: SettingValue::Bool(false),
        }],
    );
    assert!(!other.bias_tee_declared);
}

// --- The device against the test server ---

fn greeting(tuner: u32, gains: u32) -> Vec<u8> {
    Greeting {
        tuner: Tuner::from_code(tuner),
        gain_count: gains,
    }
    .encode()
    .to_vec()
}

fn endpoint(id: &str, server: &TestServer) -> RemoteEndpoint {
    let mut endpoint = RemoteEndpoint::new(id, DriverId::RtlTcp, "127.0.0.1", server.port());
    endpoint.connect_timeout = Duration::from_millis(600);
    endpoint.inactivity_timeout = Duration::from_millis(500);
    endpoint
}

fn r820t_server() -> TestServer {
    TestServer::start(ServerScript {
        greeting: greeting(5, 29),
        rate: Some(1_000_000),
        chunk_bytes: 4096,
        ..ServerScript::default()
    })
    .unwrap()
}

/// The commands the server received, decoded.
fn commands(server: &TestServer) -> Vec<(u8, u32)> {
    server
        .received()
        .as_chunks::<COMMAND_BYTES>()
        .0
        .iter()
        .map(|c| (c[0], u32::from_be_bytes([c[1], c[2], c[3], c[4]])))
        .collect()
}

fn wait_commands(server: &TestServer, count: usize) -> Vec<(u8, u32)> {
    assert!(
        server.wait_until(LIMIT, |s| s.received().len() >= count * COMMAND_BYTES),
        "{:?}",
        commands(server)
    );
    commands(server)
}

fn settings(frequency: u64, gain: GainMode) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(frequency),
        sample_rate: SamplesPerSecond(2_048_000),
        bandwidth: None,
        gain,
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cu8,
        device_settings: vec![DeviceSetting {
            key: "frequency_correction".into(),
            value: SettingValue::Integer(-3),
        }],
    }
}

fn code(command: Command) -> (u8, u32) {
    (command.code(), command.parameter())
}

#[test]
fn the_entry_point_is_remote() {
    let entry = ENTRY_POINT.unwrap();
    assert!(entry.is_remote());
    assert_eq!(entry.discover(), Ok(Vec::new()));
}

#[test]
fn connect_reads_the_greeting_and_puts_the_server_in_a_known_state() {
    let server = r820t_server();
    let device = connect_remote(&endpoint("known-state", &server)).unwrap();
    let descriptor = device.descriptor();
    assert_eq!(descriptor.driver, DriverId::RtlTcp);
    assert_eq!(descriptor.manufacturer, MANUFACTURER);
    assert_eq!(descriptor.model, "R820T tuner, 29 gain values");
    assert_eq!(descriptor.serial, None);
    assert_eq!(descriptor.path, format!("127.0.0.1:{}", server.port()));
    assert_eq!(
        wait_commands(&server, 4),
        [
            code(Command::TestMode(false)),
            code(Command::RtlAgc(false)),
            code(Command::ManualGain(true)),
            code(Command::Gain(0)),
        ]
    );
    let status = device.status();
    assert_eq!(status.connection, ConnectionState::Connected);
    assert_eq!(status.bias_tee, None);
    assert_eq!(status.sample_loss[0].origin, LossOrigin::NotObservable);
    assert_eq!(status.sample_loss[1].origin, LossOrigin::DetectedByDriver);
}

#[test]
fn configure_and_setters_send_their_commands() {
    let server = r820t_server();
    let mut remote = endpoint("commands", &server);
    remote.options.push(DeviceSetting {
        key: "rtltcp.biasTeeFork".into(),
        value: SettingValue::Bool(true),
    });
    let mut device = connect_remote(&remote).unwrap();
    // Test mode, RTL AGC, manual gain, lowest gain and the Bias-T off.
    wait_commands(&server, 5);
    let applied = device
        .configure(&settings(137_100_000, GainMode::Overall(Decibels(49.6))))
        .unwrap();
    assert_eq!(applied.gain, GainMode::Overall(Decibels(49.6)));
    device.set_frequency(Hertz(137_912_500)).unwrap();
    device
        .set_agc(&AgcSetting::Mode("tuner_rtl".into()))
        .unwrap();
    assert!(device.set_bias_tee(true).unwrap());
    assert_eq!(
        device.set_bandwidth(None).map_err(|e| e.code()),
        Err("sdr.unsupported")
    );
    let all = wait_commands(&server, 5 + 8 + 1 + 4 + 1);
    assert_eq!(
        all[5..],
        [
            code(Command::Frequency(137_100_000)),
            code(Command::SampleRate(2_048_000)),
            code(Command::FrequencyCorrection(-3)),
            code(Command::ManualGain(true)),
            code(Command::Gain(496)),
            code(Command::RtlAgc(false)),
            code(Command::BiasTee(false)),
            code(Command::TestMode(false)),
            // set_frequency
            code(Command::Frequency(137_912_500)),
            // set_agc: the gain again, then both AGCs.
            code(Command::ManualGain(true)),
            code(Command::Gain(496)),
            code(Command::ManualGain(false)),
            code(Command::RtlAgc(true)),
            // set_bias_tee
            code(Command::BiasTee(true)),
        ]
    );
    let status = device.status();
    assert!(status.bias_tee.unwrap().enabled);
}

#[test]
fn a_server_without_a_known_table_takes_gain_indices() {
    let server = TestServer::start(ServerScript {
        greeting: greeting(9, 10),
        rate: Some(1_000_000),
        ..ServerScript::default()
    })
    .unwrap();
    let mut device = connect_remote(&endpoint("indices", &server)).unwrap();
    assert_eq!(device.descriptor().model, "tuner type 9, 10 gain values");
    let gain = GainMode::Stages(vec![StageGain {
        stage: "tuner".into(),
        level: GainLevel::Index(7),
    }]);
    let applied = device
        .configure(&settings(100_000_000, gain.clone()))
        .unwrap();
    assert_eq!(applied.gain, gain);
    // Connect: test mode, RTL AGC, manual gain, index 0. Configure: frequency, rate, correction,
    // offset tuning (not an R82xx), manual gain, index 7, RTL AGC, test mode.
    let all = wait_commands(&server, 4 + 8);
    assert_eq!(all[3], code(Command::GainIndex(0)));
    assert_eq!(all[7], code(Command::OffsetTuning(false)));
    assert_eq!(all[9], code(Command::GainIndex(7)));
    // A Bias-T the operator did not declare is unsupported, even to switch it off.
    assert_eq!(
        device.set_bias_tee(false).map_err(|e| e.code()),
        Err("sdr.unsupported")
    );
}

#[test]
fn the_stream_carries_the_server_bytes_as_cu8() {
    let server = r820t_server();
    let mut device = connect_remote(&endpoint("stream", &server)).unwrap();
    device
        .configure(&settings(100_000_000, GainMode::Overall(Decibels(0.0))))
        .unwrap();
    let mut reader = device.start_stream().unwrap();
    assert_eq!(device.status().stream, StreamState::Streaming);
    let mut out = vec![Cu8::default(); 4096];
    let info = reader
        .read(SampleBuffer::from(&mut out[..]), Duration::from_secs(5))
        .unwrap();
    assert!(info.samples > 0);
    // Consecutive samples continue the server's byte counter.
    for pair in out[..info.samples].windows(2) {
        assert_eq!(pair[0].q, pair[0].i.wrapping_add(1));
        assert_eq!(pair[1].i, pair[0].q.wrapping_add(1));
    }
    device.stop_stream().unwrap();
    assert_eq!(
        reader.read(SampleBuffer::from(&mut out[..]), Duration::ZERO),
        Err(StreamError::Stopped)
    );
}

#[test]
fn a_silent_server_is_busy_and_a_wrong_greeting_is_a_protocol_error() {
    // Accepted, nothing sent: another client holds the server.
    let silent = TestServer::start(ServerScript {
        stream: false,
        ..ServerScript::default()
    })
    .unwrap();
    assert_eq!(
        connect_remote(&endpoint("silent", &silent)).err(),
        Some(SdrHalError::DeviceBusy)
    );
    let spy = TestServer::start(ServerScript {
        greeting: b"SPYSERVER123".to_vec(),
        ..ServerScript::default()
    })
    .unwrap();
    assert_eq!(
        connect_remote(&endpoint("wrong", &spy)).err(),
        Some(SdrHalError::ProtocolError)
    );
    let closing = TestServer::start(ServerScript {
        close_on_accept: true,
        ..ServerScript::default()
    })
    .unwrap();
    assert_eq!(
        connect_remote(&endpoint("closing", &closing)).err(),
        Some(SdrHalError::Disconnected)
    );
    let mut stopped = r820t_server();
    let mut remote = endpoint("refused", &stopped);
    // A refused connection on loopback can take a second on Windows (SYN retries).
    remote.connect_timeout = Duration::from_secs(5);
    stopped.stop();
    assert_eq!(
        connect_remote(&remote).err(),
        Some(SdrHalError::ConnectionRefused)
    );
}

#[test]
fn a_source_open_in_this_process_is_busy_until_closed() {
    let server = r820t_server();
    let remote = endpoint("twice", &server);
    let mut first = connect_remote(&remote).unwrap();
    assert_eq!(connect_remote(&remote).err(), Some(SdrHalError::DeviceBusy));
    first.disconnect().unwrap();
    assert!(connect_remote(&remote).is_ok());
}

#[test]
fn a_server_that_goes_away_is_reported_with_its_reason() {
    let server = r820t_server();
    let mut device = connect_remote(&endpoint("lost", &server)).unwrap();
    device
        .configure(&settings(100_000_000, GainMode::Overall(Decibels(0.0))))
        .unwrap();
    let mut reader = device.start_stream().unwrap();
    server.stall();
    let mut out = vec![Cu8::default(); 4096];
    let deadline = std::time::Instant::now() + LIMIT;
    loop {
        match reader.read(SampleBuffer::from(&mut out[..]), Duration::from_millis(100)) {
            Err(StreamError::Disconnected) => break,
            Ok(_) | Err(StreamError::Timeout) => {}
            Err(other) => panic!("{other:?}"),
        }
        assert!(std::time::Instant::now() < deadline, "no loss reported");
    }
    let status = device.status();
    assert_eq!(status.connection, ConnectionState::Lost);
    assert_eq!(status.last_error, Some(SdrHalError::StreamSilent));
    assert_eq!(
        device.set_frequency(Hertz(101_000_000)).err(),
        Some(SdrHalError::StreamSilent)
    );
    device.disconnect().unwrap();
    assert_eq!(device.status().connection, ConnectionState::Closed);
}

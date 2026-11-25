// SPDX-License-Identifier: GPL-3.0-or-later

#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_core::{Cs16, Cu8, SampleFormat};

use crate::contract::{
    AgcSetting, Device, DeviceSetting, DeviceSettings, GainLevel, GainMode, Hertz, RemoteEndpoint,
    SampleBuffer, SamplesPerSecond, SettingValue, StageGain, StreamReader, ValueSet,
};
use crate::drivers::net::{NetLoss, StreamSink, StreamSlot};
use crate::error::SdrHalError;
use crate::registry::DriverId;
use crate::testing::net_server::{ServerScript, TestServer};
use crate::testing::spyserver_server::{SpyServerHost, SpyServerScript};

use super::capabilities::{GAIN_STAGE, build};
use super::protocol::{
    CLIENT_SYNC_BYTES, ClientSync, DEVICE_INFO_BYTES, DeviceInfo, DeviceType, HEADER_BYTES, Header,
    HeaderFault, InfoFault, IqFormat, MAX_BODY_BYTES, MSG_CLIENT_SYNC, MSG_INT16_IQ, MSG_PONG,
    MSG_UINT8_IQ, PING, PROTOCOL_VERSION, hello, set_setting,
};
use super::sink::{Control, SpySink};
use super::{ENTRY_POINT, FORMAT_OPTION};

const WAIT: Duration = Duration::from_secs(5);

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn header(protocol: u32, kind: u32, sequence: u32, body: u32) -> [u8; HEADER_BYTES] {
    words(&[protocol, kind, 1, sequence, body])
        .try_into()
        .unwrap()
}

fn rtl_info() -> DeviceInfo {
    DeviceInfo::parse(&words(&SpyServerScript::rtlsdr().device_info)).unwrap()
}

fn sync_words(can_control: bool, gain: u32, centre: u32) -> Vec<u8> {
    words(&[
        u32::from(can_control),
        gain,
        centre,
        centre,
        centre,
        24_000_000,
        1_700_000_000,
        24_000_000,
        1_700_000_000,
    ])
}

// ---- protocol ----

#[test]
fn hello_carries_the_version_and_the_fixed_client_name() {
    let bytes = hello();
    assert_eq!(&bytes[..4], &0_u32.to_le_bytes());
    assert_eq!(&bytes[4..8], &(4 + 14_u32).to_le_bytes());
    assert_eq!(&bytes[8..12], &PROTOCOL_VERSION.to_le_bytes());
    assert_eq!(PROTOCOL_VERSION, 0x0200_06A4);
    assert_eq!(&bytes[12..], b"SatWebReceiver");
    assert_eq!(
        set_setting(102, 3).to_vec(),
        words(&[2, 8, 102, 3]),
        "SET_SETTING: command, size, setting, value"
    );
    assert_eq!(PING.to_vec(), words(&[3, 0]));
}

#[test]
fn a_header_is_bounded_and_checked_for_the_major_version() {
    let parsed = Header::parse(&header(PROTOCOL_VERSION, 0x0006_0065, 9, 64)).unwrap();
    assert_eq!(parsed.kind, MSG_INT16_IQ);
    assert_eq!(parsed.flags, 6);
    assert_eq!(parsed.sequence, 9);
    assert!(parsed.is_iq());
    assert_eq!(
        Header::parse(&header(PROTOCOL_VERSION, 101, 0, MAX_BODY_BYTES + 1)),
        Err(HeaderFault::Oversized)
    );
    assert_eq!(
        Header::parse(&header(3 << 24, 0, 0, 48)),
        Err(HeaderFault::Version)
    );
    assert_eq!(HeaderFault::Version.error().code(), "sdr.protocol_version");
    // An rtl_tcp greeting read as a header: another protocol on the port.
    let mut greeting = [0_u8; HEADER_BYTES];
    greeting[..12].copy_from_slice(b"RTL0\0\0\0\x05\0\0\0\x1d");
    let fault = Header::parse(&greeting).unwrap_err();
    assert_eq!(fault, HeaderFault::Foreign);
    assert_eq!(fault.error().code(), "sdr.protocol_error");
    // A message without a body and without an identifier is not checked.
    assert!(Header::parse(&header(0, u32::from(MSG_PONG), 0, 0)).is_ok());
}

#[test]
fn device_info_is_parsed_and_range_checked() {
    let info = rtl_info();
    assert_eq!(info.device_type, DeviceType::RtlSdr);
    assert_eq!(info.device_type.name(), "RTL-SDR");
    assert_eq!(info.serial, 0x1234_5678);
    assert_eq!(info.rate(0), 2_400_000);
    assert_eq!(info.rate(3), 300_000);
    assert_eq!(info.decimation_of(600_000), Some(2));
    assert_eq!(info.decimation_of(1_000_000), None);
    assert_eq!(info.forced_format, None);
    let base = SpyServerScript::rtlsdr().device_info;
    let with = |index: usize, value: u32| {
        let mut fields = base;
        fields[index] = value;
        DeviceInfo::parse(&words(&fields))
    };
    assert_eq!(with(0, 0), Err(InfoFault::NoDevice));
    assert_eq!(InfoFault::NoDevice.error().code(), "sdr.device_busy");
    assert_eq!(with(0, 9).unwrap().device_type, DeviceType::Other(9));
    for (index, value) in [
        (2, 0),           // no rate
        (2, 200_000_000), // implausible rate
        (4, 40),          // too many stages
        (10, 9),          // minimum decimation beyond the stages
        (6, 5_000),       // implausible gain index
        (8, 1_000),       // maximum below minimum frequency
        (11, 5),          // FFT format forced for IQ
        (11, 9),          // unknown format
    ] {
        assert_eq!(
            with(index, value),
            Err(InfoFault::Malformed),
            "{index}={value}"
        );
    }
    assert_eq!(
        DeviceInfo::parse(&words(&base)[..DEVICE_INFO_BYTES - 1]),
        Err(InfoFault::Malformed)
    );
    assert_eq!(with(11, 1).unwrap().forced_format, Some(IqFormat::Uint8));
}

#[test]
fn client_sync_is_parsed_and_range_checked() {
    let info = rtl_info();
    let sync = ClientSync::parse(&sync_words(false, 7, 100_000_000), &info).unwrap();
    assert!(!sync.can_control);
    assert_eq!(sync.gain, 7);
    assert_eq!(sync.centre(&info), Some(100_000_000));
    assert_eq!(ClientSync::from_words(sync.to_words()), sync);
    assert_eq!(
        ClientSync::parse(&sync_words(true, 30, 1), &info),
        None,
        "gain"
    );
    assert_eq!(
        ClientSync::parse(&sync_words(true, 1, 1)[..CLIENT_SYNC_BYTES - 4], &info),
        None
    );
    let untuned = ClientSync::parse(&sync_words(true, 1, 0), &info).unwrap();
    assert_eq!(untuned.centre(&info), None);
}

#[test]
fn capabilities_follow_the_decimation_stages_and_the_gain_index() {
    let info = rtl_info();
    let caps = build(&info, SampleFormat::Cs16);
    let ValueSet::List(rates) = &caps.sample_rates else {
        panic!("a list of rates")
    };
    assert_eq!(rates.len(), 9);
    assert_eq!(rates[0], SamplesPerSecond(2_400_000 >> 8));
    assert_eq!(rates[8], SamplesPerSecond(2_400_000));
    assert_eq!(caps.gain.stages.len(), 1);
    assert_eq!(caps.gain.stages[0].name, GAIN_STAGE);
    assert_eq!(caps.agc_modes.len(), 0);
    assert_eq!(caps.formats[0].format, SampleFormat::Cs16);
    assert_eq!(
        caps.formats[0].resolution_bits,
        Some(8),
        "the RTL-SDR's 8 bits"
    );
    let airspy = DeviceInfo::parse(&words(&SpyServerScript::airspy().device_info)).unwrap();
    let ValueSet::List(rates) = &build(&airspy, SampleFormat::Cu8).sample_rates else {
        panic!("a list of rates")
    };
    assert_eq!(rates.len(), 9, "stages 1 to 9");
    assert_eq!(rates[8], SamplesPerSecond(3_000_000));
}

// ---- the reader side ----

fn new_sink(format: IqFormat) -> (SpySink<Cs16>, Arc<Control>, Arc<StreamSlot<Cs16>>) {
    let info = rtl_info();
    let sync = ClientSync::parse(&sync_words(true, 1, 100_000_000), &info).unwrap();
    let control = Arc::new(Control::new(sync, 0));
    let slot = StreamSlot::<Cs16>::new(64, 64);
    let sink = SpySink::new(
        slot.sink(),
        Arc::clone(&control),
        info,
        format.message().unwrap(),
        Some(1),
        Duration::from_secs(3600),
    );
    (sink, control, slot)
}

fn iq_message(sequence: u32, samples: u32) -> Vec<u8> {
    let mut bytes = header(PROTOCOL_VERSION, 101, sequence, samples * 4).to_vec();
    for n in 0..samples {
        bytes.extend_from_slice(&(n as i16).to_le_bytes());
        bytes.extend_from_slice(&(-(n as i16)).to_le_bytes());
    }
    bytes
}

fn read_all(reader: &mut dyn StreamReader) -> (Vec<Cs16>, Vec<(bool, Option<u64>)>) {
    let mut out = vec![Cs16::default(); 64];
    let mut samples = Vec::new();
    let mut infos = Vec::new();
    while let Ok(info) = reader.read(SampleBuffer::Cs16(&mut out), Duration::from_millis(20)) {
        if info.samples == 0 {
            break;
        }
        samples.extend_from_slice(&out[..info.samples]);
        infos.push((info.discontinuity, info.samples_lost));
    }
    (samples, infos)
}

#[test]
fn messages_other_than_iq_do_not_break_the_sequence_of_the_iq_messages() {
    // The real server (2.0.1922) repeats `CLIENT_SYNC` with sequence number 0 between IQ
    // messages; comparing it with the IQ numbers reported a gap at every one of them.
    let (mut sink, control, slot) = new_sink(IqFormat::Int16);
    let mut reader = slot.start().unwrap();
    let now = Instant::now();
    let mut bytes = iq_message(2, 16);
    bytes.extend(header(PROTOCOL_VERSION, 0, 0, 0)); // a non-IQ message numbered 0
    bytes.extend(iq_message(3, 16));
    sink.on_bytes(&bytes, now).unwrap();
    let (samples, _) = read_all(&mut reader);
    assert_eq!(samples.len(), 32);
    assert_eq!(control.gaps(), (0, 0));
}

#[test]
fn iq_messages_split_anywhere_reach_the_stream_and_gaps_are_counted() {
    let (mut sink, control, slot) = new_sink(IqFormat::Int16);
    let mut reader = slot.start().unwrap();
    let mut bytes = iq_message(2, 16);
    bytes.extend(iq_message(5, 16)); // messages 3 and 4 lost upstream
    let now = Instant::now();
    for piece in bytes.chunks(37) {
        sink.on_bytes(piece, now).unwrap();
    }
    let (samples, infos) = read_all(&mut reader);
    assert_eq!(samples.len(), 32);
    assert_eq!(samples[3], Cs16 { i: 3, q: -3 });
    assert_eq!(control.gaps(), (1, 32), "two messages of 16 samples");
    assert!(
        infos.iter().any(|(d, lost)| *d && *lost == Some(32)),
        "{infos:?}"
    );
}

#[test]
fn malformed_and_unexpected_messages_end_the_connection() {
    let now = Instant::now();
    let (mut sink, ..) = new_sink(IqFormat::Int16);
    let oversized = header(PROTOCOL_VERSION, 101, 2, MAX_BODY_BYTES + 4);
    assert_eq!(sink.on_bytes(&oversized, now), Err(NetLoss::Protocol));
    let (mut sink, ..) = new_sink(IqFormat::Int16);
    let other_format = header(PROTOCOL_VERSION, u32::from(MSG_UINT8_IQ), 2, 8);
    assert_eq!(sink.on_bytes(&other_format, now), Err(NetLoss::Protocol));
    let (mut sink, ..) = new_sink(IqFormat::Int16);
    let split_sample = header(PROTOCOL_VERSION, 101, 2, 6);
    assert_eq!(sink.on_bytes(&split_sample, now), Err(NetLoss::Protocol));
    let (mut sink, ..) = new_sink(IqFormat::Int16);
    let version = header(3 << 24, 1, 2, 36);
    assert_eq!(sink.on_bytes(&version, now), Err(NetLoss::ProtocolVersion));
    let (mut sink, ..) = new_sink(IqFormat::Int16);
    let mut bad_sync = header(PROTOCOL_VERSION, u32::from(MSG_CLIENT_SYNC), 2, 36).to_vec();
    bad_sync.extend(sync_words(true, 99, 100_000_000));
    assert_eq!(sink.on_bytes(&bad_sync, now), Err(NetLoss::Protocol));
    // An unknown status message with a large body is skipped without being kept.
    let (mut sink, ..) = new_sink(IqFormat::Int16);
    let mut skipped = header(PROTOCOL_VERSION, 3, 2, 70_000).to_vec();
    skipped.resize(HEADER_BYTES + 70_000, 0xee);
    skipped.extend(iq_message(3, 4));
    assert_eq!(sink.on_bytes(&skipped, now), Ok(()));
}

#[test]
fn control_handed_over_reapplies_the_wanted_settings_once() {
    let (mut sink, control, _slot) = new_sink(IqFormat::Int16);
    let now = Instant::now();
    let mut read_only = header(PROTOCOL_VERSION, 1, 2, 36).to_vec();
    read_only.extend(sync_words(false, 3, 101_000_000));
    sink.on_bytes(&read_only, now).unwrap();
    assert!(!control.in_control());
    assert_eq!(control.sync().gain, 3);
    control.set_wanted(super::sink::Wanted {
        frequency: 137_100_000,
        decimation: 2,
        gain: Some(12),
    });
    let mut allowed = header(PROTOCOL_VERSION, 1, 3, 36).to_vec();
    allowed.extend(sync_words(true, 3, 101_000_000));
    sink.on_bytes(&allowed, now).unwrap();
    let commands = sink.keepalive(now).unwrap().to_vec();
    let mut expected = set_setting(102, 2).to_vec();
    expected.extend(set_setting(101, 137_100_000));
    expected.extend(set_setting(2, 12));
    assert_eq!(commands, expected);
    assert!(control.in_control());
    assert_eq!(control.decimation(), 2);
    assert_eq!(control.handovers(), 1);
    assert_eq!(sink.keepalive(now), None, "once; the ping is not due");
    assert_eq!(
        sink.keepalive(now + Duration::from_secs(3601)),
        Some(&PING[..])
    );
}

// ---- the device against the stand-in server ----

fn endpoint(id: &str, host: &SpyServerHost) -> RemoteEndpoint {
    let mut endpoint = RemoteEndpoint::new(id, DriverId::SpyServer, "127.0.0.1", host.port());
    endpoint.connect_timeout = Duration::from_secs(3);
    endpoint
}

fn connect(endpoint: &RemoteEndpoint) -> Result<Box<dyn Device>, SdrHalError> {
    ENTRY_POINT.unwrap().connect_remote(endpoint)
}

fn settings(frequency: u64, rate: u64, gain: u32) -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(frequency),
        sample_rate: SamplesPerSecond(rate),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: GAIN_STAGE.to_owned(),
            level: GainLevel::Index(gain),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: SampleFormat::Cs16,
        device_settings: Vec::new(),
    }
}

#[test]
fn connect_says_hello_and_selects_the_iq_stream() {
    let host = SpyServerHost::start(SpyServerScript::rtlsdr()).unwrap();
    let device = connect(&endpoint("spy-hello", &host)).unwrap();
    assert_eq!(host.hellos()[0][4..], *b"SatWebReceiver");
    assert!(host.wait_until(WAIT, |h| h.commands().len() == 3));
    assert_eq!(host.commands(), [(0, 1), (100, 2), (102, 0)]);
    let descriptor = device.descriptor();
    assert_eq!(descriptor.driver, DriverId::SpyServer);
    assert_eq!(descriptor.model, "RTL-SDR");
    assert_eq!(descriptor.serial.as_deref(), Some("12345678"));
    let status = device.status();
    assert!(!status.read_only);
    assert_eq!(status.applied, None, "not configured yet");
}

#[test]
fn configure_and_setters_send_their_settings_and_the_stream_carries_cs16() {
    let host = SpyServerHost::start(SpyServerScript::rtlsdr()).unwrap();
    let mut device = connect(&endpoint("spy-configure", &host)).unwrap();
    let applied = device
        .configure(&settings(137_100_000, 1_200_000, 12))
        .unwrap();
    assert_eq!(applied.sample_rate, SamplesPerSecond(1_200_000));
    assert!(host.wait_until(WAIT, |h| h.commands().len() == 6));
    assert_eq!(
        host.commands()[3..],
        [(102, 1), (101, 137_100_000), (2, 12)]
    );
    let mut reader = device.start_stream().unwrap();
    assert!(host.wait_until(WAIT, |h| h.iq_messages() > 0));
    let mut out = vec![Cs16::default(); 256];
    let info = reader
        .read(SampleBuffer::Cs16(&mut out), Duration::from_secs(2))
        .unwrap();
    assert!(info.samples > 0);
    assert_eq!(out[5], Cs16 { i: 5, q: -5 });
    device.set_frequency(Hertz(137_900_000)).unwrap();
    assert!(
        device.set_sample_rate(SamplesPerSecond(600_000)).is_err(),
        "the rate does not change while streaming"
    );
    device.stop_stream().unwrap();
    assert!(host.wait_until(WAIT, |h| h.commands().contains(&(1, 0))));
    assert_eq!(
        device.set_bias_tee(true).unwrap_err().code(),
        "sdr.unsupported"
    );
    assert_eq!(
        device.status().applied.unwrap().frequency,
        Hertz(137_900_000)
    );
}

#[test]
fn the_cu8_option_asks_for_uint8() {
    let host = SpyServerHost::start(SpyServerScript::rtlsdr()).unwrap();
    let mut endpoint = endpoint("spy-cu8", &host);
    endpoint.options.push(DeviceSetting {
        key: FORMAT_OPTION.into(),
        value: SettingValue::Choice("cu8".into()),
    });
    let mut device = connect(&endpoint).unwrap();
    assert_eq!(device.capabilities().formats[0].format, SampleFormat::Cu8);
    let mut wanted = settings(137_100_000, 2_400_000, 1);
    wanted.format = SampleFormat::Cu8;
    device.configure(&wanted).unwrap();
    let mut reader = device.start_stream().unwrap();
    let mut out = vec![Cu8::default(); 64];
    let info = reader
        .read(SampleBuffer::Cu8(&mut out), Duration::from_secs(2))
        .unwrap();
    assert!(info.samples > 0);
    assert_eq!(out[2], Cu8 { i: 2, q: 125 });
    assert!(host.commands().contains(&(100, 1)));
}

#[test]
fn a_receiver_controlled_by_another_client_is_read_only_until_control_is_handed_over() {
    let host = SpyServerHost::start(SpyServerScript {
        can_control: false,
        ..SpyServerScript::rtlsdr()
    })
    .unwrap();
    let mut device = connect(&endpoint("spy-read-only", &host)).unwrap();
    let status = device.status();
    assert!(status.read_only);
    let applied = status.applied.unwrap();
    assert_eq!(applied.frequency, Hertz(137_500_000), "the server's centre");
    assert_eq!(applied.sample_rate, SamplesPerSecond(2_400_000));
    // Refused, but remembered for the hand-over.
    assert_eq!(
        device.configure(&settings(137_100_000, 1_200_000, 12)),
        Err(SdrHalError::ReadOnly)
    );
    assert_eq!(
        device.set_frequency(Hertz(1)).unwrap_err().code(),
        "sdr.out_of_range"
    );
    assert_eq!(
        device.set_frequency(Hertz(100_000_000)),
        Err(SdrHalError::ReadOnly)
    );
    assert_eq!(device.set_gain(&applied.gain), Err(SdrHalError::ReadOnly));
    // The stream follows the controller, who retunes.
    let mut reader = device.start_stream().unwrap();
    host.set_sync(false, 20, 145_800_000);
    assert!(wait(
        || device.status().applied.unwrap().frequency == Hertz(145_800_000)
    ));
    let applied = device.status().applied.unwrap();
    assert_eq!(
        applied.gain,
        GainMode::Stages(vec![StageGain {
            stage: GAIN_STAGE.to_owned(),
            level: GainLevel::Index(20),
        }])
    );
    let (_, infos) = read_some(&mut *reader);
    assert!(infos.iter().any(|d| *d), "the retune is a discontinuity");
    // The controller leaves: the station takes control and re-applies its settings.
    host.set_sync(true, 20, 145_800_000);
    assert!(wait(|| !device.status().read_only));
    assert!(host.wait_until(WAIT, |h| h.commands().ends_with(&[
        (102, 1),
        (101, 137_100_000),
        (2, 12)
    ])));
    let applied = device.status().applied.unwrap();
    assert_eq!(applied.frequency, Hertz(137_100_000));
    assert_eq!(applied.sample_rate, SamplesPerSecond(1_200_000));
    assert_eq!(
        device.set_frequency(Hertz(137_200_000)),
        Ok(Hertz(137_200_000))
    );
}

fn wait(condition: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + WAIT;
    while Instant::now() < deadline {
        if condition() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

/// Reads for a moment; the discontinuity flags.
fn read_some(reader: &mut dyn StreamReader) -> (usize, Vec<bool>) {
    let mut out = vec![Cs16::default(); 4096];
    let mut total = 0;
    let mut flags = Vec::new();
    let deadline = Instant::now() + Duration::from_millis(500);
    while Instant::now() < deadline {
        if let Ok(info) = reader.read(SampleBuffer::Cs16(&mut out), Duration::from_millis(50)) {
            total += info.samples;
            flags.push(info.discontinuity);
        }
    }
    (total, flags)
}

#[test]
fn sequence_gaps_of_the_server_are_counted_as_lost_samples() {
    let host = SpyServerHost::start(SpyServerScript::rtlsdr()).unwrap();
    let mut device = connect(&endpoint("spy-gaps", &host)).unwrap();
    device
        .configure(&settings(137_100_000, 2_400_000, 1))
        .unwrap();
    let mut reader = device.start_stream().unwrap();
    assert!(host.wait_until(WAIT, |h| h.iq_messages() > 2));
    host.skip_messages(2);
    assert!(wait(|| device.status().sample_loss[0].events == Some(1)));
    assert_eq!(device.status().sample_loss[0].samples, Some(2 * 16_384));
    let (total, _) = read_some(&mut *reader);
    assert!(total > 0);
}

#[test]
fn the_pongs_between_iq_messages_are_no_loss() {
    // The server numbers only its IQ messages as one series; a PONG (one per PING_INTERVAL)
    // between two IQ messages is no gap.
    let host = SpyServerHost::start(SpyServerScript::rtlsdr()).unwrap();
    let mut device = connect(&endpoint("spy-pongs", &host)).unwrap();
    device
        .configure(&settings(137_100_000, 2_400_000, 1))
        .unwrap();
    let mut reader = device.start_stream().unwrap();
    let pings = host.pings();
    let deadline = Instant::now() + Duration::from_secs(10);
    while host.pings() <= pings {
        assert!(Instant::now() < deadline, "no PING was sent");
        let _ = read_some(&mut *reader);
    }
    let (total, _) = read_some(&mut *reader);
    assert!(total > 0);
    assert_eq!(device.status().sample_loss[0].events, Some(0));
    assert_eq!(device.status().sample_loss[0].samples, Some(0));
}

#[test]
fn an_idle_connection_is_kept_alive_with_ping() {
    let host = SpyServerHost::start(SpyServerScript::rtlsdr()).unwrap();
    let mut endpoint = endpoint("spy-ping", &host);
    endpoint.inactivity_timeout = Duration::from_millis(500);
    let device = connect(&endpoint).unwrap();
    // The idle limit is the inactivity timeout plus the ping interval: the PONGs keep it.
    assert!(host.wait_until(Duration::from_secs(10), |h| h.pings() >= 2));
    assert_eq!(device.status().last_error, None);
}

#[test]
fn refusals_and_foreign_servers_give_their_codes() {
    let refusing = SpyServerHost::start(SpyServerScript {
        refuse: true,
        ..SpyServerScript::rtlsdr()
    })
    .unwrap();
    assert_eq!(
        connect(&endpoint("spy-refuse", &refusing)).err(),
        Some(SdrHalError::DeviceBusy)
    );
    let mut no_device = SpyServerScript::rtlsdr();
    no_device.device_info[0] = 0;
    let empty = SpyServerHost::start(no_device).unwrap();
    assert_eq!(
        connect(&endpoint("spy-empty", &empty)).err(),
        Some(SdrHalError::DeviceBusy)
    );
    let future = SpyServerHost::start(SpyServerScript {
        protocol: 3 << 24,
        ..SpyServerScript::rtlsdr()
    })
    .unwrap();
    assert_eq!(
        connect(&endpoint("spy-v3", &future)).err(),
        Some(SdrHalError::ProtocolVersion)
    );
    let rtl_tcp = TestServer::start(ServerScript {
        greeting: b"RTL0\0\0\0\x05\0\0\0\x1d".to_vec(),
        ..ServerScript::default()
    })
    .unwrap();
    let endpoint = RemoteEndpoint::new("spy-rtl", DriverId::SpyServer, "127.0.0.1", rtl_tcp.port());
    assert_eq!(connect(&endpoint).err(), Some(SdrHalError::ProtocolError));
}

#[test]
fn a_source_open_in_this_process_is_busy_until_closed() {
    let host = SpyServerHost::start(SpyServerScript::rtlsdr()).unwrap();
    let endpoint = endpoint("spy-twice", &host);
    let mut first = connect(&endpoint).unwrap();
    assert_eq!(connect(&endpoint).err(), Some(SdrHalError::DeviceBusy));
    first.disconnect().unwrap();
    assert!(connect(&endpoint).is_ok());
}

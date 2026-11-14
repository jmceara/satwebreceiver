// SPDX-License-Identifier: GPL-3.0-or-later

//! The IQ file source (docs/modules/swr-sdr-hal.md#iq-file-source): a recording played back
//! bit-exact, real-time pacing, raw formats, recorded losses as discontinuities, loop and end of
//! file, confinement to the allowed directories, and the contract suite. No hardware.
//!
//! The file source is configured process-wide, so every test uses the sources of [`setup`].

#![cfg(feature = "driver-file")]
#![allow(clippy::unwrap_used, clippy::panic, clippy::cast_possible_truncation)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use swr_core::{Cf32, Cs16, Cu8, SampleFormat};
use swr_sdr_hal::contract::{
    AgcSetting, DeviceSetting, DeviceSettings, GainMode, Hertz, SampleBuffer, SamplesPerSecond,
    SettingValue, StreamError,
};
use swr_sdr_hal::file::{self, FileSources, LOOP_KEY, PACING_KEY, RawFile, SigmfSummary};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{Device, DeviceDescriptor, DriverId, SdrHalError};

const RATE: u64 = 100_000;

struct Fixture {
    dir: PathBuf,
}

/// The test directory: a `cs16` recording with two loss markers, raw files of every format and a
/// file outside the allowed directory.
fn setup() -> &'static Fixture {
    static FIXTURE: OnceLock<Fixture> = OnceLock::new();
    FIXTURE.get_or_init(|| {
        let base = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("file-source");
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("allowed");
        let outside = base.join("outside");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        // 50 000 cs16 samples whose I is the index (mod 2^15) and Q its negation.
        let mut data = Vec::new();
        for n in 0..50_000u32 {
            let v = (n % 32_768) as i16;
            data.extend_from_slice(&v.to_le_bytes());
            data.extend_from_slice(&v.wrapping_neg().to_le_bytes());
        }
        std::fs::write(dir.join("rec.sigmf-data"), &data).unwrap();
        std::fs::write(dir.join("rec.sigmf-meta"), b"cs16 recording").unwrap();
        std::fs::write(dir.join("raw-cu8.bin"), [0u8, 255, 128, 127]).unwrap();
        std::fs::write(dir.join("raw-cs16.bin"), [0x00, 0x80, 0xff, 0x7f]).unwrap();
        let cf32: Vec<u8> = [0.5f32, -0.25]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        std::fs::write(dir.join("raw-cf32.bin"), &cf32).unwrap();
        std::fs::write(outside.join("far.bin"), [0u8; 16]).unwrap();
        let raw = |name: &str, path: PathBuf, format| RawFile {
            name: name.to_owned(),
            path,
            format,
            sample_rate: RATE,
            frequency_hz: 137_100_000,
        };
        file::configure(FileSources {
            directories: vec![dir.clone()],
            raw: vec![
                raw("raw-cu8", dir.join("raw-cu8.bin"), SampleFormat::Cu8),
                raw("raw-cs16", dir.join("raw-cs16.bin"), SampleFormat::Cs16),
                raw("raw-cf32", dir.join("raw-cf32.bin"), SampleFormat::Cf32),
                raw("far", outside.join("far.bin"), SampleFormat::Cu8),
                raw(
                    "climb",
                    dir.join("..").join("outside").join("far.bin"),
                    SampleFormat::Cu8,
                ),
            ],
            metadata: Some(Arc::new(|bytes: &[u8]| {
                (bytes == b"cs16 recording").then(|| SigmfSummary {
                    datatype: "ci16_le".to_owned(),
                    sample_rate: 100_000.0,
                    frequency_hz: Some(1_694_100_000.0),
                    losses: vec![30_000, 10_000],
                })
            })),
        });
        Fixture { dir }
    })
}

/// The tests open the same files, each exclusively: they run one at a time.
fn serial() -> MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

fn descriptor(name: &str) -> DeviceDescriptor {
    let listed = file::entry_point().discover().unwrap();
    listed
        .into_iter()
        .find(|d| d.serial.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("{name} is not listed"))
}

fn settings(device: &dyn Device, pacing: &str, looping: bool) -> DeviceSettings {
    let caps = device.capabilities();
    let swr_sdr_hal::contract::ValueSet::List(frequencies) = &caps.frequencies else {
        panic!("one frequency")
    };
    let swr_sdr_hal::contract::ValueSet::List(rates) = &caps.sample_rates else {
        panic!("one rate")
    };
    DeviceSettings {
        frequency: frequencies[0],
        sample_rate: rates[0],
        bandwidth: None,
        gain: GainMode::Stages(Vec::new()),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: caps.formats[0].format,
        device_settings: vec![
            DeviceSetting {
                key: PACING_KEY.to_owned(),
                value: SettingValue::Choice(pacing.to_owned()),
            },
            DeviceSetting {
                key: LOOP_KEY.to_owned(),
                value: SettingValue::Bool(looping),
            },
        ],
    }
}

fn open(name: &str, pacing: &str, looping: bool) -> Box<dyn Device> {
    setup();
    let mut device = file::entry_point().connect(&descriptor(name)).unwrap();
    let wanted = settings(device.as_ref(), pacing, looping);
    device.configure(&wanted).unwrap();
    device
}

#[test]
fn recordings_and_confined_raw_files_are_listed_as_file_devices() {
    let _serial = serial();
    setup();
    let listed = file::entry_point().discover().unwrap();
    let names: Vec<_> = listed.iter().filter_map(|d| d.serial.clone()).collect();
    assert_eq!(
        names,
        ["rec", "raw-cu8", "raw-cs16", "raw-cf32"],
        "outside files refused"
    );
    let rec = &listed[0];
    assert_eq!(rec.driver, DriverId::File);
    assert!(!rec.simulated);
    assert_eq!(rec.path, "file:rec");
    assert!(rec.model.starts_with("SigMF recording"));
    // A descriptor naming a file that is not listed is refused, whatever its path says.
    let forged = DeviceDescriptor {
        path: "file:far".to_owned(),
        serial: Some("far".to_owned()),
        ..rec.clone()
    };
    assert!(matches!(
        file::entry_point().connect(&forged),
        Err(SdrHalError::DeviceNotFound)
    ));
}

#[test]
fn a_recording_plays_back_bit_exact_with_its_fixed_capabilities() {
    let _serial = serial();
    let fixture = setup();
    let mut device = open("rec", "fast", false);
    let caps = device.capabilities().clone();
    assert_eq!(caps.formats[0].format, SampleFormat::Cs16);
    assert!(!caps.has_bias_tee());
    assert!(caps.gain.stages.is_empty() && caps.gain.overall.is_none());
    // Nothing of the file can change: another frequency is out of range, the Bias-T unsupported.
    assert!(device.set_frequency(Hertz(1)).is_err());
    assert!(matches!(
        device.set_bias_tee(true),
        Err(SdrHalError::Unsupported { .. })
    ));
    let mut reader = device.start_stream().unwrap();
    assert!(reader.paced_by_consumers(), "fast pacing");
    let mut played = Vec::new();
    let mut buffer = vec![Cs16::default(); 4096];
    loop {
        match reader.read(SampleBuffer::from(&mut buffer[..]), Duration::from_secs(1)) {
            Ok(info) => {
                for s in &buffer[..info.samples] {
                    played.extend_from_slice(&s.i.to_le_bytes());
                    played.extend_from_slice(&s.q.to_le_bytes());
                }
            }
            Err(StreamError::EndOfStream) => break,
            Err(other) => panic!("{other:?}"),
        }
    }
    assert_eq!(
        played,
        std::fs::read(fixture.dir.join("rec.sigmf-data")).unwrap()
    );
    // Over for good: the next read says so again.
    assert_eq!(
        reader
            .read(
                SampleBuffer::from(&mut buffer[..]),
                Duration::from_millis(1)
            )
            .unwrap_err(),
        StreamError::EndOfStream
    );
}

#[test]
fn recorded_losses_become_discontinuities_on_their_sample() {
    let _serial = serial();
    let mut device = open("rec", "fast", false);
    let mut reader = device.start_stream().unwrap();
    let mut buffer = vec![Cs16::default(); 4096];
    let mut position = 0usize;
    let mut flagged = Vec::new();
    while let Ok(info) = reader.read(SampleBuffer::from(&mut buffer[..]), Duration::from_secs(1)) {
        if info.discontinuity {
            flagged.push(position);
        }
        position += info.samples;
    }
    assert_eq!(flagged, [10_000, 30_000]);
    assert_eq!(position, 50_000);
}

#[test]
fn a_looping_file_starts_again_with_a_discontinuity() {
    let _serial = serial();
    let mut device = open("raw-cs16", "fast", true);
    let mut reader = device.start_stream().unwrap();
    let mut buffer = [Cs16::default(); 8];
    let mut samples = Vec::new();
    let mut discontinuities = 0;
    for _ in 0..4 {
        let info = reader
            .read(SampleBuffer::from(&mut buffer[..]), Duration::from_secs(1))
            .unwrap();
        discontinuities += usize::from(info.discontinuity);
        samples.extend_from_slice(&buffer[..info.samples]);
    }
    assert_eq!(
        samples.len(),
        4,
        "one sample per pass of the one-sample file"
    );
    assert!(samples.iter().all(|s| s.i == i16::MIN && s.q == i16::MAX));
    assert_eq!(discontinuities, 3, "every pass after the first");
    device.stop_stream().unwrap();
    assert_eq!(
        reader
            .read(
                SampleBuffer::from(&mut buffer[..]),
                Duration::from_millis(1)
            )
            .unwrap_err(),
        StreamError::Stopped
    );
}

#[test]
fn raw_formats_are_decoded_little_endian() {
    let _serial = serial();
    let mut device = open("raw-cu8", "fast", false);
    let mut reader = device.start_stream().unwrap();
    let mut cu8 = [Cu8::default(); 4];
    let info = reader
        .read(SampleBuffer::from(&mut cu8[..]), Duration::from_secs(1))
        .unwrap();
    assert_eq!(
        &cu8[..info.samples],
        [Cu8 { i: 0, q: 255 }, Cu8 { i: 128, q: 127 }]
    );
    drop(reader);
    drop(device);

    let mut device = open("raw-cf32", "fast", false);
    let mut reader = device.start_stream().unwrap();
    let mut cf32 = [Cf32::default(); 4];
    let info = reader
        .read(SampleBuffer::from(&mut cf32[..]), Duration::from_secs(1))
        .unwrap();
    assert_eq!(&cf32[..info.samples], [Cf32::new(0.5, -0.25)]);
    // A buffer of another format is refused without reading.
    let mut wrong = [Cu8::default(); 1];
    assert!(matches!(
        reader.read(SampleBuffer::from(&mut wrong[..]), Duration::from_millis(1)),
        Err(StreamError::FormatMismatch { .. })
    ));
}

#[test]
fn real_time_pacing_follows_the_recorded_rate() {
    let _serial = serial();
    let mut device = open("rec", "real_time", false);
    let mut reader = device.start_stream().unwrap();
    assert!(!reader.paced_by_consumers());
    let mut buffer = vec![Cs16::default(); 5_000];
    let start = Instant::now();
    let mut samples = 0;
    let mut stamped = 0;
    while samples < 30_000 {
        let info = reader
            .read(SampleBuffer::from(&mut buffer[..]), Duration::from_secs(1))
            .unwrap();
        samples += info.samples;
        stamped += usize::from(info.received_at.is_some());
    }
    let elapsed = start.elapsed().as_secs_f64();
    // 30 000 samples at 100 kS/s: 0.3 s, of which the last block's worth may already be due.
    assert!(elapsed > 0.2 && elapsed < 0.6, "{elapsed} s");
    assert!(stamped > 0, "real-time reads carry their time");
}

#[test]
fn a_file_is_opened_once_and_released_on_disconnect() {
    let _serial = serial();
    let mut device = open("raw-cu8", "fast", false);
    assert!(matches!(
        file::entry_point().connect(&descriptor("raw-cu8")),
        Err(SdrHalError::DeviceBusy)
    ));
    device.disconnect().unwrap();
    assert!(file::entry_point().connect(&descriptor("raw-cu8")).is_ok());
}

#[test]
fn the_contract_suite_passes_with_the_file_source() {
    let _serial = serial();
    setup();
    let mut target = ContractTarget::new("file", file::entry_point(), &descriptor("rec"));
    target.read_timeout = Duration::from_millis(500);
    target.block_samples = 1024;
    let report = run_contract_suite(&target);
    assert!(report.passed(), "{report}");
}

#[test]
fn the_source_follows_the_configured_samples_per_second() {
    let _serial = serial();
    setup();
    let device = file::entry_point()
        .connect(&descriptor("raw-cf32"))
        .unwrap();
    assert_eq!(
        device.capabilities().sample_rates,
        swr_sdr_hal::contract::ValueSet::List(vec![SamplesPerSecond(RATE)])
    );
}

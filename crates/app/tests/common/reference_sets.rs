// SPDX-License-Identifier: GPL-3.0-or-later

//! Access to the reference data sets (`tests/data/goes-hrit`, task 077; `tests/data/meteor-lrpt`,
//! task 288) for the tests that use them: the manifests, file hashes, the location of the external files and the replay
//! of an IQ recording through the IQ file source of the SDR-HAL.

#![allow(clippy::unwrap_used)]

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::Value;
use sha2::{Digest, Sha256};
use swr_core::{Cs16, SampleFormat};
use swr_sdr_hal::contract::{
    AgcSetting, DeviceSetting, DeviceSettings, GainMode, SampleBuffer, SettingValue, StreamError,
    ValueSet,
};
use swr_sdr_hal::file::{self, FileSources, LOOP_KEY, PACING_KEY, SigmfSummary};

/// The folder of the GOES HRIT sets.
pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/goes-hrit")
}

/// The folders of every protocol's sets, each with its catalogue `README.md`.
pub fn protocol_roots() -> [PathBuf; 3] {
    let data = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data");
    [
        data.join("goes-hrit"),
        data.join("meteor-lrpt"),
        data.join("himawaricast"),
    ]
}

/// The folder of the set `id`, in whichever protocol folder holds its manifest.
pub fn set_dir(id: &str) -> PathBuf {
    protocol_roots()
        .into_iter()
        .map(|r| r.join(id))
        .find(|d| d.join("manifest.json").is_file())
        .unwrap_or_else(|| root().join(id))
}

/// The manifest of the set in `dir`.
pub fn manifest(dir: &Path) -> Value {
    serde_json::from_slice(&std::fs::read(dir.join("manifest.json")).unwrap()).unwrap()
}

/// Size and lowercase hexadecimal SHA-256 of a file.
pub fn sha256_of(path: &Path) -> (u64, String) {
    let mut file = std::fs::File::open(path).unwrap();
    let mut hash = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buffer).unwrap();
        if n == 0 {
            break;
        }
        hash.update(&buffer[..n]);
        size += n as u64;
    }
    let mut hex = String::with_capacity(64);
    for byte in hash.finalize() {
        let _ = write!(hex, "{byte:02x}");
    }
    (size, hex)
}

/// The directory holding the external files of a set.
pub fn external_root(id: &str) -> PathBuf {
    std::env::var_os("SWR_REFERENCE_DATA")
        .map_or_else(|| set_dir(id), |d| PathBuf::from(d).join(id))
}

/// The IQ file source is configured process-wide: one replay at a time.
pub fn serial() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: Mutex<()> = Mutex::new(());
    LOCK.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The `min` and `max` of a `bounds` metric of the manifest.
pub fn metric(m: &Value, name: &str) -> (Option<u64>, Option<u64>) {
    let e = m["expected"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["metric"] == name)
        .unwrap_or_else(|| panic!("{}: no {name} metric", m["id"]));
    (e["min"].as_u64(), e["max"].as_u64())
}

/// The external input of `id` whose path ends with `suffix`, checked against the size and
/// SHA-256 of the manifest. Fails with "Not executed" when the file is absent.
pub fn external_input(id: &str, suffix: &str) -> PathBuf {
    let m = manifest(&set_dir(id));
    let input = m["inputs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["path"].as_str().unwrap().ends_with(suffix))
        .unwrap_or_else(|| panic!("{id}: no input ending with {suffix}"));
    let path = external_root(id).join(input["path"].as_str().unwrap());
    assert!(
        path.is_file(),
        "Not executed: {id}: {} is absent; obtain it as the manifest says ({})",
        path.display(),
        input["location"].as_str().unwrap_or_default()
    );
    let (size, sha) = sha256_of(&path);
    assert_eq!(
        Some(size),
        input["size"].as_u64(),
        "{id}: size of {}",
        path.display()
    );
    assert_eq!(
        Some(sha.as_str()),
        input["sha256"].as_str(),
        "{id}: sha256 of {}",
        path.display()
    );
    path
}

/// Checks the external IQ recording of `id` against its manifest and replays it through the IQ
/// file source (fast pacing, no loop); `sink` receives every block read and whether the source
/// marked it as following a discontinuity. Returns the manifest.
pub fn stream_recording(id: &str, sink: &mut dyn FnMut(&[Cs16], bool)) -> Value {
    let _serial = serial();
    let set = set_dir(id);
    let m = manifest(&set);
    let inputs = m["inputs"].as_array().unwrap();
    let meta = inputs
        .iter()
        .find(|i| i["path"].as_str().unwrap().ends_with(".sigmf-meta"))
        .unwrap();
    let data_path = external_input(id, ".sigmf-data");

    // The file source pairs `<name>.sigmf-meta` with `<name>.sigmf-data` in one directory: the
    // metadata kept in the repository is placed next to the external data when it is not there.
    let directory = data_path.parent().unwrap().to_path_buf();
    let stem = data_path
        .file_stem()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let meta_target = directory.join(format!("{stem}.sigmf-meta"));
    let meta_source = set.join(meta["path"].as_str().unwrap());
    if std::fs::read(&meta_target).ok() != std::fs::read(&meta_source).ok() {
        std::fs::copy(&meta_source, &meta_target).unwrap();
    }

    file::configure(FileSources {
        directories: vec![directory],
        raw: Vec::new(),
        metadata: Some(Arc::new(|bytes: &[u8]| {
            swr_dsp::recording::read_metadata(bytes).map(|m| SigmfSummary {
                datatype: m.datatype,
                sample_rate: m.sample_rate,
                frequency_hz: m.frequency_hz,
                losses: m.losses,
            })
        })),
    });
    let descriptor = file::entry_point()
        .discover()
        .unwrap()
        .into_iter()
        .find(|d| d.serial.as_deref() == Some(stem.as_str()))
        .unwrap_or_else(|| panic!("{id}: {stem} is not listed by the file source"));
    let mut device = file::entry_point().connect(&descriptor).unwrap();
    let caps = device.capabilities().clone();
    assert_eq!(
        caps.formats[0].format,
        SampleFormat::Cs16,
        "{id}: ci16_le recording"
    );
    let (ValueSet::List(frequencies), ValueSet::List(rates)) =
        (&caps.frequencies, &caps.sample_rates)
    else {
        panic!("{id}: a recording has one frequency and one rate");
    };
    device
        .configure(&DeviceSettings {
            frequency: frequencies[0],
            sample_rate: rates[0],
            bandwidth: None,
            gain: GainMode::Stages(Vec::new()),
            agc: AgcSetting::Off,
            bias_tee: false,
            format: SampleFormat::Cs16,
            device_settings: vec![
                DeviceSetting {
                    key: PACING_KEY.to_owned(),
                    value: SettingValue::Choice("fast".to_owned()),
                },
                DeviceSetting {
                    key: LOOP_KEY.to_owned(),
                    value: SettingValue::Bool(false),
                },
            ],
        })
        .unwrap();
    let mut reader = device.start_stream().unwrap();
    let mut buffer = vec![Cs16::default(); 1 << 16];
    loop {
        match reader.read(SampleBuffer::from(&mut buffer[..]), Duration::from_secs(5)) {
            Ok(info) => sink(&buffer[..info.samples], info.discontinuity),
            Err(StreamError::EndOfStream) => break,
            Err(other) => panic!("{id}: {other:?}"),
        }
    }
    m
}

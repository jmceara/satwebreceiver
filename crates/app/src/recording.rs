// SPDX-License-Identifier: GPL-3.0-or-later

//! IQ recording at the composition root (task 064): the recorder of `swr-dsp` knows no device, so
//! this module gives it a source (a `recording` subscription to a device of the connection
//! manager, starting its stream when needed), the free space of its directory, and the service
//! that starts the recordings configured with `recordAtStartup` and stops every recording first at
//! shutdown.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use swr_config::SdrPlaybackFile;
use swr_core::{SampleFormat, Service, ServiceError, ShutdownSignal, ThreadManager};
use swr_device::{
    BiasTeeReading, ConnectionError, ConnectionManager, ConsumerClass, DeviceId, Lifecycle,
    SubscriberSpec,
};
use swr_dsp::recording::{FreeSpace, RecordingInfo, RecordingLimits, Recordings, SourceOpener};
use swr_monitor::{SysinfoVolumes, VolumeReader, volume_of};
use swr_sdr_hal::contract::{GainLevel, GainMode};

/// Directory of the recordings, inside the data directory.
pub const RECORDINGS_DIR: &str = "recordings";
/// Directory of other files to play back (task 065), inside the data directory.
pub const PLAYBACK_DIR: &str = "playback";

/// The `SigMF` metadata reader of the IQ file source: the HAL depends on `swr-core` only, so the
/// JSON is read here with the recorder's reader.
fn metadata_reader() -> swr_sdr_hal::file::MetadataReader {
    Arc::new(|bytes: &[u8]| {
        swr_dsp::recording::read_metadata(bytes).map(|m| swr_sdr_hal::file::SigmfSummary {
            datatype: m.datatype,
            sample_rate: m.sample_rate,
            frequency_hz: m.frequency_hz,
            losses: m.losses,
        })
    })
}

/// Tells the IQ file source where to look (task 065): the recordings and the playback directory
/// of the data directory, both created when missing, and the raw files declared by
/// `sdr.playbackFiles` (task 198). A declared file outside those directories is not played: the
/// HAL refuses it and it is logged once here.
pub fn configure_playback(data_dir: &Path, declared: &BTreeMap<String, SdrPlaybackFile>) {
    let directories = vec![data_dir.join(RECORDINGS_DIR), data_dir.join(PLAYBACK_DIR)];
    for dir in &directories {
        if let Err(error) = std::fs::create_dir_all(dir) {
            swr_logging::system!(
                warn,
                path = %dir.display(),
                "the playback directory cannot be created: {error}"
            );
        }
    }
    let raw = raw_files(data_dir, &directories, declared);
    swr_sdr_hal::file::configure(swr_sdr_hal::file::FileSources {
        directories,
        raw,
        metadata: Some(metadata_reader()),
    });
}

/// The declared raw files as the HAL describes them; relative paths start at the data directory.
/// A file that is not inside an allowed directory is logged once and left out.
fn raw_files(
    data_dir: &Path,
    directories: &[PathBuf],
    declared: &BTreeMap<String, SdrPlaybackFile>,
) -> Vec<swr_sdr_hal::file::RawFile> {
    let allowed: Vec<PathBuf> = directories
        .iter()
        .filter_map(|dir| dir.canonicalize().ok())
        .collect();
    declared
        .iter()
        .filter_map(|(name, file)| {
            let path = data_dir.join(&file.path);
            let inside = path
                .canonicalize()
                .is_ok_and(|real| allowed.iter().any(|dir| real.starts_with(dir) && real != *dir));
            if !inside {
                swr_logging::system!(
                    warn,
                    name = %name,
                    "the playback file is not inside the recordings or playback directory (or is missing) and is not played"
                );
                return None;
            }
            let format = match file.format.as_str() {
                "cu8" => SampleFormat::Cu8,
                "cs16" => SampleFormat::Cs16,
                "cf32" => SampleFormat::Cf32,
                _ => return None,
            };
            Some(swr_sdr_hal::file::RawFile {
                name: name.clone(),
                path,
                format,
                sample_rate: file.sample_rate,
                frequency_hz: file.frequency_hz,
            })
        })
        .collect()
}
/// Longest wait, at startup, for a device configured with `recordAtStartup` to be connected.
const STARTUP_WAIT: Duration = Duration::from_secs(120);
/// Interval of the checks while waiting.
const STARTUP_POLL: Duration = Duration::from_millis(250);

/// The gain of the applied settings as `swr:gain` pairs.
fn gain_pairs(gain: &GainMode) -> BTreeMap<String, f64> {
    let level = |level: &GainLevel| match level {
        GainLevel::Decibels(db) => f64::from(db.0),
        GainLevel::Index(index) => f64::from(*index),
    };
    let mut pairs = BTreeMap::new();
    match gain {
        GainMode::Overall(db) => {
            pairs.insert("overall_db".to_owned(), f64::from(db.0));
        }
        GainMode::Stages(stages) => {
            for stage in stages {
                pairs.insert(stage.stage.clone(), level(&stage.level));
            }
        }
        GainMode::Preset { name, index } => {
            pairs.insert(format!("preset:{name}"), f64::from(*index));
        }
    }
    pairs
}

/// The source of a recording: a `recording` subscription to the device (its queue sized like the
/// processing queue), with the stream started when it is not running.
pub fn opener(connections: ConnectionManager, capacity: usize) -> SourceOpener {
    Arc::new(move |device: &str| {
        let id = DeviceId::parse(device)
            .ok_or_else(|| Box::new(swr_core::Error::from(ConnectionError::NotListed)))?;
        let receiver = connections
            .subscribe(
                &id,
                &SubscriberSpec::new("recorder", ConsumerClass::Recording, capacity),
            )
            .map_err(|e| Box::new(swr_core::Error::from(e)))?;
        match connections.start_stream(&id) {
            Ok(()) | Err(ConnectionError::StreamBusy) => {}
            Err(error) => return Err(Box::new(swr_core::Error::from(error))),
        }
        let entry = connections.devices().list().device(&id).cloned();
        let hardware = entry.map_or_else(String::new, |entry| {
            let descriptor = &entry.descriptor;
            format!(
                "{} {} {}",
                descriptor.manufacturer,
                descriptor.model,
                descriptor.serial.as_deref().unwrap_or("")
            )
            .trim()
            .to_owned()
        });
        let gain = connections
            .status(&id)
            .and_then(|s| s.settings)
            .map(|s| gain_pairs(&s.gain))
            .unwrap_or_default();
        let bias_tee = connections
            .bias_tee(&id)
            .and_then(|status| match status.reading {
                BiasTeeReading::Known { enabled, .. } => Some(enabled),
                BiasTeeReading::Absent | BiasTeeReading::Unknown => None,
            });
        Ok((
            receiver,
            RecordingInfo {
                device: device.to_owned(),
                hardware,
                gain,
                bias_tee,
            },
        ))
    })
}

/// The free space of the volume of a path, from the system's volume list; `None` when unknown.
pub fn free_space() -> FreeSpace {
    let reader = Mutex::new(SysinfoVolumes::new());
    Arc::new(move |path: &Path| {
        let mut reader = reader.lock().unwrap_or_else(PoisonError::into_inner);
        let volumes = reader.as_mut()?.volumes().ok()?;
        volume_of(path, &volumes).map(|volume| volume.available)
    })
}

/// The recordings of the application, in `<data>/recordings`.
pub fn recordings(
    data_dir: &Path,
    connections: &ConnectionManager,
    capacity: usize,
    threads: ThreadManager,
) -> Recordings {
    Recordings::new(
        data_dir.join(RECORDINGS_DIR),
        RecordingLimits::default(),
        opener(connections.clone(), capacity),
        free_space(),
        threads,
        format!("{} {}", swr_core::APP_NAME, swr_core::APP_VERSION),
    )
}

/// Starts the recordings configured with `recordAtStartup` once their device is connected, and
/// stops every recording at shutdown (before the devices are released).
pub struct RecordingService {
    recordings: Recordings,
    connections: ConnectionManager,
    at_startup: Vec<String>,
    thread: Option<JoinHandle<()>>,
}

impl RecordingService {
    /// A service over `recordings`, starting the devices of `at_startup`.
    #[must_use]
    pub fn new(
        recordings: Recordings,
        connections: ConnectionManager,
        at_startup: Vec<String>,
    ) -> Self {
        Self {
            recordings,
            connections,
            at_startup,
            thread: None,
        }
    }
}

fn connected(connections: &ConnectionManager, id: &DeviceId) -> bool {
    connections
        .state(id)
        .is_some_and(|state| matches!(state.lifecycle, Lifecycle::Connected | Lifecycle::Streaming))
}

impl Service for RecordingService {
    fn name(&self) -> &'static str {
        "recording"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        if self.at_startup.is_empty() {
            return Ok(());
        }
        let recordings = self.recordings.clone();
        let connections = self.connections.clone();
        let devices = std::mem::take(&mut self.at_startup);
        let handle = thread::Builder::new()
            .name("swr-rec-startup".to_owned())
            .spawn(move || {
                let deadline = Instant::now() + STARTUP_WAIT;
                let mut pending: Vec<String> = devices;
                while !pending.is_empty() && !shutdown.is_triggered() {
                    pending.retain(|device| {
                        let Some(id) = DeviceId::parse(device) else {
                            swr_logging::acquisition!(
                                warn,
                                device = device.as_str(),
                                "recordAtStartup names an invalid device identifier"
                            );
                            return false;
                        };
                        if !connected(&connections, &id) {
                            return true;
                        }
                        match recordings.start(device, None) {
                            Ok(summary) => swr_logging::acquisition!(
                                info,
                                device = device.as_str(),
                                recording = summary.id.as_str(),
                                "IQ recording started at startup"
                            ),
                            Err(error) => swr_logging::acquisition!(
                                warn,
                                device = device.as_str(),
                                code = error.code(),
                                "the IQ recording configured at startup did not start: {error}"
                            ),
                        }
                        false
                    });
                    if Instant::now() >= deadline {
                        for device in &pending {
                            swr_logging::acquisition!(
                                warn,
                                device = device.as_str(),
                                "the device of a recording configured at startup was not connected in time"
                            );
                        }
                        break;
                    }
                    thread::sleep(STARTUP_POLL);
                }
            })
            .map_err(|e| ServiceError::new(format!("recording startup thread: {e}")))?;
        self.thread = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        self.recordings.stop_all();
    }
}

/// The devices of the configuration with `recordAtStartup`.
#[must_use]
pub fn devices_at_startup(sdr: &swr_config::Sdr) -> Vec<String> {
    sdr.devices
        .iter()
        .filter(|(_, entry)| entry.record_at_startup)
        .map(|(id, _)| id.clone())
        .collect()
}

/// Where the recordings are, for the storage monitoring.
#[must_use]
pub fn directory(data_dir: &Path) -> PathBuf {
    data_dir.join(RECORDINGS_DIR)
}

#[cfg(test)]
mod tests {
    use swr_sdr_hal::contract::{Decibels, StageGain};

    use super::*;

    #[test]
    fn gains_become_named_values() {
        assert_eq!(
            gain_pairs(&GainMode::Overall(Decibels(18.0)))["overall_db"],
            18.0
        );
        let stages = gain_pairs(&GainMode::Stages(vec![
            StageGain {
                stage: "lna".to_owned(),
                level: GainLevel::Decibels(Decibels(10.0)),
            },
            StageGain {
                stage: "mixer".to_owned(),
                level: GainLevel::Index(5),
            },
        ]));
        assert_eq!(stages["lna"], 10.0);
        assert_eq!(stages["mixer"], 5.0);
        assert_eq!(
            gain_pairs(&GainMode::Preset {
                name: "linearity".to_owned(),
                index: 10
            })["preset:linearity"],
            10.0
        );
    }

    #[test]
    fn only_the_devices_marked_record_at_startup() {
        let mut sdr = swr_config::Sdr::default();
        sdr.devices.insert(
            "airspy:sn:A".to_owned(),
            swr_config::SdrDevice {
                record_at_startup: true,
                ..swr_config::SdrDevice::default()
            },
        );
        sdr.devices
            .insert("rtlsdr:sn:B".to_owned(), swr_config::SdrDevice::default());
        assert_eq!(devices_at_startup(&sdr), ["airspy:sn:A"]);
    }

    fn declared(path: &str) -> SdrPlaybackFile {
        SdrPlaybackFile {
            path: path.to_owned(),
            format: "cs16".to_owned(),
            sample_rate: 2_048_000,
            frequency_hz: 137_100_000,
        }
    }

    #[test]
    fn a_declared_raw_file_is_handed_over_only_inside_the_allowed_directories() {
        let root = tempfile::tempdir().unwrap();
        let data = root.path().join("data");
        let outside = root.path().join("outside");
        std::fs::create_dir_all(data.join(PLAYBACK_DIR)).unwrap();
        std::fs::create_dir_all(data.join(RECORDINGS_DIR)).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        std::fs::write(data.join(PLAYBACK_DIR).join("a.raw"), [0u8; 8]).unwrap();
        std::fs::write(outside.join("b.raw"), [0u8; 8]).unwrap();
        let directories = vec![data.join(RECORDINGS_DIR), data.join(PLAYBACK_DIR)];
        let files = BTreeMap::from([
            ("inside".to_owned(), declared("playback/a.raw")),
            (
                "absolute".to_owned(),
                declared(data.join(PLAYBACK_DIR).join("a.raw").to_str().unwrap()),
            ),
            (
                "outside".to_owned(),
                declared(outside.join("b.raw").to_str().unwrap()),
            ),
            (
                "traversal".to_owned(),
                declared("playback/../../outside/b.raw"),
            ),
            ("missing".to_owned(), declared("playback/none.raw")),
        ]);
        let raw = raw_files(&data, &directories, &files);
        let mut names: Vec<_> = raw.iter().map(|r| r.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, ["absolute", "inside"]);
        let inside = raw.iter().find(|r| r.name == "inside").unwrap();
        assert_eq!(inside.format, SampleFormat::Cs16);
        assert_eq!(inside.sample_rate, 2_048_000);
        assert_eq!(inside.frequency_hz, 137_100_000);
    }
}

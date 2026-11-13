// SPDX-License-Identifier: GPL-3.0-or-later

//! IQ recording with synthetic sources (docs/modules/swr-dsp.md#iq-recording): bit-exact content
//! and hash, metadata fields, loss annotations from a slow writer and from acquisition, limits,
//! free space, retune, rate and format changes, partial recordings and the manager's rules. The
//! end-to-end test with the simulated driver is in `crates/app/tests/recording.rs`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use sha2::{Digest, Sha512};
use swr_core::{
    BlockMetadata, BlockPool, Cf32, Cs16, Cu8, IqBlock, OverflowPolicy, Sender, ThreadManager,
    bounded,
};
use swr_dsp::recording::{
    FreeSpace, LOSS_LABEL, RecordingError, RecordingInfo, RecordingLimits, RecordingState,
    RecordingSummary, Recordings, SourceOpener,
};

const RATE: f64 = 65_536.0;
const BLOCK: usize = 4096;
/// A guard against a hang, not an expectation: the writer runs at a low priority, and a machine
/// kept fully busy can leave it waiting for minutes.
const WAIT: Duration = Duration::from_secs(300);

/// A test directory under the target directory, emptied.
fn directory(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("recording-{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Senders handed out by the opener, by device.
type Feeds = Arc<Mutex<Vec<(String, Sender<IqBlock>)>>>;

struct Rig {
    recordings: Recordings,
    feeds: Feeds,
    free: Arc<AtomicU64>,
    dir: PathBuf,
}

fn rig(name: &str, capacity: usize, limits: RecordingLimits) -> Rig {
    let dir = directory(name);
    let feeds: Feeds = Arc::default();
    let handed = Arc::clone(&feeds);
    let opener: SourceOpener = Arc::new(move |device: &str| {
        if device == "absent" {
            return Err(Box::new(swr_core::Error::new(
                "device",
                "device.not_connected",
                swr_core::ErrorClass::Conflict,
                "The SDR device is not connected.",
            )));
        }
        let (tx, rx) = bounded(capacity, OverflowPolicy::DropNewest).unwrap();
        handed.lock().unwrap().push((device.to_owned(), tx));
        let mut gain = BTreeMap::new();
        gain.insert("lna".to_owned(), 12.0);
        Ok((
            rx,
            RecordingInfo {
                device: device.to_owned(),
                hardware: "Test SDR SN1".to_owned(),
                gain,
                bias_tee: Some(false),
            },
        ))
    });
    let free = Arc::new(AtomicU64::new(u64::MAX));
    let space = Arc::clone(&free);
    let free_space: FreeSpace = Arc::new(move |_: &Path| Some(space.load(Ordering::Relaxed)));
    let recordings = Recordings::new(
        dir.clone(),
        limits,
        opener,
        free_space,
        ThreadManager::new(),
        "SatWebReceiver test".to_owned(),
    );
    // The writer runs at a lowered priority and on a saturated machine it can wait for a long
    // time to be scheduled: the tests check what a stop produces, not how soon the scheduler
    // lets the writer end. `stop` reports a writer that did not finish in time
    // (`a_writer_that_does_not_finish_in_time_is_reported_not_summarized_as_lost`).
    recordings.set_stop_timeout(WAIT);
    Rig {
        recordings,
        feeds,
        free,
        dir,
    }
}

fn limits() -> RecordingLimits {
    RecordingLimits {
        max_bytes: 1 << 30,
        max_duration: Duration::from_secs(3600),
        min_free_bytes: 1 << 20,
    }
}

impl Rig {
    fn feed(&self) -> Sender<IqBlock> {
        self.feeds.lock().unwrap().pop().unwrap().1
    }

    fn meta(&self, id: &str) -> Value {
        let text = std::fs::read(self.dir.join(format!("{id}.sigmf-meta"))).unwrap();
        serde_json::from_slice(&text).unwrap()
    }

    fn data(&self, id: &str) -> Vec<u8> {
        std::fs::read(self.dir.join(format!("{id}.sigmf-data"))).unwrap()
    }

    fn wait_ended(&self, id: &str) -> RecordingSummary {
        let deadline = Instant::now() + WAIT;
        loop {
            let summary = self
                .recordings
                .list()
                .unwrap()
                .into_iter()
                .find(|s| s.id == id)
                .unwrap();
            if summary.state != RecordingState::Recording {
                return summary;
            }
            assert!(Instant::now() < deadline, "{id} did not end");
            thread::sleep(Duration::from_millis(5));
        }
    }
}

/// A `cs16` block whose samples are `seed`, `seed + 1`, … (I) and their negation (Q).
fn cs16_block(
    pool: &BlockPool<Cs16>,
    sequence: u64,
    frequency: u64,
    discontinuity: bool,
) -> IqBlock {
    let mut block = pool.try_acquire().unwrap();
    {
        let mut writer = block.write();
        for (n, sample) in writer.buffer_mut().iter_mut().enumerate() {
            let value = (sequence as i64 * BLOCK as i64 + n as i64) as i16;
            *sample = Cs16 {
                i: value,
                q: value.wrapping_neg(),
            };
        }
        writer.set_len(BLOCK).unwrap();
        *writer.metadata_mut() = BlockMetadata {
            sequence,
            sample_rate_hz: RATE,
            center_frequency_hz: frequency,
            monotonic_time: Some(Instant::now()),
            wall_time: Some(SystemTime::now()),
            discontinuity,
        };
    }
    IqBlock::from(block.freeze())
}

fn expected_bytes(sequences: impl IntoIterator<Item = u64>) -> Vec<u8> {
    let mut out = Vec::new();
    for sequence in sequences {
        for n in 0..BLOCK {
            let value = (sequence as i64 * BLOCK as i64 + n as i64) as i16;
            out.extend_from_slice(&value.to_le_bytes());
            out.extend_from_slice(&value.wrapping_neg().to_le_bytes());
        }
    }
    out
}

/// Pushes blocks paced so that a capacity of 64 never fills.
fn push_all(tx: &mut Sender<IqBlock>, pool: &BlockPool<Cs16>, sequences: std::ops::Range<u64>) {
    for sequence in sequences {
        loop {
            if pool.available() > 0 && tx.stats().len < 32 {
                break;
            }
            thread::sleep(Duration::from_micros(200));
        }
        assert!(
            tx.push(cs16_block(pool, sequence, 1_694_100_000, false))
                .is_queued()
        );
    }
}

fn wait_drained(tx: &Sender<IqBlock>) {
    let deadline = Instant::now() + WAIT;
    while tx.stats().len > 0 {
        assert!(Instant::now() < deadline);
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn a_recording_is_bit_exact_with_its_hash_and_metadata() {
    let rig = rig("exact", 64, limits());
    let started = rig.recordings.start("sdr-1", None).unwrap();
    assert_eq!(started.state, RecordingState::Recording);
    assert!(started.id.starts_with("iq-"));
    let mut tx = rig.feed();
    let pool = BlockPool::<Cs16>::new(64, BLOCK).unwrap();
    push_all(&mut tx, &pool, 0..40);
    wait_drained(&tx);
    let stopped = rig.recordings.stop(&started.id).unwrap();
    assert_eq!(stopped.state, RecordingState::Complete);
    assert_eq!(stopped.stop_reason.as_deref(), Some("requested"));
    assert_eq!(stopped.samples, 40 * BLOCK as u64);
    assert_eq!(stopped.losses, 0);

    let data = rig.data(&started.id);
    assert_eq!(data, expected_bytes(0..40));
    let meta = rig.meta(&started.id);
    let global = &meta["global"];
    assert_eq!(global["core:datatype"], "ci16_le");
    assert_eq!(global["core:sample_rate"], RATE);
    assert_eq!(global["core:hw"], "Test SDR SN1");
    assert_eq!(global["core:recorder"], "SatWebReceiver test");
    assert_eq!(global["core:extensions"][0]["name"], "swr");
    assert_eq!(global["swr:device"], "sdr-1");
    assert_eq!(global["swr:state"], "complete");
    let hash = Sha512::digest(&data)
        .iter()
        .fold(String::new(), |mut text, b| {
            use std::fmt::Write as _;
            let _ = write!(text, "{b:02x}");
            text
        });
    assert_eq!(global["core:sha512"], hash.as_str());
    let capture = &meta["captures"][0];
    assert_eq!(capture["core:sample_start"], 0);
    assert_eq!(capture["core:frequency"], 1_694_100_000.0);
    assert!(capture["core:datetime"].as_str().unwrap().ends_with('Z'));
    assert_eq!(capture["swr:gain"]["lna"], 12.0);
    assert_eq!(capture["swr:bias_tee"], false);
    assert_eq!(meta["annotations"].as_array().unwrap().len(), 0);
}

#[test]
fn every_native_format_is_written_unchanged() {
    for (name, block, expected) in [
        (
            "cu8",
            {
                let pool = BlockPool::<Cu8>::new(1, 2).unwrap();
                let mut b = pool.try_acquire().unwrap();
                b.write()
                    .copy_from(&[Cu8 { i: 1, q: 254 }, Cu8 { i: 127, q: 128 }])
                    .unwrap();
                b.write().metadata_mut().sample_rate_hz = RATE;
                IqBlock::from(b.freeze())
            },
            vec![1u8, 254, 127, 128],
        ),
        (
            "cf32",
            {
                let pool = BlockPool::<Cf32>::new(1, 1).unwrap();
                let mut b = pool.try_acquire().unwrap();
                b.write().copy_from(&[Cf32::new(0.5, -1.0)]).unwrap();
                b.write().metadata_mut().sample_rate_hz = RATE;
                IqBlock::from(b.freeze())
            },
            [0.5f32.to_le_bytes(), (-1.0f32).to_le_bytes()].concat(),
        ),
    ] {
        let rig = rig(&format!("format-{name}"), 4, limits());
        let id = rig.recordings.start("sdr", None).unwrap().id;
        let mut tx = rig.feed();
        tx.push(block);
        wait_drained(&tx);
        rig.recordings.stop(&id).unwrap();
        assert_eq!(rig.data(&id), expected, "{name}");
        let datatype = if name == "cu8" { "cu8" } else { "cf32_le" };
        assert_eq!(rig.meta(&id)["global"]["core:datatype"], datatype);
    }
}

#[test]
fn a_slow_writer_loses_blocks_that_are_annotated_and_the_producer_never_waits() {
    // A queue of one block and a burst far faster than any disk.
    let rig = rig("slow", 1, limits());
    let id = rig.recordings.start("sdr", None).unwrap().id;
    let mut tx = rig.feed();
    let pool = BlockPool::<Cs16>::new(8, BLOCK).unwrap();
    let start = Instant::now();
    let mut offered = 0u64;
    for sequence in 0..2_000u64 {
        if let Ok(mut block) = pool.try_acquire() {
            block.write().set_len(BLOCK).unwrap();
            *block.write().metadata_mut() = BlockMetadata {
                sequence,
                sample_rate_hz: RATE,
                center_frequency_hz: 1,
                ..BlockMetadata::default()
            };
            tx.push(IqBlock::from(block.freeze()));
            offered += 1;
        }
    }
    // A producer that waited for the writer would take as long as the disk: far beyond this
    // guard, which only has to survive a loaded machine.
    assert!(start.elapsed() < WAIT, "the producer waited");
    let stats = tx.stats();
    wait_drained(&tx);
    // The writer sees a drop only on the next block it receives: give it one after the burst.
    let tail = loop {
        if let Ok(mut block) = pool.try_acquire() {
            block.write().set_len(BLOCK).unwrap();
            *block.write().metadata_mut() = BlockMetadata {
                sequence: 2_000,
                sample_rate_hz: RATE,
                center_frequency_hz: 1,
                ..BlockMetadata::default()
            };
            break block;
        }
        thread::sleep(Duration::from_millis(1));
    };
    tx.push(IqBlock::from(tail.freeze()));
    offered += 1;
    wait_drained(&tx);
    let summary = rig.recordings.stop(&id).unwrap();
    assert!(stats.lost() > 0, "the burst overflowed the queue");
    assert!(summary.losses > 0);
    let meta = rig.meta(&id);
    let annotations = meta["annotations"].as_array().unwrap();
    assert_ne!(annotations.len(), 0);
    let mut lost_annotated = 0;
    for annotation in annotations {
        assert_eq!(annotation["core:label"], LOSS_LABEL);
        assert_eq!(annotation["swr:cause"], "queue");
        assert_eq!(
            annotation["core:sample_start"].as_u64().unwrap() % BLOCK as u64,
            0
        );
        lost_annotated += annotation["swr:lost_blocks"].as_u64().unwrap();
    }
    let written = summary.samples / BLOCK as u64;
    // Drops after the last delivered block are counted by the queue, not seen by the writer.
    assert!(written + lost_annotated <= offered);
    assert!(lost_annotated <= stats.lost());
}

#[test]
fn an_acquisition_loss_and_a_retune_are_recorded() {
    let rig = rig("retune", 64, limits());
    let id = rig.recordings.start("sdr", None).unwrap().id;
    let mut tx = rig.feed();
    let pool = BlockPool::<Cs16>::new(8, BLOCK).unwrap();
    tx.push(cs16_block(&pool, 0, 100, false));
    tx.push(cs16_block(&pool, 1, 100, true));
    tx.push(cs16_block(&pool, 2, 200, false));
    wait_drained(&tx);
    rig.recordings.stop(&id).unwrap();
    let meta = rig.meta(&id);
    let annotation = &meta["annotations"][0];
    assert_eq!(annotation["swr:cause"], "acquisition");
    assert_eq!(annotation["core:sample_start"], BLOCK as u64);
    let captures = meta["captures"].as_array().unwrap();
    assert_eq!(captures.len(), 2);
    assert_eq!(captures[1]["core:sample_start"], 2 * BLOCK as u64);
    assert_eq!(captures[1]["core:frequency"], 200.0);
}

#[test]
fn limits_stop_the_recording() {
    // Size: 1 MiB holds 64 blocks of 4096 cs16 samples (16 KiB each).
    let rig_size = rig(
        "size",
        64,
        RecordingLimits {
            max_bytes: 1 << 20,
            ..limits()
        },
    );
    let id = rig_size.recordings.start("sdr", None).unwrap().id;
    let mut tx = rig_size.feed();
    let pool = BlockPool::<Cs16>::new(64, BLOCK).unwrap();
    push_all(&mut tx, &pool, 0..70);
    let summary = rig_size.wait_ended(&id);
    assert_eq!(summary.stop_reason.as_deref(), Some("size_limit"));
    assert_eq!(summary.bytes, 1 << 20);
    assert_eq!(summary.state, RecordingState::Complete);

    // Duration: 1 s at 65 536 samples/s is 16 blocks.
    let rig_time = rig(
        "duration",
        64,
        RecordingLimits {
            max_duration: Duration::from_secs(1),
            ..limits()
        },
    );
    let id = rig_time.recordings.start("sdr", None).unwrap().id;
    let mut tx = rig_time.feed();
    push_all(&mut tx, &pool, 0..20);
    let summary = rig_time.wait_ended(&id);
    assert_eq!(summary.stop_reason.as_deref(), Some("duration_limit"));
    assert_eq!(summary.samples, 16 * BLOCK as u64);
}

#[test]
fn free_space_is_checked_before_and_during_a_recording() {
    let rig = rig("space", 64, limits());
    rig.free.store(1000, Ordering::Relaxed);
    assert!(matches!(
        rig.recordings.start("sdr", None),
        Err(RecordingError::LowSpace)
    ));
    rig.free.store(u64::MAX, Ordering::Relaxed);
    let id = rig.recordings.start("sdr", None).unwrap().id;
    rig.free.store(1000, Ordering::Relaxed);
    let summary = rig.wait_ended(&id);
    assert_eq!(summary.stop_reason.as_deref(), Some("low_space"));
}

#[test]
fn rate_and_format_changes_and_a_released_device_end_the_recording() {
    let rig = rig("changes", 64, limits());
    let pool = BlockPool::<Cs16>::new(8, BLOCK).unwrap();

    let id = rig.recordings.start("rate", None).unwrap().id;
    let mut tx = rig.feed();
    tx.push(cs16_block(&pool, 0, 1, false));
    let mut other = pool.try_acquire().unwrap();
    other.write().set_len(1).unwrap();
    other.write().metadata_mut().sample_rate_hz = RATE * 2.0;
    tx.push(IqBlock::from(other.freeze()));
    assert_eq!(
        rig.wait_ended(&id).stop_reason.as_deref(),
        Some("rate_changed")
    );

    let id = rig.recordings.start("format", None).unwrap().id;
    let mut tx = rig.feed();
    tx.push(cs16_block(&pool, 0, 1, false));
    let cu8 = BlockPool::<Cu8>::new(1, 1).unwrap();
    let mut block = cu8.try_acquire().unwrap();
    block.write().set_len(1).unwrap();
    block.write().metadata_mut().sample_rate_hz = RATE;
    tx.push(IqBlock::from(block.freeze()));
    assert_eq!(
        rig.wait_ended(&id).stop_reason.as_deref(),
        Some("format_changed")
    );

    let id = rig.recordings.start("released", None).unwrap().id;
    let tx = rig.feed();
    drop(tx);
    assert_eq!(
        rig.wait_ended(&id).stop_reason.as_deref(),
        Some("source_ended")
    );
}

#[test]
fn a_recording_interrupted_by_a_crash_stays_readable() {
    let rig = rig("crash", 64, limits());
    let id = rig.recordings.start("sdr", None).unwrap().id;
    let mut tx = rig.feed();
    let pool = BlockPool::<Cs16>::new(64, BLOCK).unwrap();
    // More than the 1 MiB write buffer, so data reached the file.
    push_all(&mut tx, &pool, 0..100);
    wait_drained(&tx);
    // The process "dies": another manager over the same directory finds the files.
    let after = Recordings::new(
        rig.dir.clone(),
        limits(),
        Arc::new(|_: &str| {
            Err(Box::new(swr_core::Error::new(
                "device",
                "device.not_connected",
                swr_core::ErrorClass::Conflict,
                "x",
            )))
        }),
        Arc::new(|_: &Path| None),
        ThreadManager::new(),
        "other".to_owned(),
    );
    let summary = after
        .list()
        .unwrap()
        .into_iter()
        .find(|s| s.id == id)
        .unwrap();
    assert_eq!(summary.state, RecordingState::Incomplete);
    let meta = rig.meta(&id);
    assert_eq!(meta["global"]["core:datatype"], "ci16_le");
    assert_eq!(meta["global"]["swr:state"], "recording");
    let data = rig.data(&id);
    assert!(data.len() >= 1 << 20);
    assert_eq!(data.len() % 4, 0, "only whole samples");
    assert_eq!(data, expected_bytes(0..100)[..data.len()]);
    rig.recordings.stop_all();
}

#[test]
fn the_manager_refuses_what_it_cannot_do_and_lists_newest_first() {
    let rig = rig("rules", 64, limits());
    assert!(matches!(
        rig.recordings.start("absent", None),
        Err(RecordingError::Source(e)) if e.code() == "device.not_connected"
    ));
    assert!(matches!(
        rig.recordings.start(
            "sdr",
            Some(RecordingLimits {
                max_bytes: 10,
                ..limits()
            })
        ),
        Err(RecordingError::InvalidLimit { .. })
    ));
    let first = rig.recordings.start("a", None).unwrap();
    assert!(matches!(
        rig.recordings.start("a", None),
        Err(RecordingError::AlreadyRecording)
    ));
    for device in ["b", "c", "d"] {
        rig.recordings.start(device, None).unwrap();
    }
    assert!(matches!(
        rig.recordings.start("e", None),
        Err(RecordingError::TooMany { limit: 4 })
    ));
    assert!(matches!(
        rig.recordings.stop("iq-unknown"),
        Err(RecordingError::NotFound)
    ));
    let listed = rig.recordings.list().unwrap();
    assert_eq!(listed.len(), 4);
    assert!(listed.windows(2).all(|w| w[0].id > w[1].id));
    assert!(listed.iter().all(|s| s.state == RecordingState::Recording));
    rig.recordings.stop_all();
    // The writers run at a low priority: on a loaded machine one can take longer than the stop
    // waits for, and finalizes its files afterwards. Wait for that, not for a time.
    let deadline = Instant::now() + WAIT;
    let listed = loop {
        let listed = rig.recordings.list().unwrap();
        if listed.iter().all(|s| s.stop_reason.is_some()) {
            break listed;
        }
        assert!(Instant::now() < deadline, "{listed:?}");
        thread::sleep(Duration::from_millis(10));
    };
    assert!(
        listed
            .iter()
            .all(|s| s.stop_reason.as_deref() == Some("shutdown")),
        "{listed:?}"
    );
    assert!(listed.iter().any(|s| s.id == first.id));
    // Files from elsewhere in the directory are not listed.
    std::fs::write(rig.dir.join("notes.sigmf-meta"), b"{}").unwrap();
    assert_eq!(rig.recordings.list().unwrap().len(), 4);
}

#[test]
fn a_writer_that_does_not_finish_in_time_is_reported_not_summarized_as_lost() {
    let rig = rig("late", 8, limits());
    let id = rig.recordings.start("sdr", None).unwrap().id;
    let mut tx = rig.feed();
    let pool = BlockPool::<Cs16>::new(4, BLOCK).unwrap();
    let mut block = pool.try_acquire().unwrap();
    block.write().set_len(BLOCK).unwrap();
    *block.write().metadata_mut() = BlockMetadata {
        sequence: 0,
        sample_rate_hz: RATE,
        center_frequency_hz: 1,
        ..BlockMetadata::default()
    };
    tx.push(IqBlock::from(block.freeze()));
    wait_drained(&tx);
    // The writer notices a stop at its next poll (100 ms): with no time to wait, `stop` cannot see
    // it finish. It says so, instead of answering with a summary that has no samples.
    rig.recordings.set_stop_timeout(Duration::ZERO);
    let error = rig.recordings.stop(&id).unwrap_err();
    assert_eq!(error.code(), "dsp.recording_stop_timeout");
    assert_eq!(error.class(), swr_core::ErrorClass::TemporarilyUnavailable);
    // The writer finishes the files by itself: the recording is listed, complete.
    let deadline = Instant::now() + WAIT;
    loop {
        let listed = rig.recordings.list().unwrap();
        if let Some(found) = listed.iter().find(|r| r.id == id)
            && found.state == RecordingState::Complete
        {
            assert_eq!(found.samples, BLOCK as u64);
            break;
        }
        assert!(Instant::now() < deadline, "the recording never completed");
        thread::sleep(Duration::from_millis(10));
    }
}

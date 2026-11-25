// SPDX-License-Identifier: GPL-3.0-or-later

//! The reference recording of task 288 (set `meteor-m2-lrpt-iq-72k-third-party`, Meteor-M N2
//! mode, QPSK 72k, third-party, external and not redistributable) through the demodulator and the
//! link decoder. Ignored by default: the file is external. Run with
//! `cargo test --release -p swr-plugin-meteor-lrpt --test reference_recording -- --ignored --nocapture`
//! after placing the file as `tests/data/meteor-lrpt/README.md` says (or under
//! `$SWR_REFERENCE_DATA/<set>/external/`). An absent file fails with "Not executed".

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::collections::BTreeMap;
use std::path::PathBuf;

use swr_core::{Cf32, Cs16};
use swr_decoder::frame::FrameHeader;
use swr_plugin_meteor_lrpt::demod::{DemodConfig, Demodulator};
use swr_plugin_meteor_lrpt::link::{LinkConfig, LinkDecoder};
use swr_plugin_meteor_lrpt::protocol::LrptMode;

const SET: &str = "meteor-m2-lrpt-iq-72k-third-party";
const FILE: &str = "external/meteor_m2_72k.wav";

fn path() -> PathBuf {
    let root = std::env::var_os("SWR_REFERENCE_DATA").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/meteor-lrpt"),
        PathBuf::from,
    );
    root.join(SET).join(FILE)
}

/// The samples and the rate of a 16-bit stereo (I, Q) WAV file: the `fmt ` and `data` chunks are
/// looked up, not assumed at fixed offsets.
fn read_wav(bytes: &[u8]) -> (u32, Vec<Cf32>) {
    assert_eq!(&bytes[..4], b"RIFF");
    assert_eq!(&bytes[8..12], b"WAVE");
    let mut at = 12;
    let mut rate = None;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let len = u32::from_le_bytes(bytes[at + 4..at + 8].try_into().unwrap()) as usize;
        let body = &bytes[at + 8..(at + 8 + len).min(bytes.len())];
        if id == b"fmt " {
            let channels = u16::from_le_bytes([body[2], body[3]]);
            let bits = u16::from_le_bytes([body[14], body[15]]);
            assert_eq!((channels, bits), (2, 16), "16-bit I/Q expected");
            rate = Some(u32::from_le_bytes(body[4..8].try_into().unwrap()));
        } else if id == b"data" {
            let raw: Vec<Cs16> = body
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| Cs16 {
                    i: i16::from_le_bytes([c[0], c[1]]),
                    q: i16::from_le_bytes([c[2], c[3]]),
                })
                .collect();
            let mut samples = vec![Cf32::default(); raw.len()];
            swr_dsp::cs16_to_cf32(&raw, &mut samples).unwrap();
            return (rate.unwrap(), samples);
        }
        at += 8 + len + (len & 1);
    }
    panic!("no data chunk");
}

#[derive(Default, Debug)]
struct Tally {
    frames: u64,
    valid: u64,
    phases: BTreeMap<u16, u64>,
    /// (version, spacecraft, virtual channel) of the valid frames.
    channels: BTreeMap<(u8, u8, u8), u64>,
    /// Frame counters of the first and the last valid frame.
    counters: Option<(u32, u32)>,
}

/// Measured on 2026-11-25 (task 289, `docs/modules/swr-plugin-meteor-lrpt.md#reference-recording`):
/// 924 frames, 922 valid, 2 uncorrectable at a 90° slip of the carrier loop, 2 lost, counters
/// 638 822 to 639 745 (the bounds of the manifest's `frames_valid` and `frames_uncorrectable`).
/// The bounds leave room for a change of the loops, not for a regression.
const MIN_VALID: u64 = 900;
const MAX_UNCORRECTABLE: u64 = 4;
const MAX_MEAN_ERROR_RATE: f64 = 0.002;

#[test]
#[ignore = "external reference recording (task 288); run with --ignored"]
fn ext_meteor_m2_reference_recording_decodes_to_corrected_frames() {
    let file = path();
    assert!(
        file.is_file(),
        "Not executed: {} is absent; obtain it as tests/data/meteor-lrpt/README.md says",
        file.display()
    );
    let bytes = std::fs::read(&file).unwrap();
    let (rate, samples) = read_wav(&bytes);
    assert_eq!(rate, 187_500);
    let mode = LrptMode::QPSK_72K;
    let mut demod = Demodulator::new(&mode, &DemodConfig::new(f64::from(rate))).unwrap();
    let mut link = LinkDecoder::new(&mode, &LinkConfig::default()).unwrap();
    let block = 65_536;
    let mut soft = vec![0i8; demod.max_outputs(block)];
    let mut tally = Tally::default();
    let mut offsets = Vec::new();
    for (k, chunk) in samples.chunks(block).enumerate() {
        let n = demod.process(chunk, &mut soft).unwrap();
        link.push(&soft[..n], &mut |f| {
            tally.frames += 1;
            *tally.phases.entry(f.phase.degrees()).or_default() += 1;
            if f.result.valid {
                tally.valid += 1;
                let h = FrameHeader::parse(f.data).unwrap();
                *tally
                    .channels
                    .entry((h.version, h.spacecraft_id, h.virtual_channel))
                    .or_default() += 1;
                let first = tally.counters.map_or(h.counter, |c| c.0);
                tally.counters = Some((first, h.counter));
            }
        });
        if k % 30 == 29 {
            offsets.push(demod.estimates().carrier_offset_hz.unwrap_or_default());
        }
    }
    let e = demod.estimates();
    let m = link.metrics();
    println!("{tally:?}");
    println!("carrier offset every 10.5 s (Hz): {offsets:.0?}");
    println!("final estimates: {e:?}");
    println!("{m:#?}");
    println!("mean Viterbi error rate: {:?}", m.mean_error_rate());

    assert!(e.carrier_locked && e.timing_locked, "{e:?}");
    assert!(tally.valid >= MIN_VALID, "{} valid frames", tally.valid);
    assert!(m.correction.frames_uncorrectable <= MAX_UNCORRECTABLE);
    assert!(m.mean_error_rate().unwrap() < MAX_MEAN_ERROR_RATE);
    // Every valid frame is on one virtual channel of a version-2 (AOS) structure.
    assert_eq!(tally.channels.len(), 1, "{:?}", tally.channels);
    // The counters of the valid frames and the frames counted lost cover the span exactly.
    let (first, last) = tally.counters.unwrap();
    assert_eq!(u64::from(last - first) + 1, tally.valid + m.frames_lost);
}

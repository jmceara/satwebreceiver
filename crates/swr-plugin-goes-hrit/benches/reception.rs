// SPDX-License-Identifier: GPL-3.0-or-later

//! Reception quality and cost on a recorded IQ file: the six demodulator stages, the frame
//! synchronizer and the concatenated decoder (Viterbi, Reed-Solomon) of the GOES-R HRIT chain, run
//! on a `cf32_le` recording (the data file of an IQ recording of the application).
//!
//! It answers two questions about a change of the demodulator or of the decoder, on the same
//! samples: is the reception as good (frames, channel error rate, Reed-Solomon corrections) and
//! what does it cost (time per input sample of each part).
//!
//! ```text
//! SWR_IQ_FILE=data/recordings/<id>.sigmf-data \
//!     cargo bench -p swr-plugin-goes-hrit --features test-support --bench reception
//! ```
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `SWR_IQ_FILE` | The recording (`cf32_le`); without it the benchmark reports "not executed" | — |
//! | `SWR_IQ_RATE` | Sample rate of the recording, samples per second | 3 000 000 |
//! | `SWR_IQ_SECONDS` | Seconds of the recording to process | all |
//! | `SWR_IQ_BLOCK` | Samples per unit fed to the first stage | the Raspberry Pi 4 profile's |
//! | `SWR_SOFT_OUT` | A file that receives the soft symbols (to compare two builds) | none |
//!
//! Plain timing; the file is read outside the timed sections. Results recorded in
//! `docs/modules/swr-plugin-goes-hrit.md#demodulator`.

#![allow(
    clippy::unwrap_used,
    clippy::print_stdout,
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::fs::File;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

use swr_core::{Cf32, Parameter, PerformanceProfile, ProfileId, ProfileOverrides, SelectionReason};
use swr_decoder::correction::ConcatenatedDecoder;
use swr_decoder::sync::{FrameSync, SyncOutput, write_frame};
use swr_plugin_goes_hrit::demod::DemodStage;
use swr_plugin_goes_hrit::demod::testing::StageChain;
use swr_plugin_goes_hrit::error_correction::correction_config;
use swr_plugin_goes_hrit::frame_sync::default_sync_config;
use swr_plugin_goes_hrit::protocol::HritCoding;

fn variable<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

// One linear measurement script: splitting it would only move the report lines around.
#[allow(clippy::too_many_lines)]
fn main() {
    let Ok(path) = std::env::var("SWR_IQ_FILE") else {
        println!("reception: not executed (SWR_IQ_FILE is not set)");
        return;
    };
    let rate: f64 = variable("SWR_IQ_RATE").unwrap_or(3_000_000.0);
    let limit: Option<f64> = variable("SWR_IQ_SECONDS");
    let mut profile =
        PerformanceProfile::catalog(ProfileId::RaspberryPi4, SelectionReason::Board, Some(4));
    if let Some(block) = variable::<u32>("SWR_IQ_BLOCK") {
        let mut overrides = ProfileOverrides::new();
        overrides.set(Parameter::BlockSizeSamples, block).unwrap();
        profile = profile.with_overrides(&overrides);
    }
    let block = profile.count(Parameter::BlockSizeSamples);
    let mut chain = StageChain::new(rate, &profile, &[]).unwrap();
    let mut sync = FrameSync::new(&default_sync_config().unwrap()).unwrap();
    let mut decoder =
        ConcatenatedDecoder::new(&correction_config(&HritCoding::GOES_R).unwrap()).unwrap();
    let mut soft_out = std::env::var("SWR_SOFT_OUT")
        .ok()
        .map(|p| File::create(p).unwrap());

    let mut file = File::open(&path).unwrap();
    let mut bytes = vec![0u8; block * 8];
    let mut samples = vec![Cf32::default(); block];
    let mut soft: Vec<i8> = Vec::with_capacity(block);
    let mut frame = vec![0u8; decoder.frame_symbols()];
    let mut symbols = vec![0i8; decoder.frame_symbols()];
    let (mut demod_time, mut sync_time, mut decode_time) =
        (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let (mut total, mut soft_total, mut abs_sum) = (0u64, 0u64, 0u64);
    let mut histogram = [0u64; 256];
    loop {
        if limit.is_some_and(|s| total as f64 >= s * rate) {
            break;
        }
        let mut filled = 0;
        while filled < bytes.len() {
            match file.read(&mut bytes[filled..]).unwrap() {
                0 => break,
                n => filled += n,
            }
        }
        let n = filled / 8;
        if n == 0 {
            break;
        }
        for (s, b) in samples.iter_mut().zip(bytes.as_chunks::<8>().0) {
            *s = Cf32::new(
                f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                f32::from_le_bytes([b[4], b[5], b[6], b[7]]),
            );
        }
        total += n as u64;
        soft.clear();
        let start = Instant::now();
        chain.push(&samples[..n], false, &mut |s| soft.extend_from_slice(s));
        demod_time += start.elapsed();
        soft_total += soft.len() as u64;
        for &s in &soft {
            histogram[usize::from(s.cast_unsigned())] += 1;
            abs_sum += u64::from(s.unsigned_abs());
        }
        if let Some(out) = soft_out.as_mut() {
            let raw: Vec<u8> = soft.iter().map(|s| s.cast_unsigned()).collect();
            out.write_all(&raw).unwrap();
        }
        let start = Instant::now();
        let mut decode = Duration::ZERO;
        sync.push(&soft, &mut |output| {
            if let SyncOutput::Frame(info, data) = output {
                let begun = Instant::now();
                write_frame(data, info.ambiguity, &mut frame);
                for (s, &b) in symbols.iter_mut().zip(&frame) {
                    *s = b.cast_signed();
                }
                let _ = decoder.decode(&symbols);
                decode += begun.elapsed();
            }
        });
        sync_time += start.elapsed().saturating_sub(decode);
        decode_time += decode;
    }

    let seconds = total as f64 / rate;
    let per_sample = |d: Duration| d.as_secs_f64() * 1e9 / total as f64;
    let share = |d: Duration| 100.0 * d.as_secs_f64() / seconds;
    println!(
        "{path}: {total} samples ({seconds:.1} s at {:.3} MS/s), units of {block} samples",
        rate / 1e6
    );
    println!(
        "demodulator       {:7.2} ns per input sample ({:5.2} % of one core in real time)",
        per_sample(demod_time),
        share(demod_time)
    );
    for (stage, time) in DemodStage::ALL.iter().zip(chain.stage_times()) {
        println!(
            "  {:<24} {:6.2} ns per input sample ({:5.2} %)",
            stage.kind(),
            per_sample(*time),
            share(*time)
        );
    }
    println!(
        "frame sync        {:7.2} ns per input sample ({:5.2} %)",
        per_sample(sync_time),
        share(sync_time)
    );
    println!(
        "error correction  {:7.2} ns per input sample ({:5.2} %)",
        per_sample(decode_time),
        share(decode_time)
    );
    let counters = decoder.counters();
    let sync_counters = sync.counters();
    let saturated = histogram[127] + histogram[129];
    println!(
        "soft symbols {soft_total} (mean magnitude {:.2}, saturated {:.3} %), sync {sync_counters:?}",
        abs_sum as f64 / soft_total.max(1) as f64,
        100.0 * saturated as f64 / soft_total.max(1) as f64,
    );
    println!(
        "frames {} valid {} corrected {} uncorrectable {}; Viterbi channel error rate {:.4} % \
         ({} of {}), Reed-Solomon symbols corrected {} ({:.3} per frame)",
        counters.frames,
        counters.frames_valid,
        counters.frames_corrected,
        counters.frames_uncorrectable,
        100.0 * counters.viterbi_corrected as f64 / counters.channel_symbols.max(1) as f64,
        counters.viterbi_corrected,
        counters.channel_symbols,
        counters.rs_corrected,
        counters.rs_corrected as f64 / counters.frames.max(1) as f64,
    );
    let estimates = chain.telemetry().snapshot();
    println!("estimates {estimates:?}");
}

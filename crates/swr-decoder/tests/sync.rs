// SPDX-License-Identifier: GPL-3.0-or-later

//! The frame synchronizer (task 079) on **synthetic** streams generated in the test (fixed seeds):
//! frames of random soft symbols carrying a known 52-symbol marker at offset 12, in both
//! polarities, with marker errors, inserted and removed symbols, gaps and noise alone. The
//! reference GOES vectors are tested in `swr-plugin-goes-hrit` and `crates/app`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

use proptest::prelude::*;
use swr_decoder::sync::{
    Ambiguity, FrameInfo, FrameSync, FrameSyncConfig, SyncOutput, SyncPattern, SyncState,
    Transition, write_frame,
};

const FRAME: usize = 2048;
const OFFSET: usize = 12;
const LEN: usize = 52;

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn marker() -> Vec<u8> {
    let mut rng = Rng(0x5EED_0079);
    (0..LEN).map(|_| (rng.next() >> 63) as u8).collect()
}

fn config() -> FrameSyncConfig {
    FrameSyncConfig {
        pattern: SyncPattern::new(&marker(), OFFSET).unwrap(),
        frame_symbols: FRAME,
        resolve_inversion: true,
        search_threshold: 8,
        track_threshold: 16,
        confirm: 2,
        tolerate: 3,
        slip_window: 2,
    }
}

/// One frame: random data, the marker at `OFFSET` with `errors` symbols flipped, negated when
/// `inverted`.
fn frame(rng: &mut Rng, errors: usize, inverted: bool) -> Vec<i8> {
    let mut symbols: Vec<i8> = (0..FRAME)
        .map(|_| if rng.next() >> 63 == 0 { 40 } else { -40 })
        .collect();
    for (k, &bit) in marker().iter().enumerate() {
        symbols[OFFSET + k] = if bit == 1 { -40 } else { 40 };
    }
    let mut flipped = 0;
    while flipped < errors {
        let k = OFFSET + rng.below(LEN as u64) as usize;
        if (symbols[k] > 0) == (marker()[k - OFFSET] == 0) {
            symbols[k] = -symbols[k];
            flipped += 1;
        }
    }
    if inverted {
        for s in &mut symbols {
            *s = -*s;
        }
    }
    symbols
}

#[derive(Debug, Default)]
struct Run {
    frames: Vec<(FrameInfo, Vec<i8>)>,
    transitions: Vec<Transition>,
}

fn collect(run: &mut Run) -> impl FnMut(SyncOutput<'_>) + '_ {
    move |o| match o {
        SyncOutput::Frame(info, symbols) => {
            let mut bytes = vec![0u8; symbols.len()];
            write_frame(symbols, info.ambiguity, &mut bytes);
            run.frames
                .push((*info, bytes.iter().map(|&b| b as i8).collect()));
        }
        SyncOutput::Transition(t) => run.transitions.push(t),
    }
}

fn sync_all(stream: &[i8], config: &FrameSyncConfig) -> (FrameSync, Run) {
    let mut sync = FrameSync::new(config).unwrap();
    let mut run = Run::default();
    sync.push(stream, &mut collect(&mut run));
    (sync, run)
}

/// A stream of `frames` frames after `lead` random symbols, polarities from `rng`.
fn stream(rng: &mut Rng, lead: usize, frames: usize, errors: usize) -> (Vec<i8>, Vec<Vec<i8>>) {
    let mut out: Vec<i8> = (0..lead)
        .map(|_| if rng.next() >> 63 == 0 { 40 } else { -40 })
        .collect();
    let mut canonical = Vec::new();
    for _ in 0..frames {
        let inverted = rng.next() >> 63 == 1;
        let f = frame(rng, errors, inverted);
        canonical.push(if inverted {
            f.iter().map(|s| -s).collect()
        } else {
            f.clone()
        });
        out.extend(f);
    }
    (out, canonical)
}

#[test]
fn every_frame_is_delivered_aligned_and_in_the_pattern_polarity() {
    let mut rng = Rng(1);
    let (input, canonical) = stream(&mut rng, 777, 30, 0);
    let (sync, run) = sync_all(&input, &config());
    // Locked on the second marker; every frame of the run, the first included, is delivered.
    assert_eq!(run.frames.len(), 30);
    for (k, (info, symbols)) in run.frames.iter().enumerate() {
        assert_eq!(info.start, (777 + k * FRAME) as u64);
        assert_eq!(info.distance, 0);
        assert!(info.marker_accepted);
        assert_eq!(symbols, &canonical[k], "frame {k}");
    }
    let inverted = run
        .frames
        .iter()
        .filter(|(i, _)| i.ambiguity == Ambiguity::Inverted)
        .count();
    assert!(
        inverted > 5 && inverted < 25,
        "both cases occur: {inverted}"
    );
    assert_eq!(
        run.transitions,
        [Transition {
            from: SyncState::Searching,
            to: SyncState::Locked,
            position: (777 + FRAME) as u64
        }]
    );
    let c = sync.counters();
    assert_eq!((c.frames, c.markers_accepted, c.acquisitions), (30, 30, 1));
    assert_eq!((c.slips, c.losses, c.markers_with_errors), (0, 0, 0));
    assert_eq!(sync.state(), SyncState::Locked);
}

#[test]
fn marker_errors_up_to_the_thresholds_are_accepted() {
    // Every marker with 8 errors: acquisition (threshold 8) and tracking.
    let mut rng = Rng(2);
    let (input, _) = stream(&mut rng, 100, 10, 8);
    let (sync, run) = sync_all(&input, &config());
    assert_eq!(run.frames.len(), 10);
    assert!(run.frames.iter().all(|(i, _)| i.distance == 8));
    assert_eq!(sync.counters().markers_with_errors, 10);
    // 9 errors: never acquired.
    let mut rng = Rng(3);
    let (input, _) = stream(&mut rng, 100, 10, 9);
    let (sync, run) = sync_all(&input, &config());
    assert!(run.frames.is_empty() && run.transitions.is_empty());
    assert_eq!(sync.state(), SyncState::Searching);
    // While locked, 16 errors are accepted and 17 are a tolerated miss.
    let mut rng = Rng(4);
    let mut input = stream(&mut rng, 100, 3, 0).0;
    input.extend(frame(&mut rng, 16, false));
    input.extend(frame(&mut rng, 17, true));
    input.extend(stream(&mut rng, 0, 3, 0).0);
    let (sync, run) = sync_all(&input, &config());
    assert_eq!(
        run.frames.len(),
        8,
        "the missed marker's frame is still delivered"
    );
    assert!(run.frames[3].1.len() == FRAME && run.frames[3].0.marker_accepted);
    assert_eq!(run.frames[3].0.distance, 16);
    assert!(!run.frames[4].0.marker_accepted);
    assert_eq!(run.frames[4].0.distance, 17);
    assert_eq!(sync.counters().markers_missed, 1);
    assert_eq!(
        run.transitions.len(),
        1,
        "one damaged marker does not drop the lock"
    );
}

#[test]
fn the_lock_is_lost_after_the_tolerated_misses_and_recovered() {
    let mut rng = Rng(5);
    let mut input = stream(&mut rng, 50, 4, 0).0;
    // 4 frames of noise (no marker): 3 tolerated misses, the 4th loses the lock.
    input.extend((0..4 * FRAME).map(|_| if rng.next() >> 63 == 0 { 40i8 } else { -40 }));
    let resume = input.len();
    input.extend(stream(&mut rng, 0, 5, 2).0);
    let (sync, run) = sync_all(&input, &config());
    let states: Vec<(SyncState, SyncState)> =
        run.transitions.iter().map(|t| (t.from, t.to)).collect();
    assert_eq!(
        states,
        [
            (SyncState::Searching, SyncState::Locked),
            (SyncState::Locked, SyncState::Lost),
            (SyncState::Lost, SyncState::Locked),
        ]
    );
    assert_eq!(run.transitions[1].position, (50 + 7 * FRAME) as u64);
    let c = sync.counters();
    assert_eq!((c.losses, c.acquisitions, c.markers_missed), (1, 2, 4));
    // 4 + 3 tolerated frames before the loss, then the 5 frames after the recovery.
    assert_eq!(run.frames.len(), 4 + 3 + 5);
    let after: Vec<u64> = run.frames[7..].iter().map(|(i, _)| i.start).collect();
    assert_eq!(after[0], resume as u64);
}

#[test]
fn inserted_and_removed_symbols_are_slips_that_realign_the_frames() {
    for (change, expected) in [(1i64, 1i64), (-1, -1), (2, 2)] {
        let mut rng = Rng(6);
        let (mut input, _) = stream(&mut rng, 300, 12, 1);
        // Inside frame 5 (after its marker): insert or remove symbols.
        let at = 300 + 5 * FRAME + 1000;
        if change > 0 {
            for _ in 0..change {
                input.insert(at, 40);
            }
        } else {
            input.remove(at);
        }
        let (sync, run) = sync_all(&input, &config());
        assert_eq!(run.frames.len(), 12, "change {change}");
        assert_eq!(run.frames[6].0.slip, expected);
        assert_eq!(
            run.frames[6].0.start as i64,
            (300 + 6 * FRAME) as i64 + expected
        );
        assert!(run.frames[6..].iter().all(|(i, _)| i.distance == 1));
        assert_eq!(sync.counters().slips, 1);
        assert_eq!(run.transitions.len(), 1, "no loss of lock");
    }
    // Beyond the window (3 symbols) the markers are missed and the lock is lost, then regained.
    let mut rng = Rng(7);
    let (mut input, _) = stream(&mut rng, 300, 14, 0);
    for _ in 0..3 {
        input.insert(300 + 5 * FRAME + 1000, 40);
    }
    let (sync, run) = sync_all(&input, &config());
    assert_eq!(sync.counters().losses, 1);
    assert_eq!(sync.state(), SyncState::Locked);
    assert_eq!(run.transitions.len(), 3);
}

/// Probability that a random 52-symbol word is within `t` of a pattern or its inverse.
fn false_candidate_rate(t: u32) -> f64 {
    let mut total = 0.0;
    let mut c = 1.0f64; // C(52, k)
    for k in 0..=t {
        if k > 0 {
            c = c * f64::from(52 - k + 1) / f64::from(k);
        }
        total += c;
    }
    2.0 * total / 2f64.powi(52)
}

#[test]
fn noise_alone_never_locks_and_candidates_follow_the_binomial_rate() {
    // 20 million random symbols (synthetic noise). Candidates at threshold 8: 2·P(Bin(52,½) ≤ 8)
    // per position ≈ 4.0·10⁻⁷, so about 8 expected; a false lock needs a second marker exactly one
    // frame later (4.0·10⁻⁷ per candidate).
    let mut rng = Rng(8);
    let mut sync = FrameSync::new(&config()).unwrap();
    let mut run = Run::default();
    let mut block = vec![0i8; 1 << 16];
    for _ in 0..305 {
        for s in &mut block {
            *s = (rng.next() >> 56) as i8;
        }
        sync.push(&block, &mut collect(&mut run));
    }
    assert!(run.frames.is_empty() && run.transitions.is_empty());
    let expected = false_candidate_rate(8) * sync.counters().symbols as f64;
    let rejected = sync.counters().candidates_rejected as f64;
    assert!(
        rejected <= expected * 3.0 + 3.0,
        "{rejected} candidates for {expected} expected"
    );
    assert!(expected > 1.0 && expected < 20.0, "{expected}");
}

#[test]
fn a_discontinuity_reports_the_loss_and_drops_the_incomplete_frame() {
    let mut rng = Rng(9);
    let (input, _) = stream(&mut rng, 10, 6, 0);
    let mut sync = FrameSync::new(&config()).unwrap();
    let mut run = Run::default();
    sync.push(&input[..10 + 3 * FRAME + 500], &mut collect(&mut run));
    assert_eq!(run.frames.len(), 3);
    sync.discontinuity(&mut collect(&mut run));
    assert_eq!(sync.state(), SyncState::Lost);
    // The rest after a gap: the frames there are found again from their markers.
    sync.push(&input[10 + 4 * FRAME..], &mut collect(&mut run));
    assert_eq!(run.frames.len(), 3 + 2);
    assert_eq!(run.transitions.len(), 3);
    assert_eq!(sync.counters().losses, 1);
    // Discontinuity while searching: no event.
    let mut sync = FrameSync::new(&config()).unwrap();
    let mut run = Run::default();
    sync.discontinuity(&mut collect(&mut run));
    assert_eq!(run.transitions, []);
    assert_eq!(sync.state(), SyncState::Searching);
}

#[test]
fn the_confirmation_count_delivers_the_confirming_frames() {
    for confirm in 1..=4 {
        let mut rng = Rng(10);
        let (input, canonical) = stream(&mut rng, 123, 8, 3);
        let (sync, run) = sync_all(
            &input,
            &FrameSyncConfig {
                confirm,
                ..config()
            },
        );
        assert_eq!(run.frames.len(), 8, "confirm {confirm}");
        assert_eq!(run.frames[0].1, canonical[0]);
        assert_eq!(
            run.transitions[0].position,
            (123 + (confirm as usize - 1) * FRAME) as u64
        );
        assert_eq!(sync.counters().markers_accepted, 8);
    }
    // A candidate not confirmed resumes the search after it.
    let mut rng = Rng(11);
    let mut input = frame(&mut rng, 0, false);
    input.extend((0..FRAME).map(|_| if rng.next() >> 63 == 0 { 40i8 } else { -40 }));
    input.extend(stream(&mut rng, 0, 3, 0).0);
    let (sync, run) = sync_all(&input, &config());
    assert!(sync.counters().candidates_rejected >= 1);
    assert_eq!(run.frames.len(), 3);
    assert_eq!(run.frames[0].0.start, (2 * FRAME) as u64);
}

#[test]
fn reset_returns_to_a_new_synchronizer() {
    let mut rng = Rng(12);
    let (input, _) = stream(&mut rng, 5, 5, 0);
    let (mut sync, first) = sync_all(&input, &config());
    sync.reset();
    assert_eq!(sync.state(), SyncState::Searching);
    assert_eq!(sync.counters(), swr_decoder::sync::SyncCounters::default());
    let mut again = Run::default();
    sync.push(&input, &mut collect(&mut again));
    assert_eq!(first.frames.len(), again.frames.len());
    assert_eq!(first.transitions, again.transitions);
}

#[test]
fn configurations_out_of_range_are_refused() {
    let base = config();
    let bad = [
        FrameSyncConfig {
            frame_symbols: 60,
            ..base
        },
        FrameSyncConfig {
            search_threshold: 52,
            ..base
        },
        FrameSyncConfig {
            track_threshold: 4,
            ..base
        },
        FrameSyncConfig { confirm: 0, ..base },
        FrameSyncConfig { confirm: 5, ..base },
        FrameSyncConfig {
            tolerate: 65,
            ..base
        },
        FrameSyncConfig {
            slip_window: 65,
            ..base
        },
    ];
    for c in bad {
        assert!(FrameSync::new(&c).is_err(), "{c:?}");
    }
    assert!(SyncPattern::new(&[], 0).is_err());
    assert!(SyncPattern::new(&[2], 0).is_err());
    assert!(SyncPattern::new(&[0; 65], 0).is_err());
}

/// Regression (task 086, found by the `frame_sync` fuzz target): a marker that slips earlier at every
/// frame brings consecutive frames as close as `frame_symbols - slip_window`, so
/// one push can deliver more than `symbols / frame_symbols` frames; `max_frames` must still bound
/// it.
#[test]
fn frames_brought_closer_by_slips_stay_within_max_frames() {
    let (frame, window) = (20usize, 9usize);
    let config = FrameSyncConfig {
        pattern: SyncPattern::new(&[1; 8], 0).unwrap(),
        frame_symbols: frame,
        resolve_inversion: false,
        search_threshold: 0,
        track_threshold: 0,
        confirm: 1,
        tolerate: 0,
        slip_window: window,
    };
    // Markers (8 negative symbols) every 14 symbols, positive symbols between: the nearest marker
    // to the expected position is always 6 symbols early (the next one is 8 late).
    let spacing = 14;
    let stream: Vec<i8> = (0..2_000)
        .map(|i| if i % spacing < 8 { -100 } else { 100 })
        .collect();
    let (sync, run) = sync_all(&stream, &config);
    let starts: Vec<u64> = run.frames.iter().map(|(info, _)| info.start).collect();
    assert!(
        starts.len() > stream.len() / frame + 6,
        "{} frames",
        starts.len()
    );
    assert!(starts.windows(2).all(|w| w[1] - w[0] == spacing as u64));
    assert!(
        starts.len() <= sync.max_frames(stream.len()),
        "{} frames, bound {}",
        starts.len(),
        sync.max_frames(stream.len())
    );
}

#[test]
fn hostile_input_never_panics() {
    // Deterministic fuzzing (same properties as the libFuzzer target `frame_sync`): random
    // configurations, lengths, values (−128 included), gaps and resets. No panic; every frame has
    // the frame length; at most `max_frames` frames per push.
    let mut rng = Rng(0xF022_0079);
    for round in 0..300 {
        let len = 1 + rng.below(64) as usize;
        let pattern: Vec<u8> = (0..len).map(|_| (rng.next() & 1) as u8).collect();
        let offset = rng.below(40) as usize;
        let frame_symbols = offset + len + 1 + rng.below(3000) as usize;
        let search = rng.below(len as u64) as u32;
        let config = FrameSyncConfig {
            pattern: SyncPattern::new(&pattern, offset).unwrap(),
            frame_symbols,
            resolve_inversion: rng.next() & 1 == 0,
            search_threshold: search,
            track_threshold: search + rng.below(len as u64 - u64::from(search)) as u32,
            confirm: 1 + rng.below(4) as u32,
            tolerate: rng.below(5) as u32,
            slip_window: (rng.below(8) as usize).min((frame_symbols - 1) / 2),
        };
        let mut sync = FrameSync::new(&config).unwrap();
        for _ in 0..20 {
            let n = rng.below(9000) as usize;
            let mut data: Vec<i8> = (0..n).map(|_| (rng.next() >> 56) as i8).collect();
            if round % 3 == 0 {
                // Plant markers sometimes, so locked paths are exercised too.
                let mut at = rng.below(frame_symbols as u64) as usize + offset;
                while at + len < data.len() {
                    for (k, &b) in pattern.iter().enumerate() {
                        data[at + k] = if b == 1 { -128 } else { 127 };
                    }
                    at += frame_symbols;
                }
            }
            let mut frames = 0usize;
            let bound = sync.max_frames(n);
            sync.push(&data, &mut |o| {
                if let SyncOutput::Frame(_, symbols) = o {
                    assert_eq!(symbols.len(), frame_symbols);
                    let mut out = vec![0u8; frame_symbols];
                    write_frame(symbols, Ambiguity::Inverted, &mut out);
                    frames += 1;
                }
            });
            assert!(frames <= bound, "{frames} > {bound}");
            match rng.below(10) {
                0 => sync.discontinuity(&mut |_| {}),
                1 => sync.reset(),
                _ => {}
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// Frames and transitions independent of how the stream is cut into pushes.
    #[test]
    fn output_does_not_depend_on_the_split(
        cuts in proptest::collection::vec(0usize..40_000, 0..16),
        seed in 1u64..1000
    ) {
        let mut rng = Rng(seed);
        let (mut input, _) = stream(&mut rng, 500, 16, 4);
        // A slip and a noisy stretch, so every path is exercised.
        input.insert(500 + 7 * FRAME + 100, 1);
        let whole = sync_all(&input, &config()).1;
        let mut sync = FrameSync::new(&config()).unwrap();
        let mut split = Run::default();
        let mut bounds: Vec<usize> = cuts.iter().map(|c| c % input.len()).collect();
        bounds.sort_unstable();
        bounds.push(input.len());
        let mut start = 0;
        for end in bounds {
            sync.push(&input[start..end], &mut collect(&mut split));
            start = end;
        }
        prop_assert_eq!(whole.transitions, split.transitions);
        prop_assert_eq!(whole.frames, split.frames);
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! The link summary of a Meteor pass (task 310) from readings built by hand.

#![allow(clippy::unwrap_used, clippy::float_cmp)]

use std::time::Duration;

use swr_decoder::correction::CorrectionCounters;
use swr_decoder::sync::{SyncCounters, SyncState};
use swr_plugin_meteor_lrpt::stages::ChannelProgress;

use super::*;

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn demod(locked: bool, offset: Option<f64>) -> DemodEstimates {
    DemodEstimates {
        carrier_locked: locked,
        carrier_metric: locked.then_some(0.8),
        carrier_offset_hz: offset,
        timing_locked: locked,
        timing_metric: locked.then_some(0.9),
        rate_deviation: 2.0e-6,
    }
}

fn link(valid: u64, uncorrectable: u64, lost: u64) -> LinkMetrics {
    LinkMetrics {
        state: SyncState::Locked,
        phase: None,
        correction: CorrectionCounters {
            frames: valid + uncorrectable,
            frames_valid: valid,
            frames_corrected: 3,
            frames_uncorrectable: uncorrectable,
            viterbi_corrected: 500,
            channel_symbols: 10_000,
            rs_corrected: 9,
            frames_refused: 0,
        },
        last_error_rate: None,
        frames_lost: lost,
        sync_direct: SyncCounters::default(),
        sync_rotated: SyncCounters::default(),
        handovers: 1,
    }
}

fn parsed(tracker: &LinkTracker) -> Value {
    serde_json::from_str(&tracker.summary().unwrap()).unwrap()
}

#[test]
fn nothing_observed_is_unavailable_and_an_empty_reading_is_not_an_observation() {
    let mut tracker = LinkTracker::new();
    assert!(tracker.is_empty());
    assert_eq!(tracker.summary(), None);
    tracker.observe(secs(2), &Reading::default());
    assert_eq!(tracker.summary(), None, "an empty reading changes nothing");
}

#[test]
fn a_pass_is_summarised_with_its_lock_time_offset_range_and_counts() {
    let mut tracker = LinkTracker::new();
    let at = |t, d, l| {
        (
            secs(t),
            Reading {
                demod: Some(d),
                link: l,
                ..Reading::default()
            },
        )
    };
    for (t, reading) in [
        at(2, demod(false, None), None),
        at(4, demod(true, Some(-400.0)), None),
        at(6, demod(true, Some(-100.0)), Some(link(10, 1, 0))),
        at(8, demod(false, Some(50.0)), Some(link(922, 2, 4))),
    ] {
        tracker.observe(t, &reading);
    }
    let s = parsed(&tracker);
    assert_eq!(s["version"], 1);
    assert_eq!(s["observations"], 4);
    assert_eq!(s["observedSeconds"], 8.0);
    assert_eq!(s["carrier"]["lockedFraction"], 0.5);
    assert_eq!(s["carrier"]["firstLockSeconds"], 4.0);
    assert_eq!(s["carrier"]["offsetHz"]["min"], -400.0);
    assert_eq!(s["carrier"]["offsetHz"]["max"], 50.0);
    assert!((s["carrier"]["offsetHz"]["mean"].as_f64().unwrap() - (-150.0)).abs() < 1e-9);
    assert_eq!(s["link"]["framesValid"], 922);
    assert_eq!(s["link"]["framesUncorrectable"], 2);
    assert_eq!(s["link"]["framesLost"], 4);
    assert_eq!(s["link"]["firstValidFrameSeconds"], 6.0);
    assert_eq!(s["link"]["syncState"], "locked");
    assert_eq!(s["link"]["meanViterbiErrorRate"], 0.05);
    assert!(
        s["estimates"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e == "link.meanViterbiErrorRate")
    );
}

#[test]
fn a_figure_no_stage_published_is_null_and_never_zero() {
    let mut tracker = LinkTracker::new();
    tracker.observe(
        secs(2),
        &Reading {
            demod: Some(demod(false, None)),
            ..Reading::default()
        },
    );
    let s = parsed(&tracker);
    assert!(s["carrier"]["offsetHz"].is_null());
    assert!(s["carrier"]["firstLockSeconds"].is_null());
    assert!(s["link"].is_null());
    assert!(s["packets"].is_null());
    assert!(s["images"].is_null());
    assert_eq!(
        s["carrier"]["lockedFraction"], 0.0,
        "measured: it never locked"
    );
    // A pass with no demodulator reading has no lock fraction at all.
    let mut only_frames = LinkTracker::new();
    only_frames.observe(
        secs(2),
        &Reading {
            link: Some(link(1, 0, 0)),
            ..Reading::default()
        },
    );
    assert!(parsed(&only_frames)["carrier"]["lockedFraction"].is_null());
}

#[test]
fn the_last_reading_of_each_stage_is_kept_when_a_later_one_lacks_it() {
    let mut tracker = LinkTracker::new();
    tracker.observe(
        secs(2),
        &Reading {
            link: Some(link(5, 0, 0)),
            packets: Some(PacketMetrics {
                packets: 40,
                packets_lost: 2,
                lost_estimate: true,
                ..PacketMetrics::default()
            }),
            ..Reading::default()
        },
    );
    tracker.observe(
        secs(4),
        &Reading {
            demod: Some(demod(true, Some(0.0))),
            ..Reading::default()
        },
    );
    let s = parsed(&tracker);
    assert_eq!(s["packets"]["delivered"], 40);
    assert_eq!(s["packets"]["lostIsEstimate"], true);
    assert_eq!(s["link"]["framesValid"], 5);
}

#[test]
fn channel_coverage_comes_from_the_segments_placed_and_missing() {
    let mut progress = ImageProgress::default();
    progress.channels[0] = ChannelProgress {
        channel: 2,
        segments_received: 90,
        segments_missing: 10,
    };
    let mut tracker = LinkTracker::new();
    tracker.observe(
        secs(2),
        &Reading {
            images: Some(progress),
            ..Reading::default()
        },
    );
    let s = parsed(&tracker);
    let channels = s["images"]["channels"].as_array().unwrap();
    assert_eq!(channels.len(), 1, "unused slots are left out");
    assert_eq!(channels[0]["channel"], 2);
    assert_eq!(channels[0]["coverage"], 0.9);
}

#[test]
fn a_stale_or_empty_report_cell_reads_as_nothing() {
    let reports = Reports::new(Duration::from_millis(10));
    assert!(
        Reading::of(&reports).demod.is_none(),
        "nothing published yet"
    );
    reports.demod.publish(demod(true, Some(1.0)));
    assert!(Reading::of(&reports).demod.is_some());
    std::thread::sleep(Duration::from_millis(120));
    assert!(
        Reading::of(&reports).demod.is_none(),
        "older than a few intervals"
    );
}

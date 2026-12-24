// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the spectrum service over a synthetic source: no device, no hardware.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use swr_core::{
    BlockPool, Cf32, ErrorClass, IqBlock, OverflowPolicy, Pushed, Sender, ThreadManager,
};

use super::*;

const RATE: f64 = 20_000.0;
const BLOCK: usize = 4096;

fn limits() -> FftLimits {
    FftLimits {
        max_size: 4096,
        max_frames_per_second: 30,
    }
}

/// A source that hands out one queue per device and keeps the producer ends for the test.
struct Bench {
    service: Spectrum,
    senders: Arc<Mutex<Vec<Sender<IqBlock>>>>,
    opened: Arc<AtomicUsize>,
    pool: BlockPool<Cf32>,
}

fn bench() -> Bench {
    let senders: Arc<Mutex<Vec<Sender<IqBlock>>>> = Arc::new(Mutex::new(Vec::new()));
    let opened = Arc::new(AtomicUsize::new(0));
    let (held, count) = (Arc::clone(&senders), Arc::clone(&opened));
    let source: SpectrumSource = Arc::new(move |device: &str| {
        if device == "missing" {
            return Err(Box::new(swr_core::Error::new(
                "device",
                "device.not_connected",
                ErrorClass::Conflict,
                "The device is not connected.",
            )));
        }
        let (sender, receiver) =
            swr_core::bounded(8, OverflowPolicy::DropOldest).map_err(|_| {
                Box::new(swr_core::Error::new(
                    "dsp",
                    "dsp.x",
                    ErrorClass::Internal,
                    "x",
                ))
            })?;
        held.lock().unwrap().push(sender);
        count.fetch_add(1, Ordering::SeqCst);
        Ok(receiver)
    });
    Bench {
        service: Spectrum::new(source, limits(), ThreadManager::new()),
        senders,
        opened,
        pool: BlockPool::new(256, BLOCK).unwrap(),
    }
}

/// A block of a complex tone `bin_offset` bins above the center of an FFT of `size`, at `level`
/// amplitude; sample `n` of the stream continues from `start`.
fn tone(pool: &BlockPool<Cf32>, start: usize, size: usize, bin_offset: i64, level: f32) -> IqBlock {
    let mut block = pool.try_acquire().unwrap();
    {
        let mut writer = block.write();
        let samples: Vec<Cf32> = (start..start + BLOCK)
            .map(|n| {
                #[allow(clippy::cast_precision_loss)]
                let phase =
                    2.0 * std::f64::consts::PI * (bin_offset as f64) * (n as f64) / size as f64;
                #[allow(clippy::cast_possible_truncation)]
                Cf32::new(
                    (f64::from(level) * phase.cos()) as f32,
                    (f64::from(level) * phase.sin()) as f32,
                )
            })
            .collect();
        writer.copy_from(&samples).unwrap();
        let metadata = writer.metadata_mut();
        metadata.sample_rate_hz = RATE;
        metadata.center_frequency_hz = 137_100_000;
    }
    IqBlock::Cf32(block.freeze())
}

fn push(bench: &Bench, index: usize, block: IqBlock) {
    let mut senders = bench.senders.lock().unwrap();
    if let Pushed::Closed(_) = senders[index].push(block) {
        panic!("the tap closed its subscription");
    }
}

fn config(size: usize, fps: u32) -> SpectrumConfig {
    SpectrumConfig {
        fft_size: size,
        window: Window::Hann,
        frames_per_second: fps,
        average: AverageConfig::default(),
    }
}

/// Feeds the tap with the tone until `frames` frames arrived or the time ran out.
fn feed_until(
    bench: &Bench,
    index: usize,
    subscription: &Subscription<Arc<SpectrumFrame>>,
    size: usize,
    bin_offset: i64,
    frames: usize,
) -> Vec<Arc<SpectrumFrame>> {
    let mut received = Vec::new();
    let mut start = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    while received.len() < frames {
        assert!(Instant::now() < deadline, "no frames");
        if bench.senders.lock().unwrap()[index].stats().len < 4 {
            push(
                bench,
                index,
                tone(&bench.pool, start, size, bin_offset, 1.0),
            );
            start += BLOCK;
        }
        while let Some(delivery) = subscription.try_recv() {
            received.push(delivery.event);
        }
        thread::sleep(Duration::from_millis(1));
    }
    received
}

#[test]
fn a_tone_lands_in_its_bin_with_the_metadata_of_the_stream() {
    let bench = bench();
    bench.service.configure("dev", config(1024, 20)).unwrap();
    let subscription = bench.service.subscribe(64);
    let lease = bench.service.acquire("dev").unwrap();
    assert_eq!(lease.device(), "dev");
    let frames = feed_until(&bench, 0, &subscription, 1024, 256, 3);
    for frame in &frames {
        assert_eq!(&*frame.device, "dev");
        assert_eq!(frame.bins.len(), 1024);
        assert!((frame.span_hz - RATE).abs() < f64::EPSILON);
        assert!((frame.center_frequency_hz - 137_100_000.0).abs() < f64::EPSILON);
        // DC-centered: 256 bins above the center is index 512 + 256, at 0 dBFS (240).
        let peak = frame
            .bins
            .iter()
            .enumerate()
            .max_by_key(|(_, v)| **v)
            .map(|(i, _)| i)
            .unwrap();
        assert_eq!(peak, 768);
        assert_eq!(frame.bins[peak], 240);
        // Far from the tone only the window's side lobes remain.
        assert!(frame.bins[100] < 100);
    }
    assert!(
        frames
            .windows(2)
            .all(|w| w[1].sequence == w[0].sequence + 1)
    );
    assert!(frames[0].discontinuity, "the first frame follows a start");
    assert!(!frames[2].discontinuity);
    let status = bench.service.status("dev");
    assert!(status.running);
    assert_eq!(status.consumers, 1);
    assert_eq!(status.sample_rate_hz, Some(RATE));
    assert_eq!(status.center_frequency_hz, Some(137_100_000.0));
    assert!(status.frames_published >= 3);
}

#[test]
fn the_tap_starts_with_the_first_lease_and_stops_with_the_last() {
    let bench = bench();
    assert!(!bench.service.status("dev").running);
    let first = bench.service.acquire("dev").unwrap();
    let second = bench.service.acquire("dev").unwrap();
    assert_eq!(bench.opened.load(Ordering::SeqCst), 1, "one source, shared");
    assert_eq!(bench.service.status("dev").consumers, 2);
    drop(first);
    assert!(second.is_live());
    assert!(bench.service.status("dev").running);
    drop(second);
    // The tap ends by itself within its polling interval and closes its subscription.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !bench.senders.lock().unwrap()[0].is_closed() {
        assert!(Instant::now() < deadline, "the tap did not stop");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(!bench.service.status("dev").running);
    // Wanted again, it starts anew with a new source.
    let again = bench.service.acquire("dev").unwrap();
    assert_eq!(bench.opened.load(Ordering::SeqCst), 2);
    assert!(again.is_live());
}

#[test]
fn a_device_that_cannot_be_opened_reports_its_own_error_and_starts_nothing() {
    let bench = bench();
    let error = bench.service.acquire("missing").unwrap_err();
    assert_eq!(error.code(), "device.not_connected");
    assert_eq!(error.class(), ErrorClass::Conflict);
    let core: swr_core::Error = error.into();
    assert_eq!(core.code(), "device.not_connected");
    assert!(!bench.service.status("missing").running);
}

#[test]
fn configuration_is_validated_against_the_profile_and_applied_to_a_running_tap() {
    let bench = bench();
    let service = &bench.service;
    assert_eq!(
        service.config("dev"),
        SpectrumConfig {
            fft_size: 2048,
            window: Window::Hann,
            frames_per_second: 15,
            average: AverageConfig::default()
        }
    );
    for (bad, code) in [
        (config(1000, 10), "dsp.fft_size_not_allowed"),
        (config(8192, 10), "dsp.fft_size_not_allowed"),
        (config(8, 10), "dsp.fft_size_not_allowed"),
        (config(1024, 0), "dsp.fft_rate_not_allowed"),
        (config(1024, 31), "dsp.fft_rate_not_allowed"),
    ] {
        let error = service.configure("dev", bad).unwrap_err();
        assert_eq!(error.code(), code, "{bad:?}");
    }
    // Nothing was stored by the refusals.
    assert_eq!(service.config("dev").fft_size, 2048);

    service.configure("dev", config(1024, 20)).unwrap();
    let subscription = service.subscribe(64);
    let _lease = service.acquire("dev").unwrap();
    let before = feed_until(&bench, 0, &subscription, 1024, 100, 2);
    assert_eq!(before[0].bins.len(), 1024);
    service.configure("dev", config(256, 20)).unwrap();
    assert_eq!(service.config("dev").fft_size, 256);
    // Frames of the new size follow; the tone of 100 bins of 1024 is 25 bins of 256.
    let after = feed_until(&bench, 0, &subscription, 1024, 100, 40);
    let frame = after.iter().find(|f| f.bins.len() == 256).unwrap();
    assert!(frame.discontinuity, "a reconfiguration is a break");
    let peak = frame
        .bins
        .iter()
        .enumerate()
        .max_by_key(|(_, v)| **v)
        .map(|(i, _)| i)
        .unwrap();
    assert_eq!(peak, 128 + 25);
}

#[test]
fn the_default_configuration_follows_a_low_profile() {
    let low = FftLimits {
        max_size: 1024,
        max_frames_per_second: 10,
    };
    let config = SpectrumConfig::default_for(&low);
    assert_eq!((config.fft_size, config.frames_per_second), (1024, 10));
    assert!(config.validate(&low).is_ok());
}

#[test]
fn a_consumer_that_never_reads_costs_the_tap_nothing() {
    let bench = bench();
    bench.service.configure("dev", config(256, 30)).unwrap();
    // A subscription of two frames that nobody reads.
    let stalled = bench.service.subscribe(2);
    let _lease = bench.service.acquire("dev").unwrap();
    let mut start = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    while bench.service.status("dev").frames_published < 40 {
        assert!(Instant::now() < deadline, "the tap slowed down");
        if bench.senders.lock().unwrap()[0].stats().len < 4 {
            push(&bench, 0, tone(&bench.pool, start, 256, 10, 1.0));
            start += BLOCK;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(stalled.len() <= 2, "the queue of a consumer is bounded");
    assert!(stalled.dropped_total() > 0, "its losses are counted");
}

#[test]
fn a_break_in_the_samples_is_flagged_on_the_next_frame() {
    let bench = bench();
    bench.service.configure("dev", config(256, 30)).unwrap();
    let subscription = bench.service.subscribe(64);
    let _lease = bench.service.acquire("dev").unwrap();
    let warm = feed_until(&bench, 0, &subscription, 256, 10, 3);
    assert!(!warm[2].discontinuity);
    // A block flagged by acquisition.
    let mut writable = bench.pool.try_acquire().unwrap();
    {
        let mut writer = writable.write();
        let samples = vec![Cf32::new(0.5, 0.0); BLOCK];
        writer.copy_from(&samples).unwrap();
        let metadata = writer.metadata_mut();
        metadata.sample_rate_hz = RATE;
        metadata.center_frequency_hz = 137_100_000;
        metadata.discontinuity = true;
    }
    push(&bench, 0, IqBlock::Cf32(writable.freeze()));
    let mut start = BLOCK;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut flagged_seen = false;
    while !flagged_seen {
        assert!(Instant::now() < deadline, "the break was not reported");
        if bench.senders.lock().unwrap()[0].stats().len < 4 {
            push(&bench, 0, tone(&bench.pool, start, 256, 10, 1.0));
            start += BLOCK;
        }
        while let Some(delivery) = subscription.try_recv() {
            flagged_seen |= delivery.event.discontinuity;
        }
        thread::sleep(Duration::from_millis(1));
    }
    assert!(bench.service.status("dev").discontinuities >= 1);
}

#[test]
fn a_retune_is_a_break_and_the_frame_carries_the_new_center() {
    let bench = bench();
    bench.service.configure("dev", config(256, 30)).unwrap();
    let subscription = bench.service.subscribe(64);
    let _lease = bench.service.acquire("dev").unwrap();
    feed_until(&bench, 0, &subscription, 256, 10, 2);
    let mut start = 0;
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut seen = None;
    while seen.is_none() {
        assert!(Instant::now() < deadline, "no frame after the retune");
        if bench.senders.lock().unwrap()[0].stats().len < 4 {
            let mut writable = bench.pool.try_acquire().unwrap();
            {
                let mut writer = writable.write();
                writer.copy_from(&vec![Cf32::new(0.1, 0.1); BLOCK]).unwrap();
                let metadata = writer.metadata_mut();
                metadata.sample_rate_hz = RATE;
                metadata.center_frequency_hz = 137_900_000;
            }
            push(&bench, 0, IqBlock::Cf32(writable.freeze()));
            start += BLOCK;
        }
        while let Some(delivery) = subscription.try_recv() {
            if delivery.event.center_frequency_hz > 137_500_000.0 && delivery.event.discontinuity {
                seen = Some(delivery.event);
            }
        }
        thread::sleep(Duration::from_millis(1));
    }
    let _ = start;
    assert!((seen.unwrap().center_frequency_hz - 137_900_000.0).abs() < f64::EPSILON);
}

#[test]
fn at_most_four_taps_run_at_once() {
    let bench = bench();
    let leases: Vec<_> = (0..MAX_TAPS)
        .map(|i| bench.service.acquire(&format!("dev{i}")).unwrap())
        .collect();
    let error = bench.service.acquire("one-too-many").unwrap_err();
    assert_eq!(error.code(), "dsp.spectrum_limit");
    assert_eq!(error.class(), ErrorClass::ResourceLimitExceeded);
    let core: swr_core::Error = error.into();
    assert_eq!(core.code(), "dsp.spectrum_limit");
    // A device that already runs can still be joined.
    assert!(bench.service.acquire("dev0").is_ok());
    drop(leases);
}

#[test]
fn stop_all_ends_every_tap() {
    let bench = bench();
    let lease = bench.service.acquire("dev").unwrap();
    bench.service.stop_all();
    assert!(!lease.is_live());
    assert!(bench.senders.lock().unwrap()[0].is_closed());
}

#[test]
fn error_codes_are_listed_and_valid() {
    for error in [
        SpectrumError::TooMany { limit: 4 },
        SpectrumError::Unavailable {
            detail: String::new(),
        },
    ] {
        assert!(
            crate::ERROR_CODES.contains(&error.code()),
            "{}",
            error.code()
        );
        let core: swr_core::Error = error.into();
        assert!(swr_core::is_valid_code("dsp", core.code()));
    }
}

fn averaged(mode: AverageMode) -> SpectrumConfig {
    SpectrumConfig {
        average: AverageConfig {
            mode,
            count: 3,
            time_constant_ms: 200,
        },
        ..config(1024, 20)
    }
}

#[test]
fn averaging_is_validated_and_every_frame_carries_the_noise_floor() {
    let bench = bench();
    let error = bench
        .service
        .configure(
            "dev",
            SpectrumConfig {
                average: AverageConfig {
                    count: 1,
                    ..AverageConfig::default()
                },
                ..config(1024, 20)
            },
        )
        .unwrap_err();
    assert_eq!(swr_core::Error::from(error).code(), "dsp.invalid_parameter");
    assert_eq!(
        bench.service.config("dev").average,
        AverageConfig::default()
    );

    bench.service.configure("dev", config(1024, 20)).unwrap();
    let subscription = bench.service.subscribe(64);
    let _lease = bench.service.acquire("dev").unwrap();
    let frames = feed_until(&bench, 0, &subscription, 1024, 256, 2);
    for frame in &frames {
        // One tone in 1024 bins: the median is the side-lobe floor, far under the tone.
        assert!(frame.noise_floor_db.is_finite());
        assert!(frame.noise_floor_db < -60.0, "{}", frame.noise_floor_db);
    }
}

#[test]
fn the_averaged_trace_keeps_a_steady_tone_and_a_block_publishes_once_per_block() {
    let bench = bench();
    bench
        .service
        .configure("dev", averaged(AverageMode::Block))
        .unwrap();
    let subscription = bench.service.subscribe(64);
    let _lease = bench.service.acquire("dev").unwrap();
    let frames = feed_until(&bench, 0, &subscription, 1024, 256, 3);
    for frame in &frames {
        // The mean of equal tone powers is the tone: 0 dBFS in its bin.
        assert_eq!(frame.bins[768], 240);
        assert!(frame.noise_floor_db < -60.0);
    }
    // The tap published one frame per three spectra it computed (sequence numbers count
    // published frames only).
    assert!(
        frames
            .windows(2)
            .all(|w| w[1].sequence == w[0].sequence + 1)
    );
}

#[test]
fn a_change_of_averaging_reaches_a_running_tap_and_exponential_publishes_every_spectrum() {
    let bench = bench();
    bench.service.configure("dev", config(1024, 20)).unwrap();
    let subscription = bench.service.subscribe(256);
    let _lease = bench.service.acquire("dev").unwrap();
    let _ = feed_until(&bench, 0, &subscription, 1024, 256, 1);
    bench
        .service
        .configure("dev", averaged(AverageMode::Exponential))
        .unwrap();
    // Frames computed before the tap saw the change may still be queued: read until the flagged
    // frame of the reconfiguration and two more arrive.
    let mut frames = Vec::new();
    let flagged = loop {
        frames.extend(feed_until(&bench, 0, &subscription, 1024, 256, 1));
        if let Some(at) = frames.iter().position(|f| f.discontinuity)
            && frames.len() >= at + 3
        {
            break at;
        }
        assert!(frames.len() < 200, "the reconfiguration was never flagged");
    };
    let after = &frames[flagged..];
    for frame in after {
        assert_eq!(frame.bins[768], 240);
    }
}

fn band_around_the_tone() -> QualityBand {
    // The tone is 256 bins of 1 024 above the center: a quarter of the sample rate.
    QualityBand {
        center_hz: 137_100_000.0 + RATE / 4.0,
        bandwidth_hz: 2_000.0,
    }
}

#[test]
fn the_quality_band_is_measured_on_every_frame_and_follows_changes_of_a_running_tap() {
    let bench = bench();
    bench.service.configure("dev", config(1024, 20)).unwrap();
    assert_eq!(bench.service.quality_band("dev"), None);
    let subscription = bench.service.subscribe(256);
    let _lease = bench.service.acquire("dev").unwrap();
    // No band: no measurement.
    let frames = feed_until(&bench, 0, &subscription, 1024, 256, 1);
    assert!(frames.iter().all(|f| f.quality.is_none()));
    assert_eq!(bench.service.quality("dev"), None);

    // The band is applied without restarting the FFT (no break is flagged by it).
    bench
        .service
        .set_quality_band("dev", Some(band_around_the_tone()))
        .unwrap();
    assert_eq!(
        bench.service.quality_band("dev"),
        Some(band_around_the_tone())
    );
    let mut measured = Vec::new();
    while measured.len() < 2 {
        measured.extend(
            feed_until(&bench, 0, &subscription, 1024, 256, 1)
                .into_iter()
                .filter(|f| f.quality.is_some()),
        );
        assert!(measured.len() < 200 && !measured.iter().any(|f| f.discontinuity));
    }
    for frame in &measured {
        let quality = frame.quality.unwrap();
        // A full-scale complex tone is 0 dBFS in the channel, whatever the window.
        assert!(
            quality.channel_power_dbfs.abs() < 0.3,
            "{}",
            quality.channel_power_dbfs
        );
        assert_eq!(quality.level, QualityLevel::Good);
        assert!(quality.band.bandwidth_hz > 1_900.0 && quality.band.bandwidth_hz < 2_100.0);
        assert!((quality.band.center_hz - band_around_the_tone().center_hz).abs() < 100.0);
    }
    let reading = bench.service.quality("dev").expect("a measurement");
    assert!(reading.quality.channel_power_dbfs.abs() < 0.3);

    // A band in the span but away from the tone holds almost no power.
    bench
        .service
        .set_quality_band(
            "dev",
            Some(QualityBand {
                center_hz: 137_100_000.0 - RATE / 4.0,
                bandwidth_hz: 2_000.0,
            }),
        )
        .unwrap();
    let mut away = Vec::new();
    for _ in 0..200 {
        away = feed_until(&bench, 0, &subscription, 1024, 256, 1)
            .into_iter()
            .filter_map(|f| f.quality)
            .filter(|q| q.channel_power_dbfs < -30.0)
            .collect();
        if !away.is_empty() {
            break;
        }
    }
    assert!(!away.is_empty(), "the new band was never measured");

    // Cleared: frames carry nothing and the resource is empty.
    bench.service.set_quality_band("dev", None).unwrap();
    assert_eq!(bench.service.quality_band("dev"), None);
    assert_eq!(bench.service.quality("dev"), None);
}

#[test]
fn a_quality_band_is_validated_and_a_new_tap_starts_with_the_band_of_its_device() {
    let bench = bench();
    for bad in [
        QualityBand {
            center_hz: 0.0,
            bandwidth_hz: 1_000.0,
        },
        QualityBand {
            center_hz: 137_100_000.0,
            bandwidth_hz: f64::NAN,
        },
    ] {
        let error = bench
            .service
            .set_quality_band("dev", Some(bad))
            .unwrap_err();
        assert_eq!(swr_core::Error::from(error).code(), "dsp.invalid_parameter");
    }
    assert_eq!(bench.service.quality_band("dev"), None);
    bench
        .service
        .set_quality_band("dev", Some(band_around_the_tone()))
        .unwrap();
    bench.service.configure("dev", config(1024, 20)).unwrap();
    // The band is not part of the FFT configuration: changing one keeps the other.
    assert_eq!(
        bench.service.quality_band("dev"),
        Some(band_around_the_tone())
    );
    let subscription = bench.service.subscribe(64);
    let _lease = bench.service.acquire("dev").unwrap();
    let frames = feed_until(&bench, 0, &subscription, 1024, 256, 1);
    assert!(frames.iter().all(|f| f.quality.is_some()));
}

/// Blocks of white noise of power `noise` and a tone of amplitude 1 a quarter of the rate above the
/// center, from a fixed seed, in a closed queue.
fn noisy_tone(pool: &BlockPool<Cf32>, blocks: usize, noise: f64) -> Receiver<IqBlock> {
    let (mut sender, receiver) = swr_core::bounded(blocks, OverflowPolicy::DropOldest).unwrap();
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut uniform = move || {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        #[allow(clippy::cast_precision_loss)]
        let unit = (state >> 11) as f64 / (1_u64 << 53) as f64;
        unit.max(1e-12)
    };
    for index in 0..blocks {
        let mut block = pool.try_acquire().unwrap();
        {
            let mut writer = block.write();
            let samples: Vec<Cf32> = (0..BLOCK)
                .map(|n| {
                    #[allow(clippy::cast_precision_loss)]
                    let phase = std::f64::consts::FRAC_PI_2 * ((index * BLOCK + n) % 4) as f64;
                    // Box-Muller: half of the power in each component.
                    let radius = (-noise * uniform().ln()).sqrt();
                    let angle = 2.0 * std::f64::consts::PI * uniform();
                    #[allow(clippy::cast_possible_truncation)]
                    Cf32::new(
                        (phase.cos() + radius * angle.cos()) as f32,
                        (phase.sin() + radius * angle.sin()) as f32,
                    )
                })
                .collect();
            writer.copy_from(&samples).unwrap();
            let metadata = writer.metadata_mut();
            metadata.sample_rate_hz = RATE;
            metadata.center_frequency_hz = 137_100_000;
        }
        let _ = sender.push(IqBlock::Cf32(block.freeze()));
    }
    receiver
}

#[test]
fn a_probe_measures_the_ratio_of_a_known_signal_and_noise() {
    let pool = BlockPool::new(16, BLOCK).unwrap();
    let band = band_around_the_tone();
    // Tone of power 1 over the noise of a 2 kHz band of a 20 kHz stream: 1 / (noise / 10).
    for (noise, expected) in [(1.0, 10.0), (0.1, 20.0), (3.162_277_66, 5.0)] {
        let mut source = noisy_tone(&pool, 8, noise);
        let quality = measure_band(&mut source, &limits(), band, Duration::from_secs(10)).unwrap();
        assert!(
            (quality.snr_db - expected).abs() < 0.5,
            "{} dB, expected {expected}",
            quality.snr_db
        );
    }
}

#[test]
fn a_probe_without_enough_samples_or_with_the_band_outside_the_span_measures_nothing() {
    let pool = BlockPool::new(16, BLOCK).unwrap();
    // One block is less than the spectra of a measurement, and the stream then ends.
    let mut short = noisy_tone(&pool, 1, 1.0);
    let second = Duration::from_secs(1);
    assert!(measure_band(&mut short, &limits(), band_around_the_tone(), second).is_none());
    let mut outside = noisy_tone(&pool, 8, 1.0);
    let band = QualityBand {
        center_hz: 1_694_100_000.0,
        bandwidth_hz: 2_000.0,
    };
    assert!(measure_band(&mut outside, &limits(), band, second).is_none());
}

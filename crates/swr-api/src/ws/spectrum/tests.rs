// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the spectrum channel without a device: the parameters, the binary format, the
//! reduction to the width of a client, the rate gate, the degradation and the bounded delivery.
//! The frames are injected into the spectrum service (`test-support`); the end to end path from
//! the simulated driver is in `tests/spectrum.rs`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use swr_core::{
    ErrorClass, IqBlock, OverflowPolicy, Sender, ShutdownSignal, ThreadManager, Treatment,
};
use swr_dsp::fft::FftLimits;
use swr_dsp::spectrum::{Spectrum, SpectrumSource};
use tokio::runtime::Handle;

use super::*;
use crate::limits::WsLimits;
use crate::ws::channels::ChannelRegistry;
use crate::ws::hub::Hub;
use crate::ws::queue::Message;
use crate::ws::stats::WsCounters;

const DEVICE: &str = "simulated:sn:SIM-unit";

fn limits() -> FftLimits {
    FftLimits {
        max_size: 4096,
        max_frames_per_second: 30,
    }
}

/// A service whose taps read queues the test keeps open, so that a lease stays live.
fn service() -> (Spectrum, Arc<Mutex<Vec<Sender<IqBlock>>>>) {
    let senders: Arc<Mutex<Vec<Sender<IqBlock>>>> = Arc::new(Mutex::new(Vec::new()));
    let held = Arc::clone(&senders);
    let source: SpectrumSource = Arc::new(move |_device: &str| {
        let (sender, receiver) =
            swr_core::bounded(4, OverflowPolicy::DropOldest).map_err(|_| {
                Box::new(swr_core::Error::new(
                    "dsp",
                    "dsp.spectrum_unavailable",
                    ErrorClass::Internal,
                    "x",
                ))
            })?;
        held.lock().unwrap().push(sender);
        Ok(receiver)
    });
    (
        Spectrum::new(source, limits(), ThreadManager::new()),
        senders,
    )
}

fn frame(device: &str, sequence: u64, at: Instant, bins: Vec<u8>) -> SpectrumFrame {
    SpectrumFrame {
        device: Arc::from(device),
        sequence,
        time: UNIX_EPOCH + Duration::from_secs(1_700_000_000) + Duration::from_millis(sequence),
        instant: at,
        center_frequency_hz: 137_100_000.0,
        span_hz: 250_000.0,
        discontinuity: false,
        noise_floor_db: -87.25,
        quality: None,
        bins: bins.into_boxed_slice(),
    }
}

fn flat(len: usize, level: u8) -> Vec<u8> {
    vec![level; len]
}

fn params(width: usize, max_fps: Option<u32>) -> SpectrumParams {
    SpectrumParams {
        device: DEVICE.to_owned(),
        width,
        max_fps,
    }
}

// ---- parameters -------------------------------------------------------------------------------

#[allow(clippy::needless_pass_by_value)] // the call sites build the value in place
fn map(value: serde_json::Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

#[test]
fn the_device_is_required_and_the_other_parameters_have_defaults() {
    let parsed = parse_params(Some(&map(json!({"device": DEVICE})))).unwrap();
    assert_eq!(parsed, params(DEFAULT_WIDTH, None));
    let full = parse_params(Some(&map(
        json!({"device": DEVICE, "width": 640, "maxFps": 10, "unknown": true}),
    )))
    .unwrap();
    assert_eq!(full, params(640, Some(10)));
    // `null` is the same as absent.
    let nulls = parse_params(Some(&map(
        json!({"device": DEVICE, "width": null, "maxFps": null}),
    )))
    .unwrap();
    assert_eq!(nulls, params(DEFAULT_WIDTH, None));
}

#[test]
fn every_invalid_parameter_is_named() {
    let fields = |value: serde_json::Value| match parse_params(Some(&map(value))) {
        Err(WsError::MalformedMessage(problems)) => {
            problems.iter().map(|p| p.field).collect::<Vec<_>>()
        }
        other => panic!("{other:?}"),
    };
    assert_eq!(fields(json!({})), ["params.device"]);
    assert_eq!(
        fields(json!({"device": "not a device id"})),
        ["params.device"]
    );
    assert_eq!(fields(json!({"device": 7})), ["params.device"]);
    assert_eq!(
        fields(json!({"device": DEVICE, "width": 15})),
        ["params.width"]
    );
    assert_eq!(
        fields(json!({"device": DEVICE, "width": MAX_WIDTH + 1})),
        ["params.width"]
    );
    assert_eq!(
        fields(json!({"device": DEVICE, "width": "wide"})),
        ["params.width"]
    );
    assert_eq!(
        fields(json!({"device": DEVICE, "width": -4})),
        ["params.width"]
    );
    assert_eq!(
        fields(json!({"device": DEVICE, "maxFps": 0})),
        ["params.maxFps"]
    );
    assert_eq!(
        fields(json!({"device": DEVICE, "maxFps": 2.5})),
        ["params.maxFps"]
    );
    assert_eq!(
        fields(json!({"width": 4, "maxFps": 0})),
        ["params.device", "params.width", "params.maxFps"]
    );
    assert!(matches!(
        parse_params(None),
        Err(WsError::MalformedMessage(p)) if p[0].field == "params.device"
    ));
    for width in [MIN_WIDTH, MAX_WIDTH] {
        assert!(parse_params(Some(&map(json!({"device": DEVICE, "width": width})))).is_ok());
    }
}

// ---- the binary format ------------------------------------------------------------------------

fn message(payload: &[u8], binary_id: u16, seq: u64, dropped: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    write_binary_header(
        &mut bytes,
        SPECTRUM_FRAME_KIND,
        binary_id,
        seq,
        UNIX_EPOCH + Duration::from_millis(1_700_000_000_123),
        dropped,
    );
    bytes.extend_from_slice(payload);
    bytes
}

#[test]
fn a_frame_survives_the_round_trip_with_every_field() {
    let mut bins: Vec<u8> = (0..=255).collect();
    bins.extend(0..=255);
    let mut source = frame(DEVICE, 41, Instant::now(), bins.clone());
    source.discontinuity = true;
    let mut payload = Vec::new();
    encode_payload(&source, 512, false, &mut payload);
    assert_eq!(payload.len(), SPECTRUM_HEADER_LEN + 512);
    let bytes = message(&payload, 3, 9, 2);
    assert_eq!(bytes.len(), BINARY_HEADER_LEN + payload.len());
    assert_eq!(
        &bytes[..4],
        [BINARY_FORMAT_VERSION, SPECTRUM_FRAME_KIND, 3, 0]
    );

    let (header, decoded) = decode_message(&bytes).unwrap();
    assert_eq!(
        header,
        BinaryHeader {
            version: BINARY_FORMAT_VERSION,
            kind: 1,
            binary_id: 3,
            seq: 9,
            time_ms: 1_700_000_000_123,
            dropped: 2
        }
    );
    assert!((decoded.center_frequency_hz - 137_100_000.0).abs() < f64::EPSILON);
    assert!((decoded.span_hz - 250_000.0).abs() < f64::EPSILON);
    assert_eq!(decoded.frame_sequence, 41);
    assert_eq!(decoded.source_bins, 512);
    assert_eq!(decoded.captured_us, 1_700_000_000_041_000);
    assert!((decoded.floor_db - -120.0).abs() < f32::EPSILON);
    assert!((decoded.step_db - 0.5).abs() < f32::EPSILON);
    assert!(decoded.discontinuity);
    assert_eq!(decoded.noise_floor_db, Some(-87.25));
    assert_eq!(decoded.bins, bins);
    assert_eq!(decoded.dbfs(240), Some(0.0));
    assert_eq!(decoded.dbfs(0), Some(-120.0));
    assert_eq!(decoded.dbfs(512), None);
}

#[test]
fn a_frame_of_format_version_1_is_still_read_without_a_noise_floor() {
    let bins: Vec<u8> = (0..32).collect();
    let source = frame(DEVICE, 5, Instant::now(), bins.clone());
    let mut payload = Vec::new();
    encode_payload(&source, 32, false, &mut payload);
    // Version 1 had no noise floor: its spectrum header ended after the reserved bytes.
    let mut old = payload[..SPECTRUM_HEADER_LEN_1].to_vec();
    old.extend_from_slice(&payload[SPECTRUM_HEADER_LEN..]);
    let mut bytes = message(&old, 3, 9, 0);
    bytes[0] = BINARY_FORMAT_VERSION_1;
    let (header, decoded) = decode_message(&bytes).unwrap();
    assert_eq!(header.version, 1);
    assert_eq!(decoded.noise_floor_db, None);
    assert_eq!(decoded.frame_sequence, 5);
    assert_eq!(decoded.bins, bins);
    // A version 2 header cut to the old length is a damaged frame, not a version 1 one.
    bytes[0] = BINARY_FORMAT_VERSION;
    assert_eq!(decode_message(&bytes), Err(FrameError::Length));
}

fn quality_sample() -> swr_dsp::spectrum::SignalQuality {
    use swr_dsp::spectrum::{QualityBand, QualityLevel, SignalQuality};
    SignalQuality {
        band: QualityBand {
            center_hz: 137_100_000.0 + 25_000.0,
            bandwidth_hz: 40_000.0,
        },
        bins: 41,
        channel_power_dbfs: -31.5,
        noise_power_dbfs: -52.25,
        noise_density_dbfs_hz: -98.0,
        snr_db: 20.75,
        occupied_bandwidth_hz: Some(33_000.0),
        level: QualityLevel::Good,
    }
}

#[test]
fn the_quality_block_survives_the_round_trip_and_is_absent_without_a_band() {
    let bins: Vec<u8> = (0..=255).collect();
    let mut source = frame(DEVICE, 1, Instant::now(), bins.clone());
    let mut payload = Vec::new();
    encode_payload(&source, 256, false, &mut payload);
    let (_, decoded) = decode_message(&message(&payload, 3, 1, 0)).unwrap();
    assert_eq!(decoded.quality, None);
    assert_eq!(payload[48] & FLAG_QUALITY, 0);

    source.quality = Some(quality_sample());
    encode_payload(&source, 256, false, &mut payload);
    assert_eq!(payload[48] & FLAG_QUALITY, FLAG_QUALITY);
    let (_, decoded) = decode_message(&message(&payload, 3, 1, 0)).unwrap();
    assert_eq!(decoded.quality, Some(quality_sample()));
    assert_eq!(decoded.bins, bins);

    // No occupied bandwidth is carried as not a number and read back as none.
    let mut weak = quality_sample();
    weak.occupied_bandwidth_hz = None;
    weak.level = swr_dsp::spectrum::QualityLevel::None;
    source.quality = Some(weak);
    encode_payload(&source, 256, false, &mut payload);
    let (_, decoded) = decode_message(&message(&payload, 3, 1, 0)).unwrap();
    assert_eq!(decoded.quality, Some(weak));
}

#[test]
fn a_frame_of_format_version_2_is_still_read_without_a_quality_block() {
    let bins: Vec<u8> = (0..32).collect();
    let mut source = frame(DEVICE, 5, Instant::now(), bins.clone());
    source.quality = Some(quality_sample());
    let mut payload = Vec::new();
    encode_payload(&source, 32, false, &mut payload);
    let mut old = payload[..SPECTRUM_HEADER_LEN_2].to_vec();
    old.extend_from_slice(&payload[SPECTRUM_HEADER_LEN..]);
    let mut bytes = message(&old, 3, 9, 0);
    bytes[0] = BINARY_FORMAT_VERSION_2;
    let (header, decoded) = decode_message(&bytes).unwrap();
    assert_eq!(header.version, 2);
    assert_eq!(decoded.noise_floor_db, Some(-87.25));
    assert_eq!(decoded.quality, None);
    assert_eq!(decoded.bins, bins);
}

#[test]
fn a_width_above_the_fft_size_sends_the_whole_frame() {
    let source = frame(DEVICE, 0, Instant::now(), (0..100).collect());
    let mut payload = Vec::new();
    for asked in [100, 101, 5000] {
        encode_payload(&source, asked, false, &mut payload);
        let (_, decoded) = decode_message(&message(&payload, 1, 1, 0)).unwrap();
        assert_eq!(decoded.bins, source.bins.to_vec(), "{asked}");
    }
    encode_payload(&source, 0, false, &mut payload);
    let (_, decoded) = decode_message(&message(&payload, 1, 1, 0)).unwrap();
    assert_eq!(decoded.bins.len(), 1, "a width of 0 is read as 1");
}

#[test]
fn reduction_preserves_the_peaks_of_the_spectrum() {
    // A noise floor with three narrow carriers, each one bin wide.
    let mut bins = flat(4096, 40);
    for (position, level) in [(37, 200), (2048, 231), (4094, 180)] {
        bins[position] = level;
    }
    let source = frame(DEVICE, 0, Instant::now(), bins);
    let mut payload = Vec::new();
    for width in [MIN_WIDTH, 100, 640, 1000, 1024, 4000] {
        encode_payload(&source, width, false, &mut payload);
        let (_, decoded) = decode_message(&message(&payload, 1, 1, 0)).unwrap();
        assert_eq!(decoded.bins.len(), width);
        let mut peaks: Vec<u8> = decoded.bins.iter().copied().filter(|&v| v > 40).collect();
        peaks.sort_unstable();
        assert_eq!(peaks, [180, 200, 231], "width {width}");
    }
}

#[test]
fn damaged_messages_are_refused_without_panicking() {
    let source = frame(DEVICE, 0, Instant::now(), flat(64, 10));
    let mut payload = Vec::new();
    encode_payload(&source, 64, false, &mut payload);
    let good = message(&payload, 1, 1, 0);
    assert!(decode_message(&good).is_ok());
    assert_eq!(decode_message(&good[..10]), Err(FrameError::Truncated));
    assert_eq!(decode_message(&[]), Err(FrameError::Truncated));
    assert_eq!(
        decode_message(&good[..good.len() - 1]),
        Err(FrameError::Length)
    );
    let mut wrong_version = good.clone();
    wrong_version[0] = 4;
    assert_eq!(decode_message(&wrong_version), Err(FrameError::Version(4)));
    let mut wrong_kind = good.clone();
    wrong_kind[1] = 9;
    assert_eq!(decode_message(&wrong_kind), Err(FrameError::Kind(9)));
    for cut in 0..good.len() {
        let _ = decode_message(&good[..cut]);
    }
}

#[test]
fn the_header_wraps_the_sequence_and_saturates_the_losses() {
    let mut bytes = Vec::new();
    write_binary_header(
        &mut bytes,
        SPECTRUM_FRAME_KIND,
        7,
        u64::from(u32::MAX) + 5,
        UNIX_EPOCH,
        u64::MAX,
    );
    assert_eq!(bytes.len(), BINARY_HEADER_LEN);
    assert_eq!(u32::from_le_bytes(bytes[4..8].try_into().unwrap()), 4);
    assert_eq!(
        u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
        u32::MAX
    );
}

// ---- routes: rate, degradation, delivery ------------------------------------------------------

struct Bench {
    routes: SpectrumRoutes,
    service: Spectrum,
    _senders: Arc<Mutex<Vec<Sender<IqBlock>>>>,
    counters: Arc<WsCounters>,
}

impl Bench {
    fn new() -> Self {
        let (service, senders) = service();
        Self {
            routes: SpectrumRoutes::new(service.clone()),
            service,
            _senders: senders,
            counters: Arc::new(WsCounters::default()),
        }
    }

    /// A client with its own queue subscribed with `params`.
    fn client(&self, id: u64, params: &SpectrumParams, capacity: usize) -> Arc<ClientQueue> {
        let queue = Arc::new(ClientQueue::new(capacity, Arc::clone(&self.counters)));
        let channel: Arc<str> = Arc::from("spectrum.frames");
        queue.add_binary_channel(&channel, 1);
        let lease = self.service.acquire(&params.device).unwrap();
        self.routes
            .add(id, Route::new(Arc::clone(&queue), channel, params, lease));
        queue
    }
}

/// How many frames of a train spaced `gap` apart the client takes when it reads each one at once.
fn delivered(bench: &Bench, queue: &ClientQueue, frames: u64, gap: Duration, t: Treatment) -> u64 {
    let start = Instant::now();
    let mut count = 0;
    for n in 0..frames {
        let at = start + gap * u32::try_from(n).unwrap();
        bench
            .routes
            .dispatch(&frame(DEVICE, n, at, flat(256, 10)), t);
        if queue.pop().is_some() {
            count += 1;
        }
    }
    count
}

#[test]
fn a_client_without_a_limit_gets_every_frame_and_one_with_a_limit_gets_at_most_its_rate() {
    let bench = Bench::new();
    let free = bench.client(1, &params(128, None), 8);
    let limited = bench.client(2, &params(128, Some(10)), 8);
    let start = Instant::now();
    let (mut free_count, mut limited_count) = (0, 0);
    // 30 frames per second for 4 seconds.
    for n in 0..120_u32 {
        let at = start + Duration::from_micros(33_333) * n;
        bench.routes.dispatch(
            &frame(DEVICE, u64::from(n), at, flat(256, 10)),
            Treatment::Full,
        );
        free_count += u64::from(free.pop().is_some());
        limited_count += u64::from(limited.pop().is_some());
    }
    assert_eq!(free_count, 120);
    // 10 per second would be 40; the gate never lets more through, and a train that does not
    // divide evenly gives a little less, never half.
    assert!(
        (28..=40).contains(&limited_count),
        "the limited client got {limited_count}"
    );
    let stats = bench.routes.stats();
    assert_eq!(stats.frames_received, 120);
    assert_eq!(stats.frames_sent, 120 + limited_count);
    assert_eq!(stats.frames_rate_limited, 120 - limited_count);
}

#[test]
fn a_limit_above_the_rate_of_the_spectrum_changes_nothing() {
    let bench = Bench::new();
    let queue = bench.client(1, &params(128, Some(30)), 8);
    // Frames 33.3 ms apart are 30 per second: not a violation of 30 per second, jitter included.
    let count = delivered(
        &bench,
        &queue,
        60,
        Duration::from_millis(33),
        Treatment::Full,
    );
    assert_eq!(count, 60);
}

#[test]
fn degradation_lowers_the_rate_in_the_order_of_the_treatments() {
    let bench = Bench::new();
    let queue = bench.client(1, &params(128, None), 8);
    let gap = Duration::from_millis(50);
    let full = delivered(&bench, &queue, 80, gap, Treatment::Full);
    let reduced = delivered(&bench, &queue, 80, gap, Treatment::Reduced);
    let minimal = delivered(&bench, &queue, 80, gap, Treatment::Minimal);
    assert_eq!((full, reduced, minimal), (80, 40, 20));
    assert_eq!(stride_for(Treatment::Full), 1);
    assert_eq!(stride_for(Treatment::Reduced), 2);
    assert_eq!(stride_for(Treatment::Minimal), 4);
    assert_eq!(bench.routes.stats().frames_degraded, 40 + 60);
    // The load goes away: the rate comes back at once.
    assert_eq!(delivered(&bench, &queue, 20, gap, Treatment::Full), 20);
}

#[test]
fn clients_share_one_frame_at_their_own_widths_and_only_their_device() {
    let bench = Bench::new();
    let narrow = bench.client(1, &params(64, None), 8);
    let same = bench.client(2, &params(64, None), 8);
    let wide = bench.client(3, &params(200, None), 8);
    let whole = bench.client(4, &params(5000_usize.min(MAX_WIDTH), None), 8);
    let other = bench.client(
        5,
        &SpectrumParams {
            device: "simulated:sn:SIM-other".to_owned(),
            width: 64,
            max_fps: None,
        },
        8,
    );
    bench.routes.dispatch(
        &frame(DEVICE, 0, Instant::now(), flat(1024, 77)),
        Treatment::Full,
    );
    let size_of = |queue: &ClientQueue| match queue.pop().unwrap().event {
        Message::Binary(event) => (event.payload.len() - SPECTRUM_HEADER_LEN, event.payload),
        Message::Json(_) => panic!("a JSON event on the spectrum channel"),
    };
    let (narrow_bins, narrow_payload) = size_of(&narrow);
    let (same_bins, same_payload) = size_of(&same);
    assert_eq!((narrow_bins, same_bins), (64, 64));
    assert!(
        Arc::ptr_eq(&narrow_payload, &same_payload),
        "the reduction is done once per width"
    );
    assert_eq!(size_of(&wide).0, 200);
    assert_eq!(size_of(&whole).0, 1024, "never more bins than the FFT has");
    assert!(
        other.pop().is_none(),
        "another device's frames are not for this client"
    );
}

#[test]
fn a_client_that_never_reads_holds_one_frame_and_the_newest_wins() {
    let bench = Bench::new();
    let stalled = bench.client(1, &params(1024, None), 64);
    let reading = bench.client(2, &params(1024, None), 64);
    let start = Instant::now();
    let mut read = 0;
    for n in 0..500_u64 {
        let at = start + Duration::from_millis(30) * u32::try_from(n).unwrap();
        bench
            .routes
            .dispatch(&frame(DEVICE, n, at, flat(2048, 10)), Treatment::Full);
        assert!(
            stalled.len() <= 1,
            "the queue of a stalled client is bounded"
        );
        read += u64::from(reading.pop().is_some());
    }
    assert_eq!(read, 500, "a reading client loses nothing");
    let newest = stalled.pop().unwrap();
    assert_eq!(
        newest.dropped, 499,
        "the stalled client is told what it lost"
    );
    assert_eq!(newest.binary_id, Some(1));
    let Message::Binary(event) = newest.event else {
        panic!("a JSON event on the spectrum channel");
    };
    let (_, decoded) = decode_message(&message(&event.payload, 1, 1, 0)).unwrap();
    assert_eq!(
        decoded.frame_sequence, 499,
        "the newest frame replaced the others"
    );
    assert!(stalled.pop().is_none());
    let snapshot = bench.counters.snapshot();
    assert_eq!(snapshot.dropped_replaced, 499);
}

#[test]
fn a_break_reaches_the_client_even_when_its_frame_is_not_sent() {
    let bench = Bench::new();
    let queue = bench.client(1, &params(64, Some(10)), 8);
    let start = Instant::now();
    let decode = |out: crate::ws::queue::Outgoing| {
        let Message::Binary(event) = out.event else {
            panic!("a JSON event on the spectrum channel");
        };
        decode_message(&message(&event.payload, 1, 1, 0)).unwrap().1
    };
    bench
        .routes
        .dispatch(&frame(DEVICE, 0, start, flat(128, 10)), Treatment::Full);
    assert!(!decode(queue.pop().unwrap()).discontinuity);
    // A frame with a break arrives inside the interval of the limit: not sent.
    let mut broken = frame(DEVICE, 1, start + Duration::from_millis(30), flat(128, 10));
    broken.discontinuity = true;
    bench.routes.dispatch(&broken, Treatment::Full);
    assert!(queue.pop().is_none());
    // The next frame that is sent says so, and the one after it does not.
    bench.routes.dispatch(
        &frame(DEVICE, 2, start + Duration::from_millis(120), flat(128, 10)),
        Treatment::Full,
    );
    assert!(decode(queue.pop().unwrap()).discontinuity);
    bench.routes.dispatch(
        &frame(DEVICE, 3, start + Duration::from_millis(240), flat(128, 10)),
        Treatment::Full,
    );
    assert!(!decode(queue.pop().unwrap()).discontinuity);
}

#[test]
fn removing_a_route_releases_the_tap() {
    let bench = Bench::new();
    let _a = bench.client(1, &params(128, None), 4);
    let _b = bench.client(2, &params(128, None), 4);
    assert_eq!(bench.routes.len(), 2);
    assert_eq!(bench.service.status(DEVICE).consumers, 2);
    bench.routes.remove(1);
    assert_eq!(bench.service.status(DEVICE).consumers, 1);
    bench.routes.remove(2);
    bench.routes.remove(2);
    assert_eq!(bench.routes.len(), 0);
    assert!(!bench.service.status(DEVICE).running);
}

// ---- the hub ----------------------------------------------------------------------------------

fn hub_with(service: Option<Spectrum>) -> Hub {
    let hub = Hub::new(
        swr_core::EventBus::new(),
        ChannelRegistry::standard(),
        WsLimits::default(),
    );
    if let Some(service) = service {
        hub.attach_spectrum(service);
    }
    hub
}

fn device_params() -> Map<String, Value> {
    map(json!({"device": DEVICE, "width": 64}))
}

#[tokio::test]
async fn without_the_service_the_channel_is_not_implemented() {
    let hub = hub_with(None);
    let client = hub.admit().unwrap();
    let error = client
        .subscribe_spectrum(Some(&device_params()))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "api.not_implemented");
    assert_eq!(error.class(), ErrorClass::NotImplemented);
    assert!(hub.spectrum_stats().is_none());
}

#[tokio::test]
async fn a_binary_channel_cannot_be_subscribed_without_its_parameters() {
    let (service, _senders) = service();
    let hub = hub_with(Some(service));
    let client = hub.admit().unwrap();
    let error = client.subscribe("spectrum.frames").unwrap_err();
    assert!(matches!(&error, WsError::MalformedMessage(p) if p[0].field == "params"));
}

#[tokio::test]
async fn the_subscription_rules_hold_and_release_the_tap() {
    let (service, _senders) = service();
    let hub = hub_with(Some(service.clone()));
    let client = hub.admit().unwrap();
    let missing = client.subscribe_spectrum(None).await.unwrap_err();
    assert!(matches!(&missing, WsError::MalformedMessage(p) if p[0].field == "params.device"));
    assert_eq!(
        service.status(DEVICE).consumers,
        0,
        "an invalid request starts nothing"
    );

    let too_fast = map(json!({"device": DEVICE, "maxFps": 31}));
    let error = client
        .subscribe_spectrum(Some(&too_fast))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "dsp.fft_rate_not_allowed");
    assert_eq!(error.class(), ErrorClass::ResourceLimitExceeded);
    assert!(!error.is_violation());

    assert_eq!(
        client.subscribe_spectrum(Some(&device_params())).await,
        Ok(1)
    );
    assert_eq!(hub.spectrum_clients(), 1);
    assert_eq!(service.status(DEVICE).consumers, 1);
    assert_eq!(
        client.subscribe_spectrum(Some(&device_params())).await,
        Err(WsError::AlreadySubscribed)
    );
    assert_eq!(service.status(DEVICE).consumers, 1);

    client.unsubscribe("spectrum.frames").unwrap();
    assert_eq!(hub.spectrum_clients(), 0);
    assert_eq!(service.status(DEVICE).consumers, 0);
    assert_eq!(
        client.unsubscribe("spectrum.frames"),
        Err(WsError::NotSubscribed)
    );
    // Subscribing again takes the next binary identifier.
    assert_eq!(
        client.subscribe_spectrum(Some(&device_params())).await,
        Ok(2)
    );
    drop(client);
    assert_eq!(
        hub.spectrum_clients(),
        0,
        "a closed connection releases its route"
    );
    assert_eq!(service.status(DEVICE).consumers, 0);
}

#[tokio::test]
async fn a_device_that_cannot_be_opened_is_refused_with_its_own_error() {
    let source: SpectrumSource = Arc::new(|_| {
        Err(Box::new(swr_core::Error::new(
            "device",
            "device.not_connected",
            ErrorClass::Conflict,
            "The device is not connected.",
        )))
    });
    let service = Spectrum::new(source, limits(), ThreadManager::new());
    let hub = hub_with(Some(service));
    let client = hub.admit().unwrap();
    let error = client
        .subscribe_spectrum(Some(&device_params()))
        .await
        .unwrap_err();
    assert_eq!(error.code(), "device.not_connected");
    assert_eq!(error.class(), ErrorClass::Conflict);
    assert_eq!(hub.spectrum_clients(), 0);
    let text = crate::ws::protocol::render_error(Some("s1"), &error, "req-1");
    let value: Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["error"]["code"], "device.not_connected");
    assert_eq!(value["error"]["message"], "The device is not connected.");
}

#[tokio::test]
async fn the_forwarder_follows_the_degradation_level() {
    use swr_core::{DegradationController, DegradationThresholds, LoadSignal};
    let (service, _senders) = service();
    let hub = hub_with(Some(service.clone()));
    let mut controller = DegradationController::new(DegradationThresholds {
        elevated: 60,
        high: 75,
        critical: 90,
    });
    let shutdown = ShutdownSignal::new();
    let task = hub
        .start_spectrum(&Handle::current(), &shutdown, controller.state())
        .unwrap();
    let client = hub.admit().unwrap();
    client
        .subscribe_spectrum(Some(&device_params()))
        .await
        .unwrap();

    // Frames are offered one at a time, each taken by the forwarder before the next, as a spectrum
    // that keeps its rate does (a faster burst is lost by the bounded queue of the forwarder).
    let offered = std::cell::Cell::new(0_u64);
    let train = |from: u64| {
        let service = service.clone();
        let hub = hub.clone();
        let offered = &offered;
        async move {
            let start = Instant::now();
            for n in 0..40_u64 {
                service.inject(frame(
                    DEVICE,
                    from + n,
                    start + Duration::from_millis(50) * u32::try_from(n).unwrap(),
                    flat(256, 10),
                ));
                offered.set(offered.get() + 1);
                let deadline = std::time::Instant::now() + Duration::from_secs(10);
                while hub.spectrum_stats().unwrap().frames_received < offered.get() {
                    assert!(
                        std::time::Instant::now() < deadline,
                        "the frame was not taken"
                    );
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        }
    };
    train(0).await;
    assert_eq!(hub.spectrum_stats().unwrap().frames_sent, 40);

    // The load rises to `Elevated`: one frame in two.
    controller.update(LoadSignal {
        cpu_percent: Some(65),
        memory_used_percent: None,
        processing_queue_fill_percent: None,
    });
    train(100).await;
    assert_eq!(hub.spectrum_stats().unwrap().frames_sent, 40 + 20);

    // And to `High`: one in four.
    controller.update(LoadSignal {
        cpu_percent: Some(80),
        memory_used_percent: None,
        processing_queue_fill_percent: None,
    });
    train(200).await;
    assert_eq!(hub.spectrum_stats().unwrap().frames_sent, 40 + 20 + 10);
    assert_eq!(hub.spectrum_stats().unwrap().frames_lost, 0);
    assert!(client.queue().pop().is_some());

    shutdown.trigger();
    task.await.unwrap();
}

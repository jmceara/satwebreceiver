// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the spectrum API (task 048) over the simulated driver and a real WebSocket: the
//! resources, the frames a client receives at the configured rate and resolution, a client that
//! stops reading, the release of the tap, and the refusals. No hardware.

#![allow(clippy::unwrap_used, clippy::panic, clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

use axum::Router;
use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use swr_api::{
    AccessPolicy, ApiContext, ApiServer, Asset, AssetSource, ConfigServices, SdrServices,
    SystemStatus, decode_message, plan, router,
};
use swr_config::{ConfigManager, Settings};
use swr_core::{
    BuildInfo, BuildKind, EventBus, OsFamily, Platform, PlatformDescription, PlatformInfo,
    ProfileOverrides, Service, ShutdownSignal, StandardState, ThreadManager,
};
use swr_device::{
    AcquisitionSettings, ConnectionError, ConnectionManager, ConnectionSettings, ConsumerClass,
    DeviceId, DeviceManager, DiscoverySettings, DriverSource, ManualClock, SubscriberSpec,
};
use swr_dsp::fft::FftLimits;
use swr_dsp::spectrum::{Spectrum, SpectrumSource};
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSettings, GainLevel, GainMode, Hertz, SamplesPerSecond, StageGain,
};
use swr_sdr_hal::simulated::{
    self, InstalledUnit, Pacing, Profile, SignalConfig, SimulatedUnit, Tone,
};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{WebSocketStream, client_async};
use tower::ServiceExt;

const CENTER_HZ: u64 = 137_100_000;
const RATE: u64 = 250_000;
/// The tone sits a quarter of the span above the center.
const TONE_HZ: u64 = CENTER_HZ + RATE / 4;

struct NoAssets;

impl AssetSource for NoAssets {
    fn get(&self, _name: &str) -> Option<Asset> {
        None
    }
}

fn platform() -> Platform {
    Platform::from_description(
        PlatformDescription::from_identification(
            PlatformInfo::new(None, None, "x86_64", None),
            OsFamily::Linux,
        ),
        &ProfileOverrides::new(),
    )
}

fn base_context() -> ApiContext {
    ApiContext::new(
        BuildInfo::new("0.1.0", 1, "abc1234", BuildKind::Local, None),
        platform(),
        SystemStatus::new(StandardState::Running, UNIX_EPOCH),
        UNIX_EPOCH,
        Arc::new(NoAssets),
        AccessPolicy::loopback(),
        EventBus::new(),
    )
}

fn connections() -> ConnectionManager {
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings {
            simulated_devices_enabled: true,
            ..DiscoverySettings::default()
        },
        EventBus::new(),
    );
    ConnectionManager::with_clock(
        devices,
        ConnectionSettings {
            max_connected: 2,
            command_timeout: Duration::from_secs(5),
            open_timeout: Duration::from_secs(5),
            acquisition: AcquisitionSettings {
                block_samples: 4096,
                read_timeout: Duration::from_millis(5),
                ..AcquisitionSettings::default()
            },
            ..ConnectionSettings::default()
        },
        None,
        Arc::new(ManualClock::new()),
    )
}

/// The source the composition root gives the service (`crates/app/src/spectrum.rs`).
fn source(connections: ConnectionManager) -> SpectrumSource {
    Arc::new(move |device: &str| {
        let id = DeviceId::parse(device)
            .ok_or_else(|| Box::new(swr_core::Error::from(ConnectionError::NotListed)))?;
        let receiver = connections
            .subscribe(
                &id,
                &SubscriberSpec::new("spectrum", ConsumerClass::Spectrum, 4),
            )
            .map_err(|e| Box::new(swr_core::Error::from(e)))?;
        match connections.start_stream(&id) {
            Ok(()) | Err(ConnectionError::StreamBusy) => Ok(receiver),
            Err(error) => Err(Box::new(swr_core::Error::from(error))),
        }
    })
}

struct Rig {
    context: ApiContext,
    connections: ConnectionManager,
    spectrum: Spectrum,
}

fn rig() -> Rig {
    let connections = connections();
    let spectrum = Spectrum::new(
        source(connections.clone()),
        FftLimits {
            max_size: 65_536,
            max_frames_per_second: 30,
        },
        ThreadManager::new(),
    );
    let manager = Arc::new(ConfigManager::new(Settings::default(), EventBus::new()));
    let context = base_context()
        .with_config(ConfigServices::new(manager, None))
        .with_sdr(SdrServices::new(connections.clone()))
        .with_spectrum(spectrum.clone());
    Rig {
        context,
        connections,
        spectrum,
    }
}

/// A simulated unit with a tone a quarter of the span above the tuned center.
fn unit(name: &str) -> (InstalledUnit, DeviceId) {
    let installed = simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        signal: SignalConfig {
            tones: vec![Tone {
                frequency: Hertz(TONE_HZ),
                level_dbfs: -40.0,
            }],
            ..SignalConfig::default()
        },
        ..SimulatedUnit::new(name, Profile::Minimal)
    })
    .unwrap();
    let id = DeviceId::parse(&format!("simulated:sn:SIM-{name}")).unwrap();
    (installed, id)
}

fn tuning() -> DeviceSettings {
    DeviceSettings {
        frequency: Hertz(CENTER_HZ),
        sample_rate: SamplesPerSecond(RATE),
        bandwidth: None,
        gain: GainMode::Stages(vec![StageGain {
            stage: "tuner".to_owned(),
            level: GainLevel::Decibels(Decibels(20.0)),
        }]),
        agc: AgcSetting::Off,
        bias_tee: false,
        format: swr_core::SampleFormat::Cu8,
        device_settings: Vec::new(),
    }
}

/// Detects, connects and tunes a unit, as a reception pipeline or the device control would.
async fn connected(rig: &Rig, name: &str) -> (InstalledUnit, DeviceId) {
    let (installed, id) = unit(name);
    let connections = rig.connections.clone();
    let opened = id.clone();
    tokio::task::spawn_blocking(move || {
        connections.devices().scan_now();
        connections.connect(&opened).unwrap();
        connections.configure(&opened, &tuning()).unwrap();
    })
    .await
    .unwrap();
    (installed, id)
}

async fn call(
    app: &Router,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .method(method.clone())
        .uri(path)
        .header(header::HOST, "localhost:8787");
    if method != Method::GET {
        request = request
            .header(header::ORIGIN, "http://localhost:8787")
            .header(header::CONTENT_TYPE, "application/json");
    }
    let body = body.map_or_else(Body::empty, |v| Body::from(v.to_string()));
    let response = app
        .clone()
        .oneshot(request.body(body).unwrap())
        .await
        .unwrap();
    let (parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, 1 << 20).await.unwrap();
    (parts.status, serde_json::from_slice(&bytes).unwrap())
}

fn path(id: &DeviceId) -> String {
    format!("/api/v1/sdr/devices/{id}/spectrum")
}

// ---- the resources ----------------------------------------------------------------------------

#[tokio::test]
async fn without_the_service_the_resources_and_the_channel_answer_not_implemented() {
    let app = router(base_context().with_sdr(SdrServices::new(connections())));
    let (status, body) = call(
        &app,
        Method::GET,
        "/api/v1/sdr/devices/simulated:sn:A/spectrum",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
    let (status, _) = call(
        &app,
        Method::PUT,
        "/api/v1/sdr/devices/simulated:sn:A/spectrum",
        Some(json!({})),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::too_many_lines)] // one scenario: read, change, refuse, keep
async fn the_configuration_is_read_changed_and_validated_against_the_profile() {
    let rig = rig();
    let app = router(rig.context.clone());
    let (_unit, id) = unit("spec-config");
    rig.connections.devices().scan_now();

    let (status, body) = call(&app, Method::GET, &path(&id), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["device"], id.as_str());
    assert_eq!(
        body["config"],
        json!({"fftSize": 2048, "window": "hann", "framesPerSecond": 15, "averageMode": "off", "averageCount": 8, "averageTimeConstantMs": 1000})
    );
    assert_eq!(body["limits"]["fftSizeMin"], 16);
    assert_eq!(body["limits"]["fftSizeMax"], 65_536);
    assert_eq!(body["limits"]["maxFramesPerSecond"], 30);
    assert_eq!(
        body["limits"]["windows"],
        json!(["rectangular", "hann", "blackman_harris"])
    );
    assert_eq!(body["limits"]["widthMax"], 8192);
    assert_eq!(
        body["format"],
        json!({"version": 3, "floorDb": -120.0, "stepDb": 0.5})
    );
    assert_eq!(body["status"]["running"], false);
    assert_eq!(body["status"]["consumers"], 0);
    assert_eq!(body["status"]["framesPublished"], 0);

    // A partial change keeps the other values.
    let (status, body) = call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"fftSize": 4096, "window": "blackman_harris"})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        body["config"],
        json!({"fftSize": 4096, "window": "blackman_harris", "framesPerSecond": 15, "averageMode": "off", "averageCount": 8, "averageTimeConstantMs": 1000})
    );
    let (_, body) = call(&app, Method::GET, &path(&id), None).await;
    assert_eq!(body["config"]["fftSize"], 4096);
    // Another device is not affected.
    let (_other, other_id) = unit("spec-config-other");
    rig.connections.devices().scan_now();
    let (_, body) = call(&app, Method::GET, &path(&other_id), None).await;
    assert_eq!(body["config"]["fftSize"], 2048);

    // The platform profile bounds the values.
    for (change, code, status) in [
        (json!({"fftSize": 1000}), "dsp.fft_size_not_allowed", 429),
        (json!({"fftSize": 131_072}), "dsp.fft_size_not_allowed", 429),
        (json!({"fftSize": 8}), "dsp.fft_size_not_allowed", 429),
        (
            json!({"framesPerSecond": 0}),
            "dsp.fft_rate_not_allowed",
            429,
        ),
        (
            json!({"framesPerSecond": 31}),
            "dsp.fft_rate_not_allowed",
            429,
        ),
        (json!({"window": "kaiser"}), "api.malformed_body", 400),
        (json!({"fftSize": -1}), "api.malformed_body", 400),
        (json!({"fftSize": "big"}), "api.malformed_body", 400),
        (json!({"unknown": 1}), "api.malformed_body", 400),
        (json!({"averageMode": "median"}), "api.malformed_body", 400),
        (json!({"averageCount": 1}), "dsp.invalid_parameter", 400),
        (json!({"averageCount": 257}), "dsp.invalid_parameter", 400),
        (
            json!({"averageTimeConstantMs": 5}),
            "dsp.invalid_parameter",
            400,
        ),
    ] {
        let (got, body) = call(&app, Method::PUT, &path(&id), Some(change.clone())).await;
        assert_eq!(got.as_u16(), status, "{change}");
        assert_eq!(body["error"]["code"], code, "{change}");
    }
    // Nothing of the refused changes was kept.
    let (_, body) = call(&app, Method::GET, &path(&id), None).await;
    assert_eq!(
        body["config"],
        json!({"fftSize": 4096, "window": "blackman_harris", "framesPerSecond": 15, "averageMode": "off", "averageCount": 8, "averageTimeConstantMs": 1000})
    );

    // The averaging is changed field by field and both parameters are kept across modes.
    let (status, body) = call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"averageMode": "exponential", "averageTimeConstantMs": 250})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["config"]["averageMode"], "exponential");
    assert_eq!(body["config"]["averageTimeConstantMs"], 250);
    assert_eq!(body["config"]["averageCount"], 8);
    assert_eq!(
        body["limits"]["averageModes"],
        json!(["off", "block", "exponential"])
    );
    assert_eq!(body["limits"]["averageCountMax"], 256);
    let (_, body) = call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"averageMode": "block", "averageCount": 4})),
    )
    .await;
    assert_eq!(body["config"]["averageTimeConstantMs"], 250);
    call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"averageMode": "off"})),
    )
    .await;

    // A device that is neither detected nor configured has no spectrum.
    for method in [Method::GET, Method::PUT] {
        let body = (method == Method::PUT).then(|| json!({}));
        let (status, error) = call(
            &app,
            method,
            "/api/v1/sdr/devices/simulated:sn:SIM-nobody/spectrum",
            body,
        )
        .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(error["error"]["code"], "device.not_listed");
    }
    let (status, _) = call(
        &app,
        Method::GET,
        "/api/v1/sdr/devices/nonsense/spectrum",
        None,
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    rig.connections.shutdown(Duration::from_secs(10));
}

// ---- the channel ------------------------------------------------------------------------------

type Ws = WebSocketStream<TcpStream>;

async fn connect(addr: std::net::SocketAddr) -> Ws {
    let mut request = format!("ws://{addr}/api/v1/ws")
        .into_client_request()
        .unwrap();
    request
        .headers_mut()
        .insert("Origin", "http://localhost".parse().unwrap());
    let stream = TcpStream::connect(addr).await.unwrap();
    client_async(request, stream).await.unwrap().0
}

fn serve(context: ApiContext) -> (ApiServer, ShutdownSignal, std::net::SocketAddr) {
    let mut network = Settings::default().network;
    network.listen_address = std::net::Ipv4Addr::LOCALHOST.into();
    network.port = 0;
    let mut server = ApiServer::new(plan(&network), context);
    let shutdown = ShutdownSignal::new();
    server.start(shutdown.clone()).unwrap();
    let addr = server.local_addr().unwrap();
    (server, shutdown, addr)
}

async fn stop(server: ApiServer, shutdown: ShutdownSignal) {
    shutdown.trigger();
    tokio::task::spawn_blocking(move || {
        let mut server = server;
        server.stop();
    })
    .await
    .unwrap();
}

async fn next_message(ws: &mut Ws) -> Message {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(20), ws.next())
            .await
            .expect("timed out waiting for a message")
            .expect("the connection ended")
            .expect("the transport failed");
        if !matches!(message, Message::Ping(_) | Message::Pong(_)) {
            return message;
        }
    }
}

async fn next_json(ws: &mut Ws) -> Value {
    match next_message(ws).await {
        Message::Text(text) => serde_json::from_str(text.as_str()).unwrap(),
        other => panic!("expected text, got {other:?}"),
    }
}

async fn next_binary(ws: &mut Ws) -> Vec<u8> {
    loop {
        match next_message(ws).await {
            Message::Binary(bytes) => return bytes.to_vec(),
            Message::Text(_) => {}
            other => panic!("expected a binary frame, got {other:?}"),
        }
    }
}

async fn subscribe(ws: &mut Ws, params: Value) -> Value {
    ws.send(Message::text(
        json!({"type": "subscribe", "id": "s", "channel": "spectrum.frames", "params": params})
            .to_string(),
    ))
    .await
    .unwrap();
    next_json(ws).await
}

fn peak_of(bins: &[u8]) -> usize {
    bins.iter()
        .enumerate()
        .max_by_key(|(_, v)| **v)
        .map(|(i, _)| i)
        .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::too_many_lines)] // one scenario, each step commented
async fn a_client_receives_frames_of_the_device_at_the_configured_rate_and_width() {
    let rig = rig();
    let (_unit, id) = connected(&rig, "spec-frames").await;
    let app = router(rig.context.clone());
    let (status, _) = call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"fftSize": 1024, "window": "hann", "framesPerSecond": 20})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (server, shutdown, addr) = serve(rig.context.clone());
    let mut ws = connect(addr).await;

    let subscribed = subscribe(&mut ws, json!({"device": id.as_str(), "width": 256})).await;
    assert_eq!(subscribed["type"], "subscribed");
    assert_eq!(subscribed["channel"], "spectrum.frames");
    let binary_id = u16::try_from(subscribed["binaryId"].as_u64().unwrap()).unwrap();

    // The rate is a relation to what the producer counted, never a count of frames in a time: the
    // tap makes one frame per `stride` samples (the sample rate over the frames per second), so
    // the frames it published against the samples the device delivered say the rate at any speed
    // of the machine. The wait below is on a count; the deadline only bounds a hang.
    let samples_of = || rig.connections.acquisition(&id).unwrap().stream.samples;
    let first = decode_message(&next_binary(&mut ws).await).unwrap();
    assert_eq!(first.0.binary_id, binary_id);
    let before = rig.spectrum.status(id.as_str());
    let (samples_before, published_before) = (samples_of(), before.frames_published);
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut frames = Vec::new();
    while frames.len() < 40 {
        assert!(
            Instant::now() < deadline,
            "{} frames before the deadline",
            frames.len()
        );
        frames.push(decode_message(&next_binary(&mut ws).await).unwrap());
    }
    let stride = 250_000_u64 / 20;
    // Never faster than configured: a frame needs its `stride` samples, so from the start of the
    // tap the frames published are at most the samples the device delivered over the stride, plus
    // the first. A lost block makes the tap restart its window, whose first frame needs only the
    // FFT size, so each lost block can add one frame. The frames and the lost blocks are counted
    // before the samples are read, so a block in flight only makes the bound looser, never false.
    // (A count over a stretch would be false on a loaded machine: the tap may hold queued blocks
    // when the stretch starts.)
    let spectrum = rig.spectrum.status(id.as_str());
    let (published, restarts) = (spectrum.frames_published, spectrum.blocks_lost);
    let samples = samples_of();
    assert!(
        published >= 40 && published <= samples / stride + 1 + restarts,
        "{published} frames from {samples} samples and {restarts} lost blocks: faster than 20 frames per second of 250 kS/s"
    );
    // Not slower either: once the tap has caught up with the samples counted after the first
    // frame, it has published one frame per stride of them, give or take the frame in progress and
    // the blocks it lost (each lost block is a stretch of samples without frames).
    let status = rig.connections.acquisition(&id).unwrap();
    let block_samples = status.stream.samples / status.stream.blocks.max(1) + 1;
    let wanted = samples.saturating_sub(samples_before) / stride;
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let spectrum = rig.spectrum.status(id.as_str());
        let lost_frames = spectrum.blocks_lost * (block_samples / stride + 1);
        if spectrum.frames_published - published_before + lost_frames + 2 >= wanted {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "{} frames published since {published_before}, {wanted} wanted for {} samples",
            spectrum.frames_published,
            samples - samples_before
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    for (header, frame) in &frames {
        assert_eq!(
            (header.version, header.kind, header.binary_id),
            (3, 1, binary_id)
        );
        // The noise floor of the simulated receiver is far under the tone.
        let floor = frame.noise_floor_db.expect("format version 3 carries it");
        assert!(floor.is_finite() && floor < -40.0, "{floor}");
        assert_eq!(frame.bins.len(), 256, "reduced to the width asked for");
        assert_eq!(frame.source_bins, 1024);
        assert!((frame.span_hz - 250_000.0).abs() < 1.0);
        assert!((frame.center_frequency_hz - 137_100_000.0).abs() < 1.0);
        // The tone, a quarter of the span above the center, is at 3/4 of the 256 bins and well
        // above the noise floor, which the reduction did not hide.
        let peak = peak_of(&frame.bins);
        assert!((190..=194).contains(&peak), "the peak is at {peak}");
        let level = frame.dbfs(peak).unwrap();
        let floor = frame.dbfs(20).unwrap();
        assert!(
            level - floor > 25.0,
            "tone {level} dBFS over floor {floor} dBFS"
        );
    }
    // Sequence numbers count the messages of the connection without a gap for a client that
    // reads, and the frame numbers of the spectrum increase.
    for pair in frames.windows(2) {
        assert_eq!(pair[1].0.seq, pair[0].0.seq.wrapping_add(1));
        assert!(pair[1].1.frame_sequence > pair[0].1.frame_sequence);
        assert!(pair[1].0.time_ms >= pair[0].0.time_ms);
    }
    assert_eq!(frames[0].0.dropped, 0);

    // The status shows the tap at work.
    let (_, body) = call(&app, Method::GET, &path(&id), None).await;
    assert_eq!(body["status"]["running"], true);
    assert_eq!(body["status"]["consumers"], 1);
    assert_eq!(body["status"]["sampleRateHz"], 250_000.0);
    assert_eq!(body["status"]["centerFrequencyHz"], 137_100_000.0);
    assert!(body["status"]["framesPublished"].as_u64().unwrap() >= 40);

    // A second client asks for another width and a lower rate: the same tap, one computation.
    let mut other = connect(addr).await;
    let subscribed = subscribe(
        &mut other,
        json!({"device": id.as_str(), "width": 1024, "maxFps": 5}),
    )
    .await;
    assert_eq!(subscribed["type"], "subscribed");
    // The lower rate is the gap between the frames the client was sent, which the dispatcher
    // takes from the producer's own frame instants: never under 0.9 of 200 ms, however late the
    // machine delivers them. Eight frames are waited for by count; the frames the limit held back
    // are counted by the dispatcher, and the full-rate client was sent more than the slow one.
    let limited_before = rig
        .context
        .hub()
        .spectrum_stats()
        .unwrap()
        .frames_rate_limited;
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut slow_times = Vec::new();
    while slow_times.len() < 8 {
        assert!(
            Instant::now() < deadline,
            "{} slow frames before the deadline",
            slow_times.len()
        );
        let (header, frame) = decode_message(&next_binary(&mut other).await).unwrap();
        assert_eq!(frame.bins.len(), 1024);
        slow_times.push(header.time_ms);
        // Keep the first client reading as well.
        while tokio::time::timeout(Duration::from_millis(1), ws.next())
            .await
            .is_ok()
        {}
    }
    for pair in slow_times.windows(2) {
        // The frame instant and its wall-clock time are taken microseconds apart.
        assert!(
            pair[1] - pair[0] >= 175,
            "frames of a 5 per second client {} ms apart",
            pair[1] - pair[0]
        );
    }
    let limited = rig
        .context
        .hub()
        .spectrum_stats()
        .unwrap()
        .frames_rate_limited
        - limited_before;
    assert!(
        limited > 0,
        "a 5 per second client of a 20 per second tap had no frame held back"
    );
    let (_, body) = call(&app, Method::GET, &path(&id), None).await;
    assert_eq!(body["status"]["consumers"], 2);

    // Changing the FFT over the resource changes the frames of the running tap.
    let (status, _) = call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"fftSize": 2048})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, frame) = decode_message(&next_binary(&mut other).await).unwrap();
        if frame.source_bins == 2048 {
            assert!(frame.discontinuity, "a reconfiguration is a break");
            assert_eq!(frame.bins.len(), 1024);
            break;
        }
        assert!(Instant::now() < deadline, "the new FFT size never arrived");
    }

    // Unsubscribing and closing release the tap.
    ws.send(Message::text(
        json!({"type": "unsubscribe", "id": "u", "channel": "spectrum.frames"}).to_string(),
    ))
    .await
    .unwrap();
    loop {
        if let Message::Text(text) = next_message(&mut ws).await {
            let value: Value = serde_json::from_str(text.as_str()).unwrap();
            if value["type"] == "unsubscribed" {
                break;
            }
        }
    }
    assert_eq!(rig.spectrum.status(id.as_str()).consumers, 1);
    drop(other);
    let deadline = Instant::now() + Duration::from_secs(240);
    while rig.spectrum.status(id.as_str()).running {
        assert!(Instant::now() < deadline, "the tap did not stop");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    drop(ws);
    stop(server, shutdown).await;
    rig.spectrum.stop_all();
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_client_that_stops_reading_does_not_affect_acquisition_or_the_others() {
    let rig = rig();
    let (_unit, id) = connected(&rig, "spec-stalled").await;
    let app = router(rig.context.clone());
    let (status, _) = call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"fftSize": 4096, "framesPerSecond": 30})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (server, shutdown, addr) = serve(rig.context.clone());

    // The stalled client subscribes for the widest frames and never reads again.
    let mut stalled = connect(addr).await;
    assert_eq!(
        subscribe(&mut stalled, json!({"device": id.as_str(), "width": 4096})).await["type"],
        "subscribed"
    );
    let mut reading = connect(addr).await;
    assert_eq!(
        subscribe(&mut reading, json!({"device": id.as_str(), "width": 512})).await["type"],
        "subscribed"
    );

    let blocks_of = || rig.connections.acquisition(&id).unwrap().stream.blocks;
    let before = blocks_of();
    // Relations that hold at any speed: the quantities below are counted, never timed. The
    // deadline only bounds a hang; a loaded machine just takes longer to reach the counts.
    let deadline = Instant::now() + Duration::from_secs(240);
    let mut received = 0u32;
    let mut windows_with_progress = 0;
    // The healthy client keeps receiving while the other one is stalled: three consecutive
    // groups of frames arrive, and the acquisition counter advances during each of them.
    for _ in 0..3 {
        let blocks_at_start = blocks_of();
        for _ in 0..30 {
            assert!(
                Instant::now() < deadline,
                "the reading client got {received} frames before the deadline"
            );
            let (_, frame) = decode_message(&next_binary(&mut reading).await).unwrap();
            assert_eq!(frame.bins.len(), 512);
            received += 1;
        }
        if blocks_of() > blocks_at_start {
            windows_with_progress += 1;
        }
    }
    assert_eq!(
        windows_with_progress, 3,
        "acquisition stopped advancing while a client was stalled"
    );
    let status = rig.connections.acquisition(&id).unwrap();
    let acquired = status.stream.blocks - before;
    assert!(acquired > 0, "no block was acquired");
    assert_eq!(
        status.stream.total_lost(),
        0,
        "samples were lost: {:?}",
        status.stream
    );
    assert_eq!(status.stream.discontinuities, 0);
    // The tap serves both clients from one queue: whatever it published or dropped came from
    // blocks acquisition delivered, so published + dropped never exceeds what was acquired (the
    // tap decimates blocks into frames, so frames are at most the blocks). The stalled client
    // cannot be the reason for a drop: the frames it cannot take are replaced in its own buffer.
    let spectrum = rig.spectrum.status(id.as_str());
    assert!(
        spectrum.frames_published >= u64::from(received),
        "published {} frames, the reader received {received}",
        spectrum.frames_published
    );
    assert!(
        spectrum.frames_published + spectrum.blocks_lost <= status.stream.blocks,
        "the tap accounts for more blocks ({} published + {} lost) than acquisition made ({})",
        spectrum.frames_published,
        spectrum.blocks_lost,
        status.stream.blocks
    );
    assert_eq!(spectrum.consumers, 2);
    // What the stalled client could not take was replaced, not queued.
    let (sent, lost) = server_stats(&rig);
    assert!(sent >= u64::from(received), "frames sent {sent}");
    assert_eq!(lost, 0);

    drop(stalled);
    drop(reading);
    stop(server, shutdown).await;
    rig.spectrum.stop_all();
    rig.connections.shutdown(Duration::from_secs(10));
}

/// (frames sent, frames lost by the forwarder) of the spectrum channel.
fn server_stats(rig: &Rig) -> (u64, u64) {
    let stats = rig.context.hub().spectrum_stats().unwrap();
    (stats.frames_sent, stats.frames_lost)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_that_is_not_connected_is_refused_and_starts_nothing() {
    let rig = rig();
    let (_unit, id) = unit("spec-not-connected");
    rig.connections.devices().scan_now();
    let (server, shutdown, addr) = serve(rig.context.clone());
    let mut ws = connect(addr).await;
    let answer = subscribe(&mut ws, json!({"device": id.as_str()})).await;
    assert_eq!(answer["type"], "error");
    assert_eq!(answer["id"], "s");
    assert_eq!(answer["error"]["code"], "device.not_connected");
    assert_eq!(rig.spectrum.status(id.as_str()).consumers, 0);

    // The refusals of the parameters name the field and do not touch the device.
    let answer = subscribe(&mut ws, json!({"device": id.as_str(), "width": 3})).await;
    assert_eq!(answer["error"]["code"], "api.ws_malformed_message");
    assert_eq!(answer["error"]["fields"][0]["field"], "params.width");
    let answer = subscribe(&mut ws, json!({})).await;
    assert_eq!(answer["error"]["fields"][0]["field"], "params.device");
    let answer = subscribe(&mut ws, json!({"device": id.as_str(), "maxFps": 31})).await;
    assert_eq!(answer["error"]["code"], "dsp.fft_rate_not_allowed");
    // The connection stays open after the refusals.
    ws.send(Message::text(
        json!({"type": "subscribe", "id": "ok", "channel": "system.status"}).to_string(),
    ))
    .await
    .unwrap();
    assert_eq!(next_json(&mut ws).await["type"], "subscribed");
    drop(ws);
    stop(server, shutdown).await;
    rig.connections.shutdown(Duration::from_secs(10));
}

/// Task 159: the device is connected and tuned through the SDR control resources, with no
/// pipeline, and the spectrum shows what the operator commanded, including a retune made
/// while the frames flow.
#[tokio::test(flavor = "multi_thread")]
async fn a_device_connected_and_tuned_through_the_control_api_is_watched_and_follows_retunes() {
    let rig = rig();
    let (_unit, id) = unit("spec-control");
    let app = router(rig.context.clone());
    let connections = rig.connections.clone();
    tokio::task::spawn_blocking(move || connections.devices().scan_now())
        .await
        .unwrap();
    let device = format!("/api/v1/sdr/devices/{id}");
    let (status, body) = call(&app, Method::POST, &format!("{device}/connect"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let (status, body) = call(
        &app,
        Method::PUT,
        &format!("{device}/settings"),
        Some(json!({
            "frequencyHz": CENTER_HZ,
            "sampleRateSps": RATE,
            "gain": {"stages": [{"stage": "tuner", "db": 20.0}]},
        })),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");

    let (server, shutdown, addr) = serve(rig.context.clone());
    let mut ws = connect(addr).await;
    let subscribed = subscribe(&mut ws, json!({"device": id.as_str(), "width": 256})).await;
    assert_eq!(subscribed["type"], "subscribed", "{subscribed}");
    let (_, first) = decode_message(&next_binary(&mut ws).await).unwrap();
    assert!((first.center_frequency_hz - 137_100_000.0).abs() < 1.0);
    assert!((first.span_hz - 250_000.0).abs() < 1.0);

    // The operator retunes through the control API while the tap runs: the frames follow.
    let retuned = 137_620_000_u64;
    let (status, body) = call(
        &app,
        Method::PUT,
        &format!("{device}/settings"),
        Some(json!({"frequencyHz": retuned})),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let deadline = Instant::now() + Duration::from_secs(240);
    loop {
        let (_, frame) = decode_message(&next_binary(&mut ws).await).unwrap();
        if (frame.center_frequency_hz - 137_620_000.0).abs() < 1.0 {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the frames never followed the retune"
        );
    }

    // Disconnecting through the control API ends the tap: the device is released, not held by
    // the spectrum.
    drop(ws);
    let deadline = Instant::now() + Duration::from_secs(240);
    while rig.spectrum.status(id.as_str()).running {
        assert!(Instant::now() < deadline, "the tap did not stop");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let (status, body) = call(&app, Method::POST, &format!("{device}/disconnect"), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["status"]["state"]["lifecycle"], "detected");
    stop(server, shutdown).await;
    rig.spectrum.stop_all();
    rig.connections.shutdown(Duration::from_secs(10));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_subscription_to_the_channel_is_refused_and_the_first_keeps_working() {
    let rig = rig();
    let (_unit, id) = connected(&rig, "spec-twice").await;
    let (server, shutdown, addr) = serve(rig.context.clone());
    let mut ws = connect(addr).await;
    assert_eq!(
        subscribe(&mut ws, json!({"device": id.as_str(), "width": 64})).await["type"],
        "subscribed"
    );
    let again = subscribe(&mut ws, json!({"device": id.as_str(), "width": 128})).await;
    assert_eq!(again["error"]["code"], "api.ws_already_subscribed");
    let (_, frame) = decode_message(&next_binary(&mut ws).await).unwrap();
    assert_eq!(frame.bins.len(), 64);
    assert_eq!(rig.spectrum.status(id.as_str()).consumers, 1);
    drop(ws);
    stop(server, shutdown).await;
    rig.spectrum.stop_all();
    rig.connections.shutdown(Duration::from_secs(10));
}

// ---- signal quality (task 055) ----------------------------------------------------------------

fn quality_path(id: &DeviceId) -> String {
    format!("/api/v1/sdr/devices/{id}/signal-quality")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_quality_band_is_selected_read_cleared_and_validated() {
    let rig = rig();
    let app = router(rig.context.clone());
    let (_unit, id) = unit("spec-quality-rest");
    rig.connections.devices().scan_now();

    let (status, body) = call(&app, Method::GET, &quality_path(&id), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["device"], id.as_str());
    assert_eq!(body["provenance"], "calculated");
    assert_eq!(body["method"], "spectrum-band-snr");
    assert_eq!(body["band"], Value::Null);
    assert_eq!(body["measurement"], Value::Null);
    assert_eq!(
        body["thresholds"],
        json!({"weakSnrDb": 3.0, "usableSnrDb": 8.0, "goodSnrDb": 15.0, "occupiedMinSnrDb": 3.0,
               "occupiedFraction": 0.99, "noiseCutDb": 10.0, "minBandBins": 3})
    );

    let band = json!({"centerHz": 137_162_500.0, "bandwidthHz": 20_000.0});
    let (status, body) = call(&app, Method::PUT, &quality_path(&id), Some(band.clone())).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["band"], band);
    // Nobody watches the device: the tap does not run and there is nothing to measure.
    assert_eq!(body["measurement"], Value::Null);
    // Changing the FFT keeps the band (it is not part of the FFT configuration).
    let (status, _) = call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"fftSize": 4096})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, body) = call(&app, Method::GET, &quality_path(&id), None).await;
    assert_eq!(body["band"], band);

    for (change, code, status) in [
        (
            json!({"centerHz": 0.0, "bandwidthHz": 1000.0}),
            "dsp.invalid_parameter",
            400,
        ),
        (
            json!({"centerHz": 137e6, "bandwidthHz": -5.0}),
            "dsp.invalid_parameter",
            400,
        ),
        (json!({"centerHz": 137e6}), "api.malformed_body", 400),
        (
            json!({"centerHz": "x", "bandwidthHz": 1.0}),
            "api.malformed_body",
            400,
        ),
        (
            json!({"centerHz": 137e6, "bandwidthHz": 1.0, "extra": 1}),
            "api.malformed_body",
            400,
        ),
    ] {
        let (got, body) = call(&app, Method::PUT, &quality_path(&id), Some(change.clone())).await;
        assert_eq!(got.as_u16(), status, "{change}: {body}");
        assert_eq!(body["error"]["code"], code, "{change}");
    }
    // A refused change keeps the band.
    let (_, body) = call(&app, Method::GET, &quality_path(&id), None).await;
    assert_eq!(body["band"], band);

    let (status, body) = call(&app, Method::DELETE, &quality_path(&id), None).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(body["band"], Value::Null);
    let (status, _) = call(&app, Method::DELETE, &quality_path(&id), None).await;
    assert_eq!(status, StatusCode::OK, "clearing no band is not an error");

    // An unknown device and a service that is not installed.
    let missing = "/api/v1/sdr/devices/simulated:sn:NOPE/signal-quality";
    for method in [Method::GET, Method::DELETE] {
        let (status, body) = call(&app, method, missing, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(body["error"]["code"], "device.not_listed");
    }
    let bare = router(base_context().with_sdr(SdrServices::new(connections())));
    let (status, body) = call(&bare, Method::GET, &quality_path(&id), None).await;
    assert_eq!(status, StatusCode::NOT_IMPLEMENTED);
    assert_eq!(body["error"]["code"], "api.not_implemented");
}

#[tokio::test(flavor = "multi_thread")]
async fn frames_and_the_resource_carry_the_measurement_of_the_selected_band() {
    let rig = rig();
    let (_unit, id) = connected(&rig, "spec-quality-frames").await;
    let app = router(rig.context.clone());
    let (status, _) = call(
        &app,
        Method::PUT,
        &path(&id),
        Some(json!({"fftSize": 1024, "window": "hann", "framesPerSecond": 20})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // The simulated tone sits a quarter of the span above the center: 137.1 MHz + 62.5 kHz.
    let band = json!({"centerHz": 137_162_500.0, "bandwidthHz": 10_000.0});
    let (status, _) = call(&app, Method::PUT, &quality_path(&id), Some(band)).await;
    assert_eq!(status, StatusCode::OK);

    let (server, shutdown, addr) = serve(rig.context.clone());
    let mut ws = connect(addr).await;
    let subscribed = subscribe(&mut ws, json!({"device": id.as_str(), "width": 256})).await;
    assert_eq!(subscribed["type"], "subscribed");
    let mut measured = None;
    for _ in 0..60 {
        let (_, frame) = decode_message(&next_binary(&mut ws).await).unwrap();
        if let Some(quality) = frame.quality {
            measured = Some(quality);
            break;
        }
    }
    let quality = measured.expect("the frames carry the measurement");
    assert_eq!(quality.level.name(), "good", "{quality:?}");
    assert!(quality.snr_db > 15.0, "{}", quality.snr_db);
    assert!((quality.band.center_hz - 137_162_500.0).abs() < 300.0);
    assert!((quality.band.bandwidth_hz - 10_000.0).abs() < 600.0);
    assert!(quality.channel_power_dbfs > quality.noise_power_dbfs + 15.0);

    // The resource shows the same, with its provenance, while the tap runs.
    let (_, body) = call(&app, Method::GET, &quality_path(&id), None).await;
    let measurement = &body["measurement"];
    assert_eq!(body["provenance"], "calculated");
    assert_eq!(measurement["level"], "good", "{body}");
    assert!(measurement["snrDb"].as_f64().unwrap() > 15.0);
    assert!(measurement["time"].as_str().unwrap().ends_with('Z'));
    assert!(measurement["band"]["bins"].as_u64().unwrap() >= 3);

    // Clearing the band stops the measurement on the frames of the running tap.
    let (status, _) = call(&app, Method::DELETE, &quality_path(&id), None).await;
    assert_eq!(status, StatusCode::OK);
    let mut cleared = false;
    for _ in 0..60 {
        let (_, frame) = decode_message(&next_binary(&mut ws).await).unwrap();
        if frame.quality.is_none() {
            cleared = true;
            break;
        }
    }
    assert!(cleared, "the frames kept carrying the measurement");
    let (_, body) = call(&app, Method::GET, &quality_path(&id), None).await;
    assert_eq!(body["measurement"], Value::Null);

    stop(server, shutdown).await;
    rig.spectrum.stop_all();
    rig.connections.shutdown(Duration::from_secs(10));
}

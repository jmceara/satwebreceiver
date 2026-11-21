// SPDX-License-Identifier: GPL-3.0-or-later

//! The network transport of the remote sources (task 279) against the scriptable test server:
//! connect and stream, refused port, unresolvable and slow names, server closing, stalling and
//! coming back on its port, a full ring, a failed write and a protocol fault. Loopback only: no
//! external host, no dongle. Tests wait for conditions with a bounded limit, never for a fixed
//! time.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::io;
use std::net::{SocketAddr, TcpListener};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use swr_core::Cu8;
use swr_sdr_hal::SdrHalError;
use swr_sdr_hal::contract::{SampleBuffer, StreamError, StreamReader};
use swr_sdr_hal::testing::net::{
    Connection, Endpoint, NetLoss, NetReader, Resolver, SampleSink, StreamSink, StreamSlot, connect,
};
use swr_sdr_hal::testing::net_server::{ServerScript, TestServer};

/// Generous upper bound of every wait: a condition normally holds long before.
const LIMIT: Duration = Duration::from_secs(10);
/// Margin over a time limit of the transport (thread wake-ups, a loaded test machine).
const MARGIN: Duration = Duration::from_millis(1500);

fn endpoint(key: &str, address: SocketAddr) -> Endpoint {
    Endpoint {
        connect_timeout: Duration::from_secs(5),
        inactivity_timeout: Duration::from_millis(400),
        ..Endpoint::new(key, address.ip().to_string(), address.port())
    }
}

/// Connects, reads the greeting and starts the reader with a sample sink.
fn open(
    endpoint: &Endpoint,
    greeting: usize,
    blocks: usize,
) -> (Connection, Arc<StreamSlot<Cu8>>, NetReader<Cu8>) {
    let mut link = connect(endpoint, &Resolver::SYSTEM).unwrap();
    let mut hello = vec![0; greeting];
    link.read_exact(&mut hello, Duration::from_secs(5)).unwrap();
    assert_eq!(hello, b"RTL0"[..greeting]);
    let slot = StreamSlot::<Cu8>::new(blocks, 1024);
    let connection = link.start(slot.sink(), 2048).unwrap();
    let reader = slot.start().unwrap();
    (connection, slot, reader)
}

fn greeting_script() -> ServerScript {
    ServerScript {
        greeting: b"RTL0".to_vec(),
        rate: Some(400_000),
        chunk_bytes: 2000,
        ..ServerScript::default()
    }
}

/// Reads until `samples` arrived; checks that consecutive bytes follow the server's counter.
fn read_continuous(reader: &mut NetReader<Cu8>, samples: usize) {
    let mut out = vec![Cu8::default(); 700];
    let mut previous: Option<u8> = None;
    let mut got = 0;
    let deadline = Instant::now() + LIMIT;
    while got < samples {
        assert!(Instant::now() < deadline, "only {got} samples");
        match reader.read(SampleBuffer::from(&mut out[..]), Duration::from_millis(50)) {
            Ok(info) => {
                assert!(!info.discontinuity, "no loss expected");
                for sample in &out[..info.samples] {
                    if let Some(previous) = previous {
                        assert_eq!(sample.i, previous.wrapping_add(1));
                    }
                    assert_eq!(sample.q, sample.i.wrapping_add(1));
                    previous = Some(sample.q);
                }
                got += info.samples;
            }
            Err(StreamError::Timeout) => {}
            Err(error) => panic!("{error}"),
        }
    }
}

/// Reads until the reader ends; returns its error and how long it took.
fn read_until_end(reader: &mut NetReader<Cu8>) -> (StreamError, Duration) {
    let started = Instant::now();
    let mut out = vec![Cu8::default(); 4096];
    loop {
        assert!(started.elapsed() < LIMIT, "the reader never ended");
        match reader.read(SampleBuffer::from(&mut out[..]), Duration::from_millis(50)) {
            Ok(_) | Err(StreamError::Timeout) => {}
            Err(error) => return (error, started.elapsed()),
        }
    }
}

fn wait(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + LIMIT;
    while !condition() {
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(2));
    }
    true
}

#[test]
fn connects_reads_the_greeting_streams_and_sends_commands() {
    let server = TestServer::start(greeting_script()).unwrap();
    let (mut connection, slot, mut reader) = open(&endpoint("stream", server.addr()), 4, 32);
    assert!(connection.reader_name().starts_with("swr-net-"));
    read_continuous(&mut reader, 20_000);
    connection.send(&[0x01, 0, 0, 0, 7]).unwrap();
    connection.send(&[0x02, 0, 0, 0, 8]).unwrap();
    assert!(server.wait_until(LIMIT, |s| s.received() == [1, 0, 0, 0, 7, 2, 0, 0, 0, 8]));
    assert_eq!(slot.loss_counter().events, Some(0));

    // Closed by the station: the reader stops, the thread ends, the server sees the closure.
    connection.close();
    assert!(!connection.is_reading());
    assert_eq!(connection.loss(), None);
    assert_eq!(read_until_end(&mut reader).0, StreamError::Disconnected);
    assert!(server.wait_until(LIMIT, |s| s.closed_by_client() == 1));
    assert!(matches!(
        connection.send(&[0]),
        Err(SdrHalError::InvalidState { .. })
    ));
}

#[test]
fn a_port_without_a_server_is_refused() {
    let port = {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let started = Instant::now();
    let result = connect(
        &endpoint("refused", SocketAddr::from(([127, 0, 0, 1], port))),
        &Resolver::SYSTEM,
    );
    assert_eq!(result.err(), Some(SdrHalError::ConnectionRefused));
    // Windows retries a refused loopback connection for about two seconds.
    assert!(started.elapsed() < Duration::from_secs(5) + MARGIN);
}

#[allow(clippy::unnecessary_wraps)] // the signature of `LookupFn`
fn no_such_host(_: &str, _: u16) -> io::Result<Vec<SocketAddr>> {
    Err(io::Error::new(io::ErrorKind::NotFound, "no such host"))
}

#[allow(clippy::unnecessary_wraps)] // the signature of `LookupFn`
fn hanging_dns(_: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
    thread::sleep(Duration::from_secs(2));
    Ok(vec![SocketAddr::from(([127, 0, 0, 1], port))])
}

#[test]
fn an_unresolvable_or_slow_name_fails_within_the_connect_timeout() {
    let mut endpoint = Endpoint::new("unresolved", "receiver.test", 1234);
    endpoint.connect_timeout = Duration::from_millis(300);
    for lookup in [
        no_such_host as swr_sdr_hal::testing::net::LookupFn,
        hanging_dns,
    ] {
        let started = Instant::now();
        let result = connect(&endpoint, &Resolver::with_lookup(lookup));
        assert_eq!(result.err(), Some(SdrHalError::NameUnresolved));
        assert!(started.elapsed() < endpoint.connect_timeout + MARGIN);
        endpoint.key.push('x');
    }
}

#[test]
fn localhost_and_ipv6_loopback_connect() {
    let server = TestServer::start(greeting_script()).unwrap();
    let mut by_name = endpoint("localhost", server.addr());
    by_name.host = "localhost".into();
    // `localhost` may resolve to `::1` first: the transport tries every address.
    let (_connection, _slot, mut reader) = open(&by_name, 4, 32);
    read_continuous(&mut reader, 2_000);

    let Ok(server6) = TestServer::start_at("[::1]:0".parse().unwrap(), greeting_script()) else {
        eprintln!("IPv6 loopback not available on this machine: the IPv6 case is skipped");
        return;
    };
    let mut bracketed = endpoint("ipv6", server6.addr());
    bracketed.host = "[::1]".into();
    let (_connection6, _slot6, mut reader6) = open(&bracketed, 4, 32);
    read_continuous(&mut reader6, 2_000);
}

#[test]
fn a_server_that_closes_ends_the_reader_with_disconnected() {
    let server = TestServer::start(greeting_script()).unwrap();
    let (connection, slot, mut reader) = open(&endpoint("closes", server.addr()), 4, 32);
    read_continuous(&mut reader, 2_000);
    server.close_client();
    let (error, _) = read_until_end(&mut reader);
    assert_eq!(error, StreamError::Disconnected);
    assert!(wait(|| !connection.is_reading()), "the reader thread ended");
    let loss = connection.loss().unwrap();
    assert!(matches!(loss, NetLoss::Closed | NetLoss::Reset), "{loss:?}");
    assert_eq!(loss.error().code(), "sdr.device_disconnected");
    assert_eq!(slot.start().err(), Some(SdrHalError::Disconnected));
}

#[test]
fn a_stalled_server_is_detected_within_the_inactivity_timeout() {
    let server = TestServer::start(greeting_script()).unwrap();
    let endpoint = endpoint("stalls", server.addr());
    let (connection, _slot, mut reader) = open(&endpoint, 4, 32);
    read_continuous(&mut reader, 2_000);
    server.stall();
    let (error, took) = read_until_end(&mut reader);
    assert_eq!(error, StreamError::Disconnected);
    assert!(
        took < endpoint.inactivity_timeout + MARGIN,
        "silence detected after {took:?}"
    );
    assert_eq!(connection.loss(), Some(NetLoss::Silent));
    assert_eq!(NetLoss::Silent.error().code(), "sdr.stream_silent");
    // Nothing left open: the thread ended and the server saw the socket close.
    assert!(wait(|| !connection.is_reading()));
    assert!(server.wait_until(LIMIT, |s| s.closed_by_client() == 1));
}

#[test]
fn a_server_restarted_on_its_port_is_connected_again() {
    let mut server = TestServer::start(greeting_script()).unwrap();
    let endpoint = endpoint("restart", server.addr());
    let (connection, _slot, mut reader) = open(&endpoint, 4, 32);
    read_continuous(&mut reader, 2_000);

    // The host is switched off: the stream ends and a new attempt is refused.
    server.stop();
    assert_eq!(read_until_end(&mut reader).0, StreamError::Disconnected);
    assert!(wait(|| !connection.is_reading()));
    drop(connection);
    assert_eq!(
        connect(&endpoint, &Resolver::SYSTEM).err(),
        Some(SdrHalError::ConnectionRefused)
    );

    // Switched on again on the same port: the next attempt connects and streams.
    server.restart().unwrap();
    assert_eq!(server.port(), endpoint.port);
    let (_connection, _slot, mut reader) = open(&endpoint, 4, 32);
    read_continuous(&mut reader, 2_000);
    assert_eq!(server.accepted(), 1);
}

#[test]
fn a_full_ring_drops_and_counts_while_the_socket_is_drained() {
    let server = TestServer::start(ServerScript {
        rate: None,
        chunk_bytes: 8192,
        ..ServerScript::default()
    })
    .unwrap();
    let link = connect(&endpoint("full", server.addr()), &Resolver::SYSTEM).unwrap();
    let slot = StreamSlot::<Cu8>::new(2, 256);
    let connection = link.start(slot.sink(), 4096).unwrap();
    let mut reader = slot.start().unwrap();
    // Nobody reads: the ring fills, the reader thread drops and counts, and keeps draining.
    assert!(wait(|| slot.loss_counter().events.unwrap_or(0) >= 10));
    let sent = server.bytes_sent();
    assert!(
        server.wait_until(LIMIT, |s| s.bytes_sent() > sent + 1_000_000),
        "the reader thread kept reading"
    );
    assert!(connection.is_reading());
    let counter = slot.loss_counter();
    assert!(counter.samples.unwrap_or(0) > 0);
    // The consumer comes back: the next block carries the discontinuity.
    let mut out = vec![Cu8::default(); 256];
    let mut discontinuity = false;
    let deadline = Instant::now() + LIMIT;
    while !discontinuity {
        assert!(Instant::now() < deadline);
        if let Ok(info) = reader.read(SampleBuffer::from(&mut out[..]), Duration::from_millis(50)) {
            discontinuity |= info.discontinuity && info.samples_lost.unwrap_or(0) > 0;
        }
    }
}

#[test]
fn a_failed_write_is_a_loss() {
    let mut server = TestServer::start(greeting_script()).unwrap();
    let (mut connection, _slot, mut reader) = open(&endpoint("write", server.addr()), 4, 32);
    server.stop();
    let deadline = Instant::now() + LIMIT;
    let error = loop {
        assert!(Instant::now() < deadline, "writes kept succeeding");
        if let Err(error) = connection.send(&[0x05, 0, 0, 0, 1]) {
            break error;
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(error.code(), "sdr.device_disconnected");
    assert_eq!(read_until_end(&mut reader).0, StreamError::Disconnected);
    assert!(wait(|| !connection.is_reading()));
}

/// A protocol that refuses its first byte.
struct Refusing;

impl StreamSink for Refusing {
    fn on_bytes(&mut self, _: &[u8], _: Instant) -> Result<(), NetLoss> {
        Err(NetLoss::Protocol)
    }

    fn on_end(&mut self, loss: Option<NetLoss>) {
        assert_eq!(loss, Some(NetLoss::Protocol));
    }
}

/// A protocol that frames its payload and hands it to the sample sink.
struct Framed(SampleSink<Cu8>);

impl StreamSink for Framed {
    fn on_bytes(&mut self, bytes: &[u8], at: Instant) -> Result<(), NetLoss> {
        self.0.push_bytes(bytes, at);
        Ok(())
    }

    fn on_end(&mut self, loss: Option<NetLoss>) {
        self.0.end(loss);
    }
}

#[test]
fn a_protocol_fault_ends_the_connection_with_its_code() {
    let server = TestServer::start(greeting_script()).unwrap();
    let link = connect(&endpoint("fault", server.addr()), &Resolver::SYSTEM).unwrap();
    let connection = link.start(Refusing, 1024).unwrap();
    assert!(wait(|| !connection.is_reading()));
    assert_eq!(connection.loss(), Some(NetLoss::Protocol));
    assert_eq!(
        connection.loss().unwrap().error().code(),
        "sdr.protocol_error"
    );

    // A framing protocol composes the sample sink.
    let link = connect(&endpoint("framed", server.addr()), &Resolver::SYSTEM).unwrap();
    let slot = StreamSlot::<Cu8>::new(16, 1024);
    let _connection = link.start(Framed(slot.sink()), 1024).unwrap();
    let mut reader = slot.start().unwrap();
    let mut out = [Cu8::default(); 64];
    assert!(wait(|| reader
        .read(SampleBuffer::from(&mut out[..]), Duration::from_millis(20))
        .is_ok()));
}

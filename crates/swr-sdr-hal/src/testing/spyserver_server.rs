// SPDX-License-Identifier: GPL-3.0-or-later

//! A loopback stand-in for an Airspy `SpyServer` host (task 282): it speaks protocol 2.0.1700 as
//! `docs/hardware/spyserver.md#protocol` restates it, with its own encoding (nothing shared with
//! the driver, so a misreading of the layout is not hidden by both sides).
//!
//! One client at a time. After the client's `HELLO` the server sends `DEVICE_INFO` and
//! `CLIENT_SYNC`, then follows the client's `SET_SETTING` commands (stream on or off, IQ format,
//! decimation, IQ frequency and gain when the client controls the receiver), answers `PING` with
//! `PONG` and, while the stream is on, sends IQ messages at the decimated rate. As the real server
//! does, the IQ messages are numbered as one series and the other messages carry number 0 (a
//! shared count made every `PONG` look like a lost IQ message to the client). A test can play another client that controls the receiver
//! ([`SpyServerHost::set_sync`]), drop messages ([`SpyServerHost::skip_messages`]), refuse new
//! clients, and read the commands received. Every wait is bounded; [`SpyServerHost::stop`] (also
//! on drop) joins every thread.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const TICK: Duration = Duration::from_millis(2);

/// Device types of `DEVICE_INFO`.
pub const DEVICE_AIRSPY_ONE: u32 = 1;
/// Airspy HF+.
pub const DEVICE_AIRSPY_HF: u32 = 2;
/// RTL-SDR.
pub const DEVICE_RTLSDR: u32 = 3;

/// Protocol 2.0.1700.
pub const PROTOCOL_2: u32 = 0x0200_06A4;

/// What the server serves.
#[derive(Clone, Debug)]
pub struct SpyServerScript {
    /// The 12 words of `DEVICE_INFO` (type, serial, maximum rate, maximum bandwidth, decimation
    /// stages, gain stages, maximum gain index, minimum and maximum frequency, resolution, minimum
    /// IQ decimation, forced IQ format).
    pub device_info: [u32; 12],
    /// Protocol identifier of every message.
    pub protocol: u32,
    /// The client may control the receiver.
    pub can_control: bool,
    /// Gain index the receiver starts with.
    pub gain: u32,
    /// IQ centre the receiver starts with, in hertz.
    pub centre: u32,
    /// Samples per IQ message.
    pub samples_per_message: u32,
    /// Close each client right after its `HELLO` (a server with no room for another client).
    pub refuse: bool,
}

impl SpyServerScript {
    /// An RTL-SDR at 2.4 MS/s, eight decimation stages, gain indices 0 to 29, 24 MHz to 1.7 GHz.
    #[must_use]
    pub fn rtlsdr() -> Self {
        Self {
            device_info: [
                DEVICE_RTLSDR,
                0x1234_5678,
                2_400_000,
                2_400_000,
                8,
                1,
                29,
                24_000_000,
                1_700_000_000,
                8,
                0,
                0,
            ],
            protocol: PROTOCOL_2,
            can_control: true,
            gain: 10,
            centre: 137_500_000,
            samples_per_message: 16_384,
            refuse: false,
        }
    }

    /// An Airspy One (Mini) at 6 MS/s, nine decimation stages from the first, gain 0 to 21.
    #[must_use]
    pub fn airspy() -> Self {
        Self {
            device_info: [
                DEVICE_AIRSPY_ONE,
                0x0abc_def0,
                6_000_000,
                5_000_000,
                9,
                1,
                21,
                24_000_000,
                1_800_000_000,
                12,
                1,
                0,
            ],
            ..Self::rtlsdr()
        }
    }
}

/// The receiver's state as the server shows it.
#[derive(Clone, Copy, Debug)]
struct State {
    can_control: bool,
    gain: u32,
    centre: u32,
    /// A `CLIENT_SYNC` is due.
    sync_due: bool,
}

struct Shared {
    stop: AtomicBool,
    state: Mutex<State>,
    skip: AtomicU32,
    accepted: AtomicUsize,
    pings: AtomicUsize,
    iq_messages: AtomicUsize,
    commands: Mutex<Vec<(u32, u32)>>,
    hellos: Mutex<Vec<Vec<u8>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The server; see the module documentation.
pub struct SpyServerHost {
    addr: SocketAddr,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl SpyServerHost {
    /// Starts a server on `127.0.0.1` with a free port.
    ///
    /// # Errors
    ///
    /// The error of `bind` or of the thread start.
    pub fn start(script: SpyServerScript) -> io::Result<Self> {
        Self::start_at(SocketAddr::from(([127, 0, 0, 1], 0)), script)
    }

    /// Starts a server on `address`: the port of a stopped server, for a host switched off and
    /// on again (task 284).
    ///
    /// # Errors
    ///
    /// The error of `bind` or of the thread start.
    pub fn start_at(address: SocketAddr, script: SpyServerScript) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        let addr = listener.local_addr()?;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            state: Mutex::new(State {
                can_control: script.can_control,
                gain: script.gain,
                centre: script.centre,
                sync_due: false,
            }),
            skip: AtomicU32::new(0),
            accepted: AtomicUsize::new(0),
            pings: AtomicUsize::new(0),
            iq_messages: AtomicUsize::new(0),
            commands: Mutex::new(Vec::new()),
            hellos: Mutex::new(Vec::new()),
        });
        let thread_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("swr-test-spy".into())
            .spawn(move || accept_loop(&listener, &thread_shared, &script))?;
        Ok(Self {
            addr,
            shared,
            thread: Some(thread),
        })
    }

    /// The port the server listens on.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Clients accepted.
    #[must_use]
    pub fn accepted(&self) -> usize {
        self.shared.accepted.load(Ordering::Acquire)
    }

    /// `PING`s received.
    #[must_use]
    pub fn pings(&self) -> usize {
        self.shared.pings.load(Ordering::Acquire)
    }

    /// IQ messages sent.
    #[must_use]
    pub fn iq_messages(&self) -> usize {
        self.shared.iq_messages.load(Ordering::Acquire)
    }

    /// Every `SET_SETTING` received, as (setting, value), in order.
    #[must_use]
    pub fn commands(&self) -> Vec<(u32, u32)> {
        lock(&self.shared.commands).clone()
    }

    /// The bodies of the `HELLO`s received.
    #[must_use]
    pub fn hellos(&self) -> Vec<Vec<u8>> {
        lock(&self.shared.hellos).clone()
    }

    /// Another client (or none) controls the receiver: sets what `CLIENT_SYNC` reports and sends
    /// it to the client.
    pub fn set_sync(&self, can_control: bool, gain: u32, centre: u32) {
        *lock(&self.shared.state) = State {
            can_control,
            gain,
            centre,
            sync_due: true,
        };
    }

    /// The next `count` IQ messages are numbered but not sent (lost upstream of the client).
    pub fn skip_messages(&self, count: u32) {
        self.shared.skip.store(count, Ordering::Release);
    }

    /// Waits until `condition` holds or `timeout` passes; whether it holds.
    pub fn wait_until(&self, timeout: Duration, condition: impl Fn(&Self) -> bool) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if condition(self) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(TICK);
        }
    }

    /// Stops the server and joins its thread. Idempotent.
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for SpyServerHost {
    fn drop(&mut self) {
        self.stop();
    }
}

fn accept_loop(listener: &TcpListener, shared: &Shared, script: &SpyServerScript) {
    while !shared.stop.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((socket, _)) => {
                shared.accepted.fetch_add(1, Ordering::AcqRel);
                let _ = serve(socket, shared, script);
            }
            Err(error) if error.kind() == ErrorKind::WouldBlock => thread::sleep(TICK),
            Err(_) => thread::sleep(TICK),
        }
    }
}

/// A message: header and body.
fn message(protocol: u32, kind: u32, sequence: u32, body: &[u8]) -> Vec<u8> {
    let stream = u32::from((100..200).contains(&kind));
    let mut bytes = Vec::with_capacity(20 + body.len());
    for word in [
        protocol,
        kind,
        stream,
        sequence,
        u32::try_from(body.len()).unwrap_or(u32::MAX),
    ] {
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    bytes.extend_from_slice(body);
    bytes
}

fn words(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

fn sync_body(state: &State, script: &SpyServerScript) -> Vec<u8> {
    let info = &script.device_info;
    words(&[
        u32::from(state.can_control),
        state.gain,
        state.centre,
        state.centre,
        state.centre,
        info[7],
        info[8],
        info[7],
        info[8],
    ])
}

/// Reads exactly `buffer.len()` bytes, polling the stop flag.
fn read_full(socket: &mut TcpStream, buffer: &mut [u8], shared: &Shared) -> io::Result<()> {
    let mut filled = 0;
    while filled < buffer.len() {
        if shared.stop.load(Ordering::Acquire) {
            return Err(ErrorKind::Interrupted.into());
        }
        match socket.read(&mut buffer[filled..]) {
            Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
            Ok(count) => filled += count,
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// The client's stream settings.
struct Client {
    streaming: bool,
    format: u32,
    decimation: u32,
    sequence: u32,
    position: u64,
    next_at: Instant,
}

#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss
)]
fn serve(mut socket: TcpStream, shared: &Shared, script: &SpyServerScript) -> io::Result<()> {
    socket.set_nonblocking(false)?;
    socket.set_nodelay(true)?;
    socket.set_read_timeout(Some(TICK))?;
    let mut head = [0_u8; 8];
    read_full(&mut socket, &mut head, shared)?;
    let len = u32::from_le_bytes([head[4], head[5], head[6], head[7]]) as usize;
    let mut hello = vec![0_u8; len.min(256)];
    read_full(&mut socket, &mut hello, shared)?;
    lock(&shared.hellos).push(hello);
    if script.refuse {
        let _ = socket.shutdown(Shutdown::Both);
        return Ok(());
    }
    let mut client = Client {
        streaming: false,
        format: 2,
        decimation: script.device_info[10],
        sequence: 0,
        position: 0,
        next_at: Instant::now(),
    };
    let send = |socket: &mut TcpStream, client: &mut Client, kind: u32, body: &[u8]| {
        if !(100..=103).contains(&kind) {
            return socket.write_all(&message(script.protocol, kind, 0, body));
        }
        let sequence = client.sequence;
        client.sequence = client.sequence.wrapping_add(1);
        if shared
            .skip
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1))
            .is_ok()
        {
            return Ok(());
        }
        socket.write_all(&message(script.protocol, kind, sequence, body))
    };
    send(&mut socket, &mut client, 0, &words(&script.device_info))?;
    let state = *lock(&shared.state);
    send(&mut socket, &mut client, 1, &sync_body(&state, script))?;
    let mut command = [0_u8; 8];
    let mut have = 0;
    loop {
        if shared.stop.load(Ordering::Acquire) {
            let _ = socket.shutdown(Shutdown::Both);
            return Ok(());
        }
        // Commands: a header, and an 8-byte body for SET_SETTING.
        match socket.read(&mut command[have..]) {
            Ok(0) => return Ok(()),
            Ok(count) => have += count,
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(error) => return Err(error),
        }
        if have == 8 {
            have = 0;
            let kind = u32::from_le_bytes([command[0], command[1], command[2], command[3]]);
            let len = u32::from_le_bytes([command[4], command[5], command[6], command[7]]) as usize;
            let mut body = vec![0_u8; len.min(256)];
            read_full(&mut socket, &mut body, shared)?;
            if kind == 3 {
                shared.pings.fetch_add(1, Ordering::AcqRel);
                send(&mut socket, &mut client, 2, &[])?;
            } else if kind == 2 && body.len() == 8 {
                let setting = u32::from_le_bytes([body[0], body[1], body[2], body[3]]);
                let value = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
                lock(&shared.commands).push((setting, value));
                let mut state = lock(&shared.state);
                match setting {
                    1 => {
                        client.streaming = value != 0;
                        client.next_at = Instant::now();
                    }
                    100 => client.format = value,
                    102 => client.decimation = value,
                    101 if state.can_control => {
                        state.centre = value;
                        state.sync_due = true;
                    }
                    2 if state.can_control => {
                        state.gain = value;
                        state.sync_due = true;
                    }
                    _ => {}
                }
            }
        }
        let due = {
            let mut state = lock(&shared.state);
            let due = state.sync_due.then_some(*state);
            state.sync_due = false;
            due
        };
        if let Some(state) = due {
            send(&mut socket, &mut client, 1, &sync_body(&state, script))?;
        }
        if client.streaming && Instant::now() >= client.next_at {
            let (kind, bytes) = match client.format {
                1 => (100, 2),
                4 => (103, 8),
                _ => (101, 4),
            };
            let samples = script.samples_per_message;
            let mut body = Vec::with_capacity(samples as usize * bytes);
            for n in 0..u64::from(samples) {
                let value = (client.position + n) % 128;
                match bytes {
                    2 => body.extend_from_slice(&[value as u8, (127 - value) as u8]),
                    8 => {
                        body.extend_from_slice(&(value as f32).to_le_bytes());
                        body.extend_from_slice(&(-(value as f32)).to_le_bytes());
                    }
                    _ => {
                        body.extend_from_slice(&(value as i16).to_le_bytes());
                        body.extend_from_slice(&(-(value as i16)).to_le_bytes());
                    }
                }
            }
            client.position += u64::from(samples);
            send(&mut socket, &mut client, kind, &body)?;
            shared.iq_messages.fetch_add(1, Ordering::AcqRel);
            let rate = u64::from(script.device_info[2] >> client.decimation.min(31)).max(1);
            client.next_at += Duration::from_nanos(u64::from(samples) * 1_000_000_000 / rate);
            let floor = Instant::now().checked_sub(Duration::from_millis(100));
            if floor.is_some_and(|floor| client.next_at < floor) {
                client.next_at = Instant::now();
            }
        }
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Connection, handshake, reader thread and command writer of the transport.
//!
//! [`connect`] gives a [`Link`]: the protocol reads its greeting and writes its first messages on
//! it synchronously, each read bounded. [`Link::start`] hands the socket's read side to the reader
//! thread `swr-net-<n>` and returns the [`Connection`], whose write side serialises the commands
//! (`&mut self`, one caller at a time) under the write timeout.
//!
//! The reader thread reads into one byte buffer allocated at its start and hands each chunk to the
//! protocol's [`StreamSink`]: when the buffer is full, or when its oldest byte waited
//! [`FLUSH_AFTER`], so a slow stream is not held back. It ends on end of stream
//! ([`NetLoss::Closed`]), a failed read ([`NetLoss::Reset`]), no byte for the inactivity timeout
//! ([`NetLoss::Silent`]), a fault of the sink, or [`Connection::close`]. On its way out it shuts the
//! socket down and tells the sink, so the device's reader returns `Disconnected` and the server
//! sees the closure; it never panics the caller and leaves nothing running. After each poll, when
//! no command is being written (it tries the write lock, never waits on it), it asks the sink for
//! a due keep-alive ([`StreamSink::keepalive`]) and writes it.

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::error::SdrHalError;

use super::{Endpoint, NetLoss, Resolver};

/// Longest blocking read of the reader thread: how often it checks its stop flag and the silence.
const POLL: Duration = Duration::from_millis(20);
/// Longest time received bytes wait in the reader's buffer before they reach the sink.
pub(crate) const FLUSH_AFTER: Duration = Duration::from_millis(20);
/// Smallest byte buffer of a reader thread.
const MIN_CHUNK_BYTES: usize = 512;

/// Number of the next reader thread (`swr-net-<n>`).
static NEXT_READER: AtomicU64 = AtomicU64::new(1);

/// Test hook run on the reader thread after each chunk with the connection's chunk count (the
/// allocation test measures between two counts).
#[cfg(feature = "test-support")]
static CHUNK_HOOK: std::sync::OnceLock<fn(u64)> = std::sync::OnceLock::new();

/// Installs the reader thread's chunk hook (tests only; the first one installed stays).
#[cfg(feature = "test-support")]
pub fn set_chunk_hook(hook: fn(u64)) {
    let _ = CHUNK_HOOK.set(hook);
}

/// The protocol side of the reader thread.
pub trait StreamSink: Send + 'static {
    /// Bytes received, in order, first received at `received_at`. Runs on the reader thread: no
    /// blocking, allocation, lock wait or log. An error ends the connection with that loss
    /// ([`NetLoss::Protocol`], [`NetLoss::ProtocolVersion`]).
    ///
    /// # Errors
    ///
    /// The loss that ends the connection.
    fn on_bytes(&mut self, bytes: &[u8], received_at: Instant) -> Result<(), NetLoss>;

    /// The connection ended: by a loss, or `None` when the station closed it. Called once, last.
    fn on_end(&mut self, loss: Option<NetLoss>);

    /// A message to write to the server now, if one is due: a keep-alive of a protocol whose
    /// server is silent while idle (`SpyServer` `PING`), or commands the protocol decides on the
    /// reader thread (the `SpyServer` hand-over of control, task 282). Called by the reader thread
    /// after each poll, at most every 20 ms, and only while no command is being written (it tries
    /// the write lock, never waits on it), so what it returns is written at once, within the
    /// write timeout; a failed write ends the connection with [`NetLoss::WriteFailed`]. The
    /// default writes nothing.
    fn keepalive(&mut self, _now: Instant) -> Option<&[u8]> {
        None
    }
}

/// Maps a failed connection attempt.
fn connect_error(kind: ErrorKind) -> SdrHalError {
    match kind {
        ErrorKind::ConnectionRefused => SdrHalError::ConnectionRefused,
        ErrorKind::TimedOut | ErrorKind::WouldBlock => SdrHalError::ConnectionTimeout,
        _ => SdrHalError::HostUnreachable,
    }
}

/// Resolves the endpoint and connects to the first address that answers, within the connect
/// timeout overall (resolution included).
///
/// # Errors
///
/// `NameUnresolved`; `ConnectionRefused` when an address refused (the host is up, no server on
/// the port); otherwise the failure of the last address tried: `ConnectionTimeout` (also when the
/// time ran out) or `HostUnreachable`.
// By reference, as the test support exports it; the lint fires only in a build without it.
#[allow(clippy::trivially_copy_pass_by_ref)]
pub fn connect(endpoint: &Endpoint, resolver: &Resolver) -> Result<Link, SdrHalError> {
    let deadline = Instant::now() + endpoint.connect_timeout;
    let addresses = resolver.resolve(
        &endpoint.key,
        &endpoint.host,
        endpoint.port,
        endpoint.connect_timeout,
    )?;
    let mut failure = SdrHalError::ConnectionTimeout;
    let mut refused = false;
    for address in addresses {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            failure = SdrHalError::ConnectionTimeout;
            break;
        }
        match TcpStream::connect_timeout(&address, left) {
            Ok(stream) => return Link::new(stream, endpoint),
            Err(error) => {
                failure = connect_error(error.kind());
                refused |= failure == SdrHalError::ConnectionRefused;
            }
        }
    }
    Err(if refused {
        SdrHalError::ConnectionRefused
    } else {
        failure
    })
}

/// A connected socket before its reader thread: the protocol's handshake.
#[derive(Debug)]
pub struct Link {
    stream: TcpStream,
    inactivity_timeout: Duration,
}

impl Link {
    fn new(stream: TcpStream, endpoint: &Endpoint) -> Result<Self, SdrHalError> {
        let write_timeout = Some(endpoint.write_timeout.max(Duration::from_millis(1)));
        stream
            .set_nodelay(true)
            .and_then(|()| stream.set_write_timeout(write_timeout))
            .map_err(|_| SdrHalError::Disconnected)?;
        Ok(Self {
            stream,
            inactivity_timeout: endpoint.inactivity_timeout,
        })
    }

    /// The address connected to.
    #[must_use]
    pub fn peer(&self) -> Option<SocketAddr> {
        self.stream.peer_addr().ok()
    }

    /// Writes a whole message within the write timeout.
    ///
    /// # Errors
    ///
    /// `Disconnected` when the write fails or times out.
    pub fn send(&mut self, bytes: &[u8]) -> Result<(), SdrHalError> {
        self.stream
            .write_all(bytes)
            .map_err(|_| SdrHalError::Disconnected)
    }

    /// Reads exactly `buffer.len()` bytes within `timeout`.
    ///
    /// # Errors
    ///
    /// [`NetLoss::Silent`] when the time runs out, [`NetLoss::Closed`] at end of stream,
    /// [`NetLoss::Reset`] when a read fails.
    pub fn read_exact(&mut self, buffer: &mut [u8], timeout: Duration) -> Result<(), NetLoss> {
        let deadline = Instant::now() + timeout;
        let mut filled = 0;
        while filled < buffer.len() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(NetLoss::Silent);
            }
            self.stream
                .set_read_timeout(Some(left))
                .map_err(|_| NetLoss::Reset)?;
            match self.stream.read(&mut buffer[filled..]) {
                Ok(0) => return Err(NetLoss::Closed),
                Ok(read) => filled += read,
                Err(error) if is_timeout(error.kind()) => {}
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(NetLoss::Reset),
            }
        }
        Ok(())
    }

    /// Starts the reader thread with the protocol's sink and a byte buffer of `chunk_bytes` (at
    /// least 512).
    ///
    /// # Errors
    ///
    /// `Disconnected` when the socket cannot be shared or the thread cannot start (the socket is
    /// closed).
    pub fn start<S: StreamSink>(
        self,
        sink: S,
        chunk_bytes: usize,
    ) -> Result<Connection, SdrHalError> {
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            loss: AtomicU8::new(0),
            inactivity_ms: AtomicU64::new(millis(self.inactivity_timeout)),
            write: Mutex::new(()),
        });
        let read_side = self.stream.try_clone().map_err(|_| {
            let _ = self.stream.shutdown(Shutdown::Both);
            SdrHalError::Disconnected
        })?;
        read_side
            .set_read_timeout(Some(POLL))
            .map_err(|_| SdrHalError::Disconnected)?;
        let name = format!("swr-net-{}", NEXT_READER.fetch_add(1, Ordering::Relaxed));
        let thread_shared = Arc::clone(&shared);
        let chunk_bytes = chunk_bytes.max(MIN_CHUNK_BYTES);
        let thread = thread::Builder::new()
            .name(name.clone())
            .spawn(move || run(read_side, &thread_shared, sink, chunk_bytes))
            .map_err(|_| {
                let _ = self.stream.shutdown(Shutdown::Both);
                SdrHalError::Disconnected
            })?;
        Ok(Connection {
            stream: self.stream,
            shared,
            thread: Some(thread),
            name,
        })
    }
}

fn is_timeout(kind: ErrorKind) -> bool {
    matches!(kind, ErrorKind::TimedOut | ErrorKind::WouldBlock)
}

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis())
        .unwrap_or(u64::MAX)
        .max(1)
}

/// State shared by a connection and its reader thread.
struct Shared {
    stop: AtomicBool,
    /// The first loss (`NetLoss` as `u8`), 0 while none.
    loss: AtomicU8,
    inactivity_ms: AtomicU64,
    /// Serialises the commands of the connection and the keep-alives of the reader thread, which
    /// only tries it.
    write: Mutex<()>,
}

impl Shared {
    /// Records `loss` unless one was recorded first; returns the one that stays.
    fn record(&self, loss: NetLoss) -> NetLoss {
        match self
            .loss
            .compare_exchange(0, loss as u8, Ordering::AcqRel, Ordering::Acquire)
        {
            Ok(_) => loss,
            Err(first) => NetLoss::from_u8(first).unwrap_or(loss),
        }
    }

    fn loss(&self) -> Option<NetLoss> {
        NetLoss::from_u8(self.loss.load(Ordering::Acquire))
    }
}

/// The reader thread.
fn run<S: StreamSink>(mut socket: TcpStream, shared: &Shared, mut sink: S, chunk_bytes: usize) {
    let mut buffer = vec![0_u8; chunk_bytes];
    let mut filled = 0;
    let mut first_at: Option<Instant> = None;
    let mut last_byte = Instant::now();
    let mut chunks = 0_u64;
    let loss = loop {
        if shared.stop.load(Ordering::Acquire) {
            break None;
        }
        let read = socket.read(&mut buffer[filled..]);
        let now = Instant::now();
        let ended = match read {
            Ok(0) => Some(NetLoss::Closed),
            Ok(count) => {
                filled += count;
                last_byte = now;
                first_at.get_or_insert(now);
                None
            }
            Err(error) if is_timeout(error.kind()) => {
                let limit = Duration::from_millis(shared.inactivity_ms.load(Ordering::Relaxed));
                (now.duration_since(last_byte) >= limit).then_some(NetLoss::Silent)
            }
            Err(error) if error.kind() == ErrorKind::Interrupted => None,
            Err(_) => Some(NetLoss::Reset),
        };
        // Bytes received before the end still reach the sink.
        let due = first_at.is_some_and(|at| {
            filled == buffer.len() || ended.is_some() || now.duration_since(at) >= FLUSH_AFTER
        });
        if due && let Some(at) = first_at.take() {
            let result = sink.on_bytes(&buffer[..filled], at);
            filled = 0;
            chunks += 1;
            #[cfg(feature = "test-support")]
            if let Some(hook) = CHUNK_HOOK.get() {
                hook(chunks);
            }
            if let Err(fault) = result {
                break Some(fault);
            }
        }
        if let Some(loss) = ended {
            // A stop of the station also breaks the read: it is not a loss.
            if shared.stop.load(Ordering::Acquire) {
                break None;
            }
            break Some(loss);
        }
        if let Ok(_writing) = shared.write.try_lock()
            && let Some(message) = sink.keepalive(now)
            && (&socket).write_all(message).is_err()
        {
            break Some(NetLoss::WriteFailed);
        }
    };
    let _ = chunks;
    let loss = match loss {
        Some(loss) => Some(shared.record(loss)),
        // A failed write may have ended the connection before the stop.
        None => shared.loss(),
    };
    let _ = socket.shutdown(Shutdown::Both);
    sink.on_end(loss);
}

/// A connected source: the command side, and the reader thread draining the stream.
///
/// Dropping it closes it ([`Connection::close`]).
#[derive(Debug)]
pub struct Connection {
    stream: TcpStream,
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    name: String,
}

impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shared")
            .field("loss", &self.loss())
            .finish_non_exhaustive()
    }
}

impl Connection {
    /// Writes one command within the write timeout. A failed write is a loss: the connection is
    /// shut down and the reader ends.
    ///
    /// # Errors
    ///
    /// `Disconnected` when the write fails, the error of the loss when the connection already
    /// ended, `InvalidState` after [`Connection::close`].
    pub fn send(&mut self, bytes: &[u8]) -> Result<(), SdrHalError> {
        if let Some(loss) = self.shared.loss() {
            return Err(loss.error());
        }
        if self.thread.is_none() {
            return Err(SdrHalError::InvalidState {
                operation: crate::contract::Operation::Disconnect,
                reason: "the connection is closed",
            });
        }
        let written = {
            let _writing = self
                .shared
                .write
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.stream.write_all(bytes)
        };
        if written.is_err() {
            let loss = self.shared.record(NetLoss::WriteFailed);
            let _ = self.stream.shutdown(Shutdown::Both);
            return Err(loss.error());
        }
        Ok(())
    }

    /// The loss that ended the connection, `None` while it is up or after a close by the station.
    #[must_use]
    pub fn loss(&self) -> Option<NetLoss> {
        self.shared.loss()
    }

    /// Whether the reader thread still runs.
    #[must_use]
    pub fn is_reading(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Name of the reader thread (`swr-net-<n>`).
    #[must_use]
    pub fn reader_name(&self) -> &str {
        &self.name
    }

    /// Changes the silence after which the reader ends (a protocol that is idle between pings
    /// waits longer than one that streams).
    pub fn set_inactivity_timeout(&self, timeout: Duration) {
        self.shared
            .inactivity_ms
            .store(millis(timeout), Ordering::Relaxed);
    }

    /// Stops the reader thread, shuts the socket down and waits for the thread (within one poll
    /// of the reader). Idempotent.
    pub fn close(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        let _ = self.stream.shutdown(Shutdown::Both);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connection_failures_map_to_their_codes() {
        assert_eq!(
            connect_error(ErrorKind::ConnectionRefused),
            SdrHalError::ConnectionRefused
        );
        assert_eq!(
            connect_error(ErrorKind::TimedOut),
            SdrHalError::ConnectionTimeout
        );
        assert_eq!(
            connect_error(ErrorKind::HostUnreachable),
            SdrHalError::HostUnreachable
        );
        assert_eq!(
            connect_error(ErrorKind::NetworkUnreachable),
            SdrHalError::HostUnreachable
        );
    }

    #[test]
    fn the_first_loss_stays() {
        let shared = Shared {
            stop: AtomicBool::new(false),
            loss: AtomicU8::new(0),
            inactivity_ms: AtomicU64::new(1),
            write: Mutex::new(()),
        };
        assert_eq!(shared.loss(), None);
        assert_eq!(shared.record(NetLoss::WriteFailed), NetLoss::WriteFailed);
        assert_eq!(shared.record(NetLoss::Reset), NetLoss::WriteFailed);
        assert_eq!(shared.loss(), Some(NetLoss::WriteFailed));
        assert_eq!(millis(Duration::ZERO), 1);
    }
}

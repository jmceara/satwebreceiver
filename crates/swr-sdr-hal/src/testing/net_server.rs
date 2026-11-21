// SPDX-License-Identifier: GPL-3.0-or-later

//! Scriptable TCP server for the network sources (task 279): the stand-in for an `rtl_tcp` or
//! `SpyServer` host, on loopback, without a network or a dongle.
//!
//! The server listens on `127.0.0.1:0` (or any address given), serves one client at a time and,
//! following its [`ServerScript`], sends a greeting, then a generated stream at a set rate. The
//! stream is a byte counter (byte `n` of the stream is `n mod 256`), so a test can check that
//! nothing was reordered. Every byte the client sends is recorded. A test can stall the stream
//! (silence without closing), inject bytes, close the client, stop listening (the port then
//! refuses) and start again on the same port: the host switched off and on.
//!
//! Every wait is bounded; [`TestServer::stop`] (also on drop) closes the sockets and joins every
//! thread of the server.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// Pause of the server's polling loops.
const TICK: Duration = Duration::from_millis(2);

/// What the server does with each client.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerScript {
    /// Bytes sent first to each client (empty: none).
    pub greeting: Vec<u8>,
    /// Whether the generated stream starts right after the greeting (it can be switched with
    /// [`TestServer::set_streaming`]).
    pub stream: bool,
    /// Stream rate in bytes per second; `None`: as fast as the client reads.
    pub rate: Option<u64>,
    /// Bytes per write of the stream.
    pub chunk_bytes: usize,
    /// Accept each client and close it at once (a server busy with another client).
    pub close_on_accept: bool,
}

impl Default for ServerScript {
    fn default() -> Self {
        Self {
            greeting: Vec::new(),
            stream: true,
            rate: None,
            chunk_bytes: 4096,
            close_on_accept: false,
        }
    }
}

/// The stream byte at a position of the stream.
#[must_use]
#[allow(clippy::cast_possible_truncation)] // the counter wraps by design
pub fn stream_byte(position: u64) -> u8 {
    position as u8
}

/// One connected client.
struct Client {
    /// A clone of the socket, to shut it down and to inject bytes.
    socket: TcpStream,
    /// Serialises the writes of the stream and the injected bytes.
    write: Mutex<()>,
    /// Set when the server closes the client or the connection ends.
    gone: AtomicBool,
}

/// State shared by the server's threads.
struct Shared {
    stop: AtomicBool,
    stalled: AtomicBool,
    streaming: AtomicBool,
    accepted: AtomicUsize,
    /// Clients that closed their side while the server still served them.
    closed_by_client: AtomicUsize,
    sent: AtomicU64,
    received: Mutex<Vec<u8>>,
    client: Mutex<Option<Arc<Client>>>,
    threads: Mutex<Vec<JoinHandle<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A scriptable TCP server; see the module documentation.
pub struct TestServer {
    address: SocketAddr,
    script: ServerScript,
    shared: Arc<Shared>,
    accept: Option<JoinHandle<()>>,
}

impl TestServer {
    /// Starts a server on `127.0.0.1` with a free port.
    ///
    /// # Errors
    ///
    /// The error of `bind` or of the thread start.
    pub fn start(script: ServerScript) -> io::Result<Self> {
        Self::start_at(SocketAddr::from(([127, 0, 0, 1], 0)), script)
    }

    /// Starts a server on `address` (`[::1]:0` for IPv6, or the address of a stopped server to
    /// come back on its port).
    ///
    /// # Errors
    ///
    /// The error of `bind` or of the thread start.
    pub fn start_at(address: SocketAddr, script: ServerScript) -> io::Result<Self> {
        let listener = TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        let address = listener.local_addr()?;
        let shared = Arc::new(Shared {
            stop: AtomicBool::new(false),
            stalled: AtomicBool::new(false),
            streaming: AtomicBool::new(script.stream),
            accepted: AtomicUsize::new(0),
            closed_by_client: AtomicUsize::new(0),
            sent: AtomicU64::new(0),
            received: Mutex::new(Vec::new()),
            client: Mutex::new(None),
            threads: Mutex::new(Vec::new()),
        });
        let accept_shared = Arc::clone(&shared);
        let accept_script = script.clone();
        let accept = thread::Builder::new()
            .name("swr-test-net".into())
            .spawn(move || accept_loop(&listener, &accept_shared, &accept_script))?;
        Ok(Self {
            address,
            script,
            shared,
            accept: Some(accept),
        })
    }

    /// The address the server listens on.
    #[must_use]
    pub fn addr(&self) -> SocketAddr {
        self.address
    }

    /// The port the server listens on.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// Clients accepted since the server started.
    #[must_use]
    pub fn accepted(&self) -> usize {
        self.shared.accepted.load(Ordering::Acquire)
    }

    /// Clients that closed their side of the connection while served.
    #[must_use]
    pub fn closed_by_client(&self) -> usize {
        self.shared.closed_by_client.load(Ordering::Acquire)
    }

    /// Stream bytes sent since the server started.
    #[must_use]
    pub fn bytes_sent(&self) -> u64 {
        self.shared.sent.load(Ordering::Acquire)
    }

    /// Every byte received from the clients, in order.
    #[must_use]
    pub fn received(&self) -> Vec<u8> {
        lock(&self.shared.received).clone()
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

    /// Stops sending without closing (a host that hangs).
    pub fn stall(&self) {
        self.shared.stalled.store(true, Ordering::Release);
    }

    /// Sends again after [`TestServer::stall`].
    pub fn resume(&self) {
        self.shared.stalled.store(false, Ordering::Release);
    }

    /// Switches the generated stream on or off (a server that streams only on request).
    pub fn set_streaming(&self, streaming: bool) {
        self.shared.streaming.store(streaming, Ordering::Release);
    }

    /// Sends `bytes` to the current client, between two writes of the stream.
    ///
    /// # Errors
    ///
    /// `NotConnected` without a client; the error of the write.
    pub fn send(&self, bytes: &[u8]) -> io::Result<()> {
        let Some(client) = lock(&self.shared.client).clone() else {
            return Err(io::Error::from(ErrorKind::NotConnected));
        };
        let _write = lock(&client.write);
        (&client.socket).write_all(bytes)
    }

    /// Closes the current client and keeps listening.
    pub fn close_client(&self) {
        if let Some(client) = lock(&self.shared.client).take() {
            close(&client);
        }
    }

    /// Stops listening and closes the client: the port refuses connections until
    /// [`TestServer::restart`]. Joins every thread of the server. Idempotent.
    pub fn stop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        if let Some(accept) = self.accept.take() {
            let _ = accept.join();
        }
        self.close_client();
        let threads: Vec<_> = lock(&self.shared.threads).drain(..).collect();
        for thread in threads {
            let _ = thread.join();
        }
    }

    /// Listens again on the same port with the same script (counters and records start over).
    ///
    /// # Errors
    ///
    /// The error of `bind` (the port taken meanwhile).
    pub fn restart(&mut self) -> io::Result<()> {
        self.stop();
        *self = Self::start_at(self.address, self.script.clone())?;
        Ok(())
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn close(client: &Client) {
    client.gone.store(true, Ordering::Release);
    let _ = client.socket.shutdown(Shutdown::Both);
}

fn accept_loop(listener: &TcpListener, shared: &Arc<Shared>, script: &ServerScript) {
    while !shared.stop.load(Ordering::Acquire) {
        let socket = match listener.accept() {
            Ok((socket, _)) => socket,
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                thread::sleep(TICK);
                continue;
            }
            Err(_) => {
                thread::sleep(TICK);
                continue;
            }
        };
        shared.accepted.fetch_add(1, Ordering::AcqRel);
        if script.close_on_accept {
            let _ = socket.shutdown(Shutdown::Both);
            continue;
        }
        if let Err(error) = serve(socket, shared, script) {
            // A client that cannot be served is closed; the server keeps listening.
            let _ = error;
        }
    }
}

/// Starts the writer and the recorder of a new client, replacing the previous one.
fn serve(socket: TcpStream, shared: &Arc<Shared>, script: &ServerScript) -> io::Result<()> {
    // An accepted socket may inherit the listener's non-blocking mode.
    socket.set_nonblocking(false)?;
    socket.set_nodelay(true)?;
    let client = Arc::new(Client {
        socket: socket.try_clone()?,
        write: Mutex::new(()),
        gone: AtomicBool::new(false),
    });
    if let Some(previous) = lock(&shared.client).replace(Arc::clone(&client)) {
        close(&previous);
    }
    let reader = socket.try_clone()?;
    let (writer_shared, writer_client, writer_script) =
        (Arc::clone(shared), Arc::clone(&client), script.clone());
    let writer = thread::Builder::new()
        .name("swr-test-net".into())
        .spawn(move || write_loop(socket, &writer_shared, &writer_client, &writer_script))?;
    let (reader_shared, reader_client) = (Arc::clone(shared), client);
    let recorder = thread::Builder::new()
        .name("swr-test-net".into())
        .spawn(move || record_loop(reader, &reader_shared, &reader_client))?;
    let mut threads = lock(&shared.threads);
    threads.retain(|t| !t.is_finished());
    threads.push(writer);
    threads.push(recorder);
    Ok(())
}

fn write_loop(mut socket: TcpStream, shared: &Shared, client: &Client, script: &ServerScript) {
    if !script.greeting.is_empty() {
        let _write = lock(&client.write);
        if socket.write_all(&script.greeting).is_err() {
            return;
        }
    }
    let mut chunk = vec![0_u8; script.chunk_bytes.max(1)];
    let mut position = 0_u64;
    let mut next_at = Instant::now();
    loop {
        if shared.stop.load(Ordering::Acquire) || client.gone.load(Ordering::Acquire) {
            return;
        }
        if shared.stalled.load(Ordering::Acquire) || !shared.streaming.load(Ordering::Acquire) {
            thread::sleep(TICK);
            next_at = Instant::now();
            continue;
        }
        let now = Instant::now();
        if now < next_at {
            thread::sleep((next_at - now).min(TICK));
            continue;
        }
        for (offset, byte) in (position..).zip(chunk.iter_mut()) {
            *byte = stream_byte(offset);
        }
        {
            let _write = lock(&client.write);
            if socket.write_all(&chunk).is_err() {
                return;
            }
        }
        position += chunk.len() as u64;
        shared.sent.fetch_add(chunk.len() as u64, Ordering::AcqRel);
        if let Some(rate) = script.rate.filter(|r| *r > 0) {
            let nanos = (chunk.len() as u128 * 1_000_000_000) / u128::from(rate);
            next_at += Duration::from_nanos(u64::try_from(nanos).unwrap_or(u64::MAX));
            // No burst to catch up after a slow write.
            let floor = Instant::now().checked_sub(Duration::from_millis(100));
            if floor.is_some_and(|floor| next_at < floor) {
                next_at = Instant::now();
            }
        }
    }
}

fn record_loop(mut socket: TcpStream, shared: &Shared, client: &Client) {
    let mut buffer = [0_u8; 4096];
    loop {
        match socket.read(&mut buffer) {
            Ok(0) | Err(_) => {
                if !client.gone.swap(true, Ordering::AcqRel) {
                    shared.closed_by_client.fetch_add(1, Ordering::AcqRel);
                }
                let _ = socket.shutdown(Shutdown::Both);
                return;
            }
            Ok(count) => lock(&shared.received).extend_from_slice(&buffer[..count]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_server_greets_streams_records_and_comes_back_on_its_port() {
        let mut server = TestServer::start(ServerScript {
            greeting: b"HI".to_vec(),
            chunk_bytes: 16,
            ..ServerScript::default()
        })
        .unwrap();
        let mut client = TcpStream::connect(server.addr()).unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut bytes = [0_u8; 34];
        client.read_exact(&mut bytes).unwrap();
        assert_eq!(&bytes[..2], b"HI");
        assert!((0..32).all(|n| bytes[2 + n] == stream_byte(n as u64)));
        client.write_all(&[1, 2, 3]).unwrap();
        assert!(server.wait_until(Duration::from_secs(5), |s| s.received() == [1, 2, 3]));
        drop(client);
        assert!(server.wait_until(Duration::from_secs(5), |s| s.closed_by_client() == 1));

        let port = server.port();
        server.stop();
        assert!(TcpStream::connect(SocketAddr::from(([127, 0, 0, 1], port))).is_err());
        server.restart().unwrap();
        assert_eq!(server.port(), port);
        assert!(TcpStream::connect(server.addr()).is_ok());
        assert!(server.wait_until(Duration::from_secs(5), |s| s.accepted() == 1));
    }
}

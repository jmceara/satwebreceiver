// SPDX-License-Identifier: GPL-3.0-or-later

//! The reader-thread side of a `SpyServer` connection: frames the messages, hands the IQ bodies
//! to the transport's sample sink, counts the sequence gaps, hands `CLIENT_SYNC` over to the
//! device and writes the `PING` keep-alive and the commands of a hand-over of control.
//!
//! Reception first (`docs/architecture/data-flow.md`): nothing here allocates, logs or waits on a
//! lock. `CLIENT_SYNC` reaches the device through a latest-value hand-over (a sequence-counted
//! set of atomics the reader never waits on); the settings to re-apply when control is handed
//! over are read with `try_lock` and tried again at the next poll when the device holds them.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::drivers::net::{NetLoss, SampleSink, StreamSink, WireSample};

use super::protocol::{
    CLIENT_SYNC_BYTES, ClientSync, DeviceInfo, HEADER_BYTES, Header, HeaderFault, MSG_CLIENT_SYNC,
    PING, SET_SETTING_BYTES, SETTING_GAIN, SETTING_IQ_DECIMATION, SETTING_IQ_FREQUENCY,
    set_setting,
};

/// Interval of the `PING` keep-alive: the server sends nothing while the stream is off, and its
/// `PONG` keeps the connection's inactivity limit from being reached.
pub(crate) const PING_INTERVAL: Duration = Duration::from_secs(2);

/// Settings the station re-applies when the server hands control over (ADR-034 decision 5 b).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Wanted {
    pub(crate) frequency: u32,
    pub(crate) decimation: u32,
    /// `None` on a receiver without a gain.
    pub(crate) gain: Option<u32>,
}

/// State shared by the device and its reader thread.
#[derive(Debug)]
pub(crate) struct Control {
    /// Latest `CLIENT_SYNC`, as words; consistent when `version` is even and unchanged around
    /// the read.
    sync: [AtomicU32; ClientSync::WORDS],
    version: AtomicU64,
    /// The station controls the receiver (`false`: read-only).
    controlling: AtomicBool,
    /// Decimation of this client's IQ stream.
    decimation: AtomicU32,
    /// The settings to re-apply at a hand-over: the last the station asked for.
    wanted: Mutex<Option<Wanted>>,
    /// Sequence gaps of the server (messages lost upstream) and the samples they held.
    gap_events: AtomicU64,
    gap_samples: AtomicU64,
    /// Hand-overs of control the reader carried out.
    handovers: AtomicU64,
}

impl Control {
    pub(crate) fn new(sync: ClientSync, decimation: u32) -> Self {
        let control = Self {
            sync: Default::default(),
            version: AtomicU64::new(0),
            controlling: AtomicBool::new(sync.can_control),
            decimation: AtomicU32::new(decimation),
            wanted: Mutex::new(None),
            gap_events: AtomicU64::new(0),
            gap_samples: AtomicU64::new(0),
            handovers: AtomicU64::new(0),
        };
        control.publish(sync);
        control
    }

    /// Writer (the reader thread, or the constructor): stores the latest `CLIENT_SYNC`.
    fn publish(&self, sync: ClientSync) {
        self.version.fetch_add(1, Ordering::AcqRel);
        for (slot, word) in self.sync.iter().zip(sync.to_words()) {
            slot.store(word, Ordering::Release);
        }
        self.version.fetch_add(1, Ordering::AcqRel);
    }

    /// The latest `CLIENT_SYNC`. A read that races a write is retried a few times; the last read
    /// is returned after that (a field may then be one write old).
    pub(crate) fn sync(&self) -> ClientSync {
        let mut words = [0_u32; ClientSync::WORDS];
        for _ in 0..8 {
            let before = self.version.load(Ordering::Acquire);
            for (word, slot) in words.iter_mut().zip(&self.sync) {
                *word = slot.load(Ordering::Acquire);
            }
            if before.is_multiple_of(2) && self.version.load(Ordering::Acquire) == before {
                break;
            }
            std::hint::spin_loop();
        }
        ClientSync::from_words(words)
    }

    pub(crate) fn in_control(&self) -> bool {
        self.controlling.load(Ordering::Acquire)
    }

    pub(crate) fn decimation(&self) -> u32 {
        self.decimation.load(Ordering::Acquire)
    }

    pub(crate) fn set_decimation(&self, decimation: u32) {
        self.decimation.store(decimation, Ordering::Release);
    }

    /// Device: records the settings to re-apply at a hand-over.
    pub(crate) fn set_wanted(&self, wanted: Wanted) {
        *self.wanted.lock().unwrap_or_else(PoisonError::into_inner) = Some(wanted);
    }

    pub(crate) fn gaps(&self) -> (u64, u64) {
        (
            self.gap_events.load(Ordering::Relaxed),
            self.gap_samples.load(Ordering::Relaxed),
        )
    }

    pub(crate) fn handovers(&self) -> u64 {
        self.handovers.load(Ordering::Acquire)
    }
}

/// Where the framing is.
#[derive(Clone, Copy, Debug)]
enum Part {
    /// Reading a header; `HEADER_BYTES` held so far in `header`.
    Header,
    /// Reading the body of a message: `left` bytes to go.
    Body { kind: Body, left: u32 },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Body {
    /// IQ samples of the connection's format.
    Iq,
    /// `CLIENT_SYNC`, kept in `control_body`.
    Sync,
    /// Anything else (`DEVICE_INFO`, `PONG`, a type the driver does not read): skipped.
    Skip,
}

/// The sink of a `SpyServer` connection, owned by its reader thread.
pub(crate) struct SpySink<T: WireSample> {
    samples: SampleSink<T>,
    control: std::sync::Arc<Control>,
    info: DeviceInfo,
    /// Message type of this connection's IQ messages.
    iq_kind: u16,
    part: Part,
    header: [u8; HEADER_BYTES],
    header_len: usize,
    control_body: [u8; CLIENT_SYNC_BYTES],
    control_len: usize,
    /// Sequence number of the last message.
    last_sequence: Option<u32>,
    /// Samples of the last IQ message: the estimate of a lost message's size.
    last_iq_samples: u64,
    /// IQ centre of the last `CLIENT_SYNC`.
    last_centre: u32,
    /// A hand-over of control is due.
    handover_due: bool,
    handover: [u8; 3 * SET_SETTING_BYTES],
    next_ping: Instant,
    ping_interval: Duration,
}

impl<T: WireSample> SpySink<T> {
    /// The sink after the handshake: `last_sequence` is the sequence number of the last message
    /// read by the handshake.
    pub(crate) fn new(
        samples: SampleSink<T>,
        control: std::sync::Arc<Control>,
        info: DeviceInfo,
        iq_kind: u16,
        last_sequence: Option<u32>,
        ping_interval: Duration,
    ) -> Self {
        let last_centre = control.sync().iq_center;
        Self {
            samples,
            control,
            info,
            iq_kind,
            part: Part::Header,
            header: [0; HEADER_BYTES],
            header_len: 0,
            control_body: [0; CLIENT_SYNC_BYTES],
            control_len: 0,
            last_sequence,
            last_iq_samples: 0,
            last_centre,
            handover_due: false,
            handover: [0; 3 * SET_SETTING_BYTES],
            next_ping: Instant::now() + ping_interval,
            ping_interval,
        }
    }

    /// A complete header: checks it, counts a sequence gap and picks how to read its body.
    fn on_header(&mut self) -> Result<(), NetLoss> {
        let header = Header::parse(&self.header).map_err(|fault| match fault {
            HeaderFault::Version => NetLoss::ProtocolVersion,
            HeaderFault::Oversized | HeaderFault::Foreign => NetLoss::Protocol,
        })?;
        let kind = if header.is_iq() {
            // Only IQ messages are numbered as one series: the server's other messages (the
            // `CLIENT_SYNC` it repeats, for example) carry their own numbers, often 0, and
            // comparing them reported a gap of about one second of samples at each of them.
            if let Some(last) = self.last_sequence {
                let gap = header.sequence.wrapping_sub(last).wrapping_sub(1);
                // A number that went backwards (a server restarting its count) is no loss.
                if gap > 0 && gap < u32::MAX / 2 {
                    let samples = u64::from(gap).saturating_mul(self.last_iq_samples);
                    self.control.gap_events.fetch_add(1, Ordering::Relaxed);
                    self.control
                        .gap_samples
                        .fetch_add(samples, Ordering::Relaxed);
                    self.samples.note_loss(samples);
                }
            }
            self.last_sequence = Some(header.sequence);
            let whole = usize::try_from(header.body).is_ok_and(|b| b % T::BYTES == 0);
            if header.kind != self.iq_kind || !whole {
                // A format the station did not ask for, or a split sample.
                return Err(NetLoss::Protocol);
            }
            self.last_iq_samples = u64::from(header.body) / T::BYTES as u64;
            Body::Iq
        } else if header.kind == MSG_CLIENT_SYNC {
            self.control_len = 0;
            Body::Sync
        } else {
            Body::Skip
        };
        self.part = Part::Body {
            kind,
            left: header.body,
        };
        if header.body == 0 {
            self.end_body(kind)?;
        }
        Ok(())
    }

    /// The body of a message is complete.
    fn end_body(&mut self, kind: Body) -> Result<(), NetLoss> {
        self.part = Part::Header;
        self.header_len = 0;
        if kind == Body::Sync {
            let sync = ClientSync::parse(&self.control_body[..self.control_len], &self.info)
                .ok_or(NetLoss::Protocol)?;
            self.on_sync(sync);
        }
        Ok(())
    }

    /// A new `CLIENT_SYNC`: hands it to the device, marks a retune as a discontinuity and
    /// prepares a hand-over when control became allowed.
    fn on_sync(&mut self, sync: ClientSync) {
        self.control.publish(sync);
        if sync.iq_center != self.last_centre {
            self.last_centre = sync.iq_center;
            self.samples.note_discontinuity();
        }
        if !sync.can_control {
            self.handover_due = false;
            self.control.controlling.store(false, Ordering::Release);
        } else if !self.control.in_control() {
            self.handover_due = true;
        }
    }

    /// The commands of a due hand-over, once the device's wanted settings can be read.
    fn take_handover(&mut self) -> Option<usize> {
        let wanted = *self.control.wanted.try_lock().ok()?;
        self.handover_due = false;
        let mut len = 0;
        if let Some(wanted) = wanted {
            let mut push = |setting, value| {
                self.handover[len..len + SET_SETTING_BYTES]
                    .copy_from_slice(&set_setting(setting, value));
                len += SET_SETTING_BYTES;
            };
            push(SETTING_IQ_DECIMATION, wanted.decimation);
            push(SETTING_IQ_FREQUENCY, wanted.frequency);
            if let Some(gain) = wanted.gain {
                push(SETTING_GAIN, gain);
            }
            self.control
                .decimation
                .store(wanted.decimation, Ordering::Release);
            self.samples.note_discontinuity();
        }
        self.control.controlling.store(true, Ordering::Release);
        self.control.handovers.fetch_add(1, Ordering::AcqRel);
        Some(len)
    }
}

impl<T: WireSample> StreamSink for SpySink<T> {
    fn on_bytes(&mut self, mut bytes: &[u8], received_at: Instant) -> Result<(), NetLoss> {
        while !bytes.is_empty() {
            match self.part {
                Part::Header => {
                    let take = (HEADER_BYTES - self.header_len).min(bytes.len());
                    self.header[self.header_len..self.header_len + take]
                        .copy_from_slice(&bytes[..take]);
                    self.header_len += take;
                    bytes = &bytes[take..];
                    if self.header_len == HEADER_BYTES {
                        self.on_header()?;
                    }
                }
                Part::Body { kind, left } => {
                    let take = usize::try_from(left).map_or(bytes.len(), |l| l.min(bytes.len()));
                    let (body, rest) = bytes.split_at(take);
                    match kind {
                        Body::Iq => self.samples.push_bytes(body, received_at),
                        Body::Sync => {
                            let keep = (CLIENT_SYNC_BYTES - self.control_len).min(body.len());
                            self.control_body[self.control_len..self.control_len + keep]
                                .copy_from_slice(&body[..keep]);
                            self.control_len += keep;
                        }
                        Body::Skip => {}
                    }
                    bytes = rest;
                    // `take` is at most `left`, a `u32`.
                    let left = left - u32::try_from(take).unwrap_or(left);
                    if left == 0 {
                        self.end_body(kind)?;
                    } else {
                        self.part = Part::Body { kind, left };
                    }
                }
            }
        }
        Ok(())
    }

    fn on_end(&mut self, loss: Option<NetLoss>) {
        self.samples.end(loss);
    }

    fn keepalive(&mut self, now: Instant) -> Option<&[u8]> {
        if self.handover_due
            && let Some(len) = self.take_handover()
            && len > 0
        {
            return Some(&self.handover[..len]);
        }
        if now >= self.next_ping {
            self.next_ping = now + self.ping_interval;
            return Some(&PING);
        }
        None
    }
}

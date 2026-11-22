// SPDX-License-Identifier: GPL-3.0-or-later

//! The PNG encoder thread of the image handler (task 298).
//!
//! Encoding a full-disk image (5424 × 5424 samples) takes seconds on a Raspberry Pi. Done on the
//! pipeline's decoder thread it stops the link from the demodulator, the processing queue fills and
//! the acquisition drops blocks, which in turn leaves segments missing in the next images. The
//! handler hands the closed image to this thread instead: the pixels move through a small bounded
//! queue (never copied), the thread encodes, and the handler collects the finished product from
//! `handle`, `tick` and `flush`.

use std::sync::mpsc::{Receiver, SyncSender, TryRecvError, TrySendError, sync_channel};
use std::thread::{self, JoinHandle};

use crate::png::{PngError, encode_gray};
use crate::product::{ProductRecord, ProductStatus};

/// Images waiting for the thread besides the one it encodes; each holds up to 29 MB of samples.
const QUEUE: usize = 2;

/// What the handler keeps of an image to build its product once the bytes exist.
pub(crate) struct Meta {
    pub name: String,
    pub kind: String,
    pub status: ProductStatus,
    pub reason: Option<&'static str>,
    pub record: ProductRecord,
}

/// An image to encode.
pub(crate) struct Job {
    pub pixels: Vec<u8>,
    pub width: usize,
    pub height: usize,
    pub bits: u8,
    pub max_octets: usize,
    pub meta: Meta,
}

/// An encoded image, or why it could not be.
pub(crate) struct Done {
    pub meta: Meta,
    pub bytes: Result<Vec<u8>, PngError>,
}

impl Job {
    /// Encodes the image on the calling thread, releasing the samples first.
    pub(crate) fn run(self) -> Done {
        let bytes = encode_gray(
            &self.pixels,
            self.width,
            self.height,
            self.bits,
            self.max_octets,
        );
        Done {
            meta: self.meta,
            bytes,
        }
    }
}

/// The encoder thread and its two queues.
pub(crate) struct Encoder {
    jobs: SyncSender<Job>,
    done: Receiver<Done>,
    /// Jobs sent whose result was not taken yet.
    in_flight: usize,
    // Kept so the thread is detached cleanly: it ends when `jobs` is dropped.
    _thread: JoinHandle<()>,
}

impl Encoder {
    /// Starts the thread; `None` when the system refuses it (the caller then encodes inline).
    pub(crate) fn start() -> Option<Self> {
        let (jobs, jobs_rx) = sync_channel::<Job>(QUEUE);
        let (done_tx, done) = sync_channel::<Done>(QUEUE + 2);
        let thread = thread::Builder::new()
            .name("swr-img-encode".to_owned())
            .spawn(move || {
                for job in jobs_rx {
                    if done_tx.send(job.run()).is_err() {
                        break;
                    }
                }
            })
            .ok()?;
        Some(Self {
            jobs,
            done,
            in_flight: 0,
            _thread: thread,
        })
    }

    /// Queues `job`; gives it back when the queue is full or the thread is gone.
    pub(crate) fn submit(&mut self, job: Job) -> Result<(), Box<Job>> {
        match self.jobs.try_send(job) {
            Ok(()) => {
                self.in_flight += 1;
                Ok(())
            }
            Err(TrySendError::Full(job) | TrySendError::Disconnected(job)) => Err(Box::new(job)),
        }
    }

    /// A finished image, if one is ready.
    pub(crate) fn try_take(&mut self) -> Option<Done> {
        match self.done.try_recv() {
            Ok(done) => {
                self.in_flight -= 1;
                Some(done)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.in_flight = 0;
                None
            }
        }
    }

    /// Waits for the next finished image; `None` when nothing is in flight or the thread is gone.
    pub(crate) fn wait(&mut self) -> Option<Done> {
        if self.in_flight == 0 {
            return None;
        }
        if let Ok(done) = self.done.recv() {
            self.in_flight -= 1;
            Some(done)
        } else {
            self.in_flight = 0;
            None
        }
    }

    /// Images queued or encoding, whose result was not taken.
    pub(crate) fn in_flight(&self) -> usize {
        self.in_flight
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn job(value: u8, side: usize) -> Job {
        Job {
            pixels: vec![value; side * side],
            width: side,
            height: side,
            bits: 8,
            max_octets: 1 << 24,
            meta: Meta {
                name: format!("image-{value}.png"),
                kind: "image-abi".to_owned(),
                status: ProductStatus::Complete,
                reason: None,
                record: ProductRecord::new(),
            },
        }
    }

    #[test]
    fn results_come_back_in_order_and_equal_the_inline_encoding() {
        let mut encoder = Encoder::start().unwrap();
        for v in 1..=2 {
            assert!(encoder.submit(job(v, 64)).is_ok());
        }
        assert_eq!(encoder.in_flight(), 2);
        for v in 1..=2 {
            let done = encoder.wait().unwrap();
            assert_eq!(done.meta.name, format!("image-{v}.png"));
            assert_eq!(done.bytes.unwrap(), job(v, 64).run().bytes.unwrap());
        }
        assert_eq!(encoder.in_flight(), 0);
        assert!(encoder.wait().is_none());
    }

    #[test]
    fn a_full_queue_gives_the_job_back() {
        let mut encoder = Encoder::start().unwrap();
        let mut refused = 0;
        // A large first image keeps the thread busy while the queue fills.
        for v in 0..6 {
            let side = if v == 0 { 2048 } else { 64 };
            if encoder.submit(job(v, side)).is_err() {
                refused += 1;
            }
        }
        assert!(refused >= 1);
        while encoder.wait().is_some() {}
        assert_eq!(encoder.in_flight(), 0);
    }
}

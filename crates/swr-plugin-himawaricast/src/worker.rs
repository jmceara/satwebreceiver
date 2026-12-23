// SPDX-License-Identifier: GPL-3.0-or-later

//! The thread that makes the products (task 374). Decompressing and encoding an image takes seconds; on
//! the decode thread of the pipeline that would hold the demodulator back until samples are lost, and
//! the images of an observation are finished one after the other. The stage hands the received files
//! over and collects the products.
//!
//! Bounded: the files waiting by [`MAX_WAITING_OCTETS`], the products by [`READY`]. Beyond, the stage
//! waits.

use std::sync::mpsc::{Receiver, Sender, SyncSender, TryRecvError, channel, sync_channel};
use std::thread;

use crate::images::{Product, Products, ProductsCounters};

/// Octets of files handed over and not looked at yet, above which [`Worker::is_full`].
pub const MAX_WAITING_OCTETS: usize = 32 << 20;
/// Products waiting to be collected.
const READY: usize = 2;

enum Job {
    File(String, Vec<u8>),
    Finish,
}

/// What the thread gives back, in order.
#[derive(Debug)]
pub enum Made {
    /// A product.
    Product(Product),
    /// A file was used up; its octets.
    Used(usize, ProductsCounters),
    /// Everything given before [`Worker::finish`] was delivered.
    Finished,
}

/// The thread and its two queues.
#[derive(Debug)]
pub struct Worker {
    jobs: Sender<Job>,
    made: Receiver<Made>,
    waiting: usize,
    counters: ProductsCounters,
}

fn run(jobs: &Receiver<Job>, made: &SyncSender<Made>) {
    let mut products = Products::default();
    for job in jobs {
        let last = match job {
            Job::File(name, data) => {
                let octets = data.len();
                products.push(&name, data);
                Some(octets)
            }
            Job::Finish => {
                products.finish();
                None
            }
        };
        while let Some(product) = products.next_product() {
            if made.send(Made::Product(product)).is_err() {
                return;
            }
        }
        let end = last.map_or(Made::Finished, |n| Made::Used(n, products.counters()));
        if made.send(end).is_err() {
            return;
        }
    }
}

impl Worker {
    /// Starts the thread; `None` when the system refuses it. It ends by itself when the worker is
    /// dropped, after the image it is making.
    #[must_use]
    pub fn start() -> Option<Self> {
        let (jobs, taken) = channel();
        let (give, made) = sync_channel(READY);
        thread::Builder::new()
            .name("swr-hc-products".to_owned())
            .spawn(move || run(&taken, &give))
            .ok()?;
        Some(Self {
            jobs,
            made,
            waiting: 0,
            counters: ProductsCounters::default(),
        })
    }

    /// Hands a file over; `false` when the thread is gone.
    #[must_use]
    pub fn give(&mut self, name: String, data: Vec<u8>) -> bool {
        self.waiting += data.len();
        self.jobs.send(Job::File(name, data)).is_ok()
    }

    /// Closes the open images; [`Made::Finished`] follows them. `false` when the thread is gone.
    #[must_use]
    pub fn finish(&self) -> bool {
        self.jobs.send(Job::Finish).is_ok()
    }

    /// Whether the files waiting are over the bound.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.waiting > MAX_WAITING_OCTETS
    }

    /// The counters after the last file used up.
    #[must_use]
    pub fn counters(&self) -> ProductsCounters {
        self.counters
    }

    fn note(&mut self, made: Made) -> Made {
        if let Made::Used(octets, counters) = &made {
            self.waiting -= octets;
            self.counters = *counters;
        }
        made
    }

    /// What is ready.
    ///
    /// # Errors
    ///
    /// The thread is gone.
    pub fn try_take(&mut self) -> Result<Option<Made>, Gone> {
        match self.made.try_recv() {
            Ok(made) => Ok(Some(self.note(made))),
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => Err(Gone),
        }
    }

    /// Waits for the next one; for a caller that knows that one follows.
    ///
    /// # Errors
    ///
    /// The thread is gone.
    pub fn take(&mut self) -> Result<Made, Gone> {
        self.made
            .recv()
            .map(|made| self.note(made))
            .map_err(|_| Gone)
    }
}

/// The thread ended without being asked to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gone;

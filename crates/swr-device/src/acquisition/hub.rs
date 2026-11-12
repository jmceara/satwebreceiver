// SPDX-License-Identifier: GPL-3.0-or-later

//! The subscribers of one device: a fan-out whose outputs are attached and detached while the
//! acquisition runs, without stalling it.
//!
//! - **Attach** (any control thread) creates the subscriber's bounded queue there, records a
//!   [`QueueMonitor`] for the status and hands the producer end over: directly into the outputs
//!   when no acquisition thread holds them, otherwise through a bounded hand-over queue that the
//!   acquisition thread polls once per block (one atomic load when empty).
//! - **Detach** is dropping the receiver: the queue closes and its queued blocks return to the
//!   pool at once. The acquisition thread sees `Closed` at its next push, removes the output with
//!   `swap_remove` and passes the producer end to a bounded retire queue; the control side drops
//!   it later, so no memory is freed on the acquisition thread.
//! - The outputs vector is allocated with the subscriber limit as capacity: adopting an output
//!   never grows it.
//! - **Backpressure** (task 059): each output carries a gate whose stride the device worker sets
//!   from the degradation level and the subscriber's class; the acquisition thread offers a block
//!   to a gated output only every `stride` blocks and counts the others as skipped (one atomic
//!   load and one increment). The worker also feeds each subscriber's overload window at every
//!   snapshot ([`Hub::assess`]).
//!
//! Lock order on the control side: `control`, then `outputs`, then `handover`/`retired`. The
//! acquisition thread takes `outputs` only when it starts and ends, never per block.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use swr_core::{
    DegradationLevel, IqBlock, OverflowPolicy, Pushed, QueueError, QueueMonitor, Receiver, Sender,
    StandardState, StateReason, bounded,
};

use super::overload::OverloadWindow;
use super::{ConsumerClass, SubscriberSpec, SubscriberStatus};
use crate::error::CONSUMER_OVERLOADED_CODE;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Why a subscription was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AttachError {
    /// The limit of subscribers is reached.
    Limit(usize),
    /// A queue capacity of 0.
    InvalidCapacity,
    /// The device was released.
    Closed,
}

/// The rate gate of one output, shared by the worker (sets the stride) and the acquisition thread
/// (reads it, counts the skipped blocks).
#[derive(Debug)]
struct Gate {
    stride: AtomicU32,
    skipped: AtomicU64,
}

impl Gate {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            stride: AtomicU32::new(1),
            skipped: AtomicU64::new(0),
        })
    }
}

/// One output as the acquisition thread holds it.
#[derive(Debug)]
pub(crate) struct Output {
    sender: Sender<IqBlock>,
    gate: Arc<Gate>,
    class: ConsumerClass,
    /// Blocks seen since the output was attached (for the stride).
    seen: u32,
}

#[derive(Debug)]
struct Entry {
    name: Arc<str>,
    class: ConsumerClass,
    monitor: QueueMonitor<IqBlock>,
    gate: Arc<Gate>,
    window: OverloadWindow,
}

/// What the acquisition thread holds while it runs.
#[derive(Debug)]
pub(crate) struct Outputs {
    senders: Vec<Output>,
    handover: Receiver<Output>,
    retire: Sender<Output>,
}

/// What the worker learned at one assessment.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Assessment {
    /// The load of the most loaded processing subscriber, percent; `None` without one.
    pub(crate) processing_load: Option<u8>,
    /// Whether a subscriber whose losses are reception data loss (processing, recording) lost
    /// blocks within the window.
    pub(crate) lossless_dropping: bool,
}

/// Counts of one publication.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Published {
    /// Subscribers that queued the block.
    pub(crate) queued: usize,
    /// Subscribers that lost a block (this one or their oldest).
    pub(crate) lost: usize,
    /// Subscribers that were not offered the block (degraded rate).
    pub(crate) skipped: usize,
}

impl Outputs {
    /// Takes the outputs handed over since the last call. No allocation: the vector has the
    /// limit as capacity and the control side never hands over more than the limit.
    pub(crate) fn adopt(&mut self) {
        while let Ok(received) = self.handover.try_pop() {
            self.add(received.item);
        }
    }

    fn add(&mut self, output: Output) {
        if self.senders.len() == self.senders.capacity() {
            self.remove_closed();
        }
        if self.senders.len() < self.senders.capacity() {
            self.senders.push(output);
        } else {
            // Unreachable while the control side keeps the limit; refused rather than grown.
            self.retire_one(output);
        }
    }

    fn remove_closed(&mut self) {
        let mut index = 0;
        while index < self.senders.len() {
            if self.senders[index].sender.is_closed() {
                let sender = self.senders.swap_remove(index);
                self.retire_one(sender);
            } else {
                index += 1;
            }
        }
    }

    fn retire_one(&mut self, output: Output) {
        // The retire queue has the limit as capacity; if the control side has not collected it,
        // the end is dropped here (the queue's memory is kept alive by its monitor anyway).
        if let Pushed::Rejected(output) = self.retire.push(output) {
            drop(output);
        }
    }

    /// Whether every subscriber of reception data (processing, recording) has room for one more
    /// block: the condition a source paced by its consumers waits for (atomic loads only).
    pub(crate) fn lossless_have_room(&self) -> bool {
        self.senders.iter().all(|output| {
            if !output.class.is_lossless() || output.sender.is_closed() {
                return true;
            }
            let stats = output.sender.stats();
            stats.len < stats.capacity
        })
    }

    /// Offers the block to every subscriber whose gate lets it through; never blocks. A closed
    /// output is removed.
    pub(crate) fn publish(&mut self, block: &IqBlock) -> Published {
        let mut outcome = Published::default();
        let mut index = 0;
        while index < self.senders.len() {
            let output = &mut self.senders[index];
            let stride = output.gate.stride.load(Ordering::Relaxed).max(1);
            let turn = output.seen % stride;
            output.seen = output.seen.wrapping_add(1);
            if turn != 0 && !output.sender.is_closed() {
                output.gate.skipped.fetch_add(1, Ordering::Relaxed);
                outcome.skipped += 1;
                index += 1;
                continue;
            }
            match output.sender.push(block.clone()) {
                Pushed::Accepted => outcome.queued += 1,
                Pushed::DroppedOldest => {
                    outcome.queued += 1;
                    outcome.lost += 1;
                }
                Pushed::DroppedNewest | Pushed::Rejected(_) => outcome.lost += 1,
                Pushed::Closed(_) => {
                    let sender = self.senders.swap_remove(index);
                    self.retire_one(sender);
                    continue;
                }
            }
            index += 1;
        }
        outcome
    }

    /// Number of attached outputs.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.senders.len()
    }
}

/// The subscribers of one device.
#[derive(Debug)]
pub(crate) struct Hub {
    limit: usize,
    control: Mutex<Vec<Entry>>,
    /// `None` while an acquisition thread holds them.
    outputs: Mutex<Option<Outputs>>,
    handover: Mutex<Sender<Output>>,
    retired: Mutex<Receiver<Output>>,
    closed: AtomicBool,
    window: Duration,
}

impl Hub {
    pub(crate) fn new(limit: usize, window: Duration) -> Self {
        let limit = limit.max(1);
        // Capacities are at least 1: construction cannot fail.
        let (handover_tx, handover_rx) = bounded(limit, OverflowPolicy::Reject)
            .unwrap_or_else(|_| unreachable!("capacity at least 1"));
        let (retire_tx, retire_rx) = bounded(limit, OverflowPolicy::Reject)
            .unwrap_or_else(|_| unreachable!("capacity at least 1"));
        Self {
            limit,
            control: Mutex::new(Vec::with_capacity(limit)),
            outputs: Mutex::new(Some(Outputs {
                senders: Vec::with_capacity(limit),
                handover: handover_rx,
                retire: retire_tx,
            })),
            handover: Mutex::new(handover_tx),
            retired: Mutex::new(retire_rx),
            closed: AtomicBool::new(false),
            window,
        }
    }

    /// Attaches a subscriber. Never waits for the acquisition thread.
    pub(crate) fn attach(&self, spec: &SubscriberSpec) -> Result<Receiver<IqBlock>, AttachError> {
        if self.closed.load(Ordering::Acquire) {
            return Err(AttachError::Closed);
        }
        let policy = match spec.policy {
            OverflowPolicy::Reject => OverflowPolicy::DropNewest,
            other => other,
        };
        if spec.capacity == 0 {
            return Err(AttachError::InvalidCapacity);
        }
        let mut control = lock(&self.control);
        self.collect();
        control.retain(|entry| !entry.monitor.is_closed());
        if control.len() >= self.limit {
            return Err(AttachError::Limit(self.limit));
        }
        let (sender, receiver) = bounded(spec.capacity, policy).map_err(|e| match e {
            QueueError::InvalidCapacity => AttachError::InvalidCapacity,
        })?;
        let gate = Gate::new();
        control.push(Entry {
            name: Arc::from(spec.name.as_str()),
            class: spec.class,
            monitor: sender.monitor(),
            gate: Arc::clone(&gate),
            window: OverloadWindow::new(self.window),
        });
        let output = Output {
            sender,
            gate,
            class: spec.class,
            seen: 0,
        };
        let mut outputs = lock(&self.outputs);
        if let Some(outputs) = outputs.as_mut() {
            outputs.adopt();
            outputs.add(output);
        } else if let Pushed::Rejected(_) = lock(&self.handover).push(output) {
            control.pop();
            return Err(AttachError::Limit(self.limit));
        }
        if self.closed.load(Ordering::Acquire) {
            // Released meanwhile: the subscriber sees `Closed` once drained.
            receiver.close();
        }
        Ok(receiver)
    }

    /// Drops the producer ends the acquisition thread retired.
    pub(crate) fn collect(&self) {
        let mut retired = lock(&self.retired);
        while retired.try_pop().is_ok() {}
    }

    /// The attached subscribers.
    pub(crate) fn subscribers(&self) -> Vec<SubscriberStatus> {
        let mut control = lock(&self.control);
        self.collect();
        control.retain(|entry| !entry.monitor.is_closed());
        control
            .iter()
            .map(|entry| {
                let overloaded = entry.window.dropping() && entry.class.is_lossless();
                SubscriberStatus {
                    name: entry.name.to_string(),
                    class: entry.class,
                    queue: entry.monitor.stats(),
                    skipped: entry.gate.skipped.load(Ordering::Relaxed),
                    stride: entry.gate.stride.load(Ordering::Relaxed).max(1),
                    load_percent: entry.window.load(),
                    state: if overloaded {
                        StandardState::Warning(StateReason::new(
                            CONSUMER_OVERLOADED_CODE,
                            "The consumer cannot keep up: blocks of received data are dropped.",
                        ))
                    } else {
                        StandardState::Running
                    },
                }
            })
            .collect()
    }

    /// The worker's periodic assessment (off the acquisition thread): feeds each subscriber's
    /// overload window with its queue counters at `now`, sets each gate's stride from `level`
    /// (`None`: no degradation state bound, every stride 1) and returns the load of the
    /// processing subscribers.
    pub(crate) fn assess(&self, now: Duration, level: Option<DegradationLevel>) -> Assessment {
        let mut control = lock(&self.control);
        self.collect();
        control.retain(|entry| !entry.monitor.is_closed());
        let mut assessment = Assessment::default();
        for entry in control.iter_mut() {
            entry.window.observe(now, &entry.monitor.stats());
            let stride = level.map_or(1, |level| {
                entry.class.stride(level.treatment(entry.class.priority()))
            });
            entry.gate.stride.store(stride, Ordering::Relaxed);
            if entry.class.counts_toward_load() {
                assessment.processing_load = assessment.processing_load.max(entry.window.load());
            }
            if entry.class.is_lossless() && entry.window.dropping() {
                assessment.lossless_dropping = true;
            }
        }
        assessment
    }

    /// The outputs, for the acquisition thread that starts; `None` when the device was released
    /// or another thread holds them.
    pub(crate) fn take_outputs(&self) -> Option<Outputs> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        let mut outputs = lock(&self.outputs).take()?;
        outputs.adopt();
        Some(outputs)
    }

    /// Gives the outputs back when the acquisition thread ends; the subscribers stay attached
    /// for the next stream. After [`Hub::close`] they are dropped instead.
    pub(crate) fn return_outputs(&self, outputs: Outputs) {
        let mut slot = lock(&self.outputs);
        if self.closed.load(Ordering::Acquire) {
            drop(outputs);
        } else {
            *slot = Some(outputs);
        }
    }

    /// The device is released: every subscriber's queue closes (each drains what it holds, then
    /// sees `Closed`) and no new one is accepted.
    pub(crate) fn close(&self) {
        let mut control = lock(&self.control);
        self.closed.store(true, Ordering::Release);
        let outputs = lock(&self.outputs).take();
        if let Some(mut outputs) = outputs {
            outputs.adopt();
            for output in &outputs.senders {
                output.sender.close();
            }
        }
        // Hand-overs still queued are dropped with the outputs' receiver: their subscribers see
        // `Closed`.
        lock(&self.handover).close();
        self.collect();
        control.clear();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use swr_core::{BlockPool, Cs16};

    use super::*;

    fn block(pool: &BlockPool<Cs16>) -> IqBlock {
        let mut block = pool.try_acquire().unwrap_or_else(|_| unreachable!());
        block.write().set_len(4).unwrap_or_else(|_| unreachable!());
        IqBlock::from(block.freeze())
    }

    fn spec(name: &str, capacity: usize) -> SubscriberSpec {
        SubscriberSpec::new(name, ConsumerClass::Processing, capacity)
    }

    fn hub(limit: usize) -> Hub {
        Hub::new(limit, Duration::from_secs(5))
    }

    #[test]
    fn subscribers_attach_while_idle_and_while_running() {
        let hub = hub(4);
        let pool = BlockPool::<Cs16>::new(16, 4).unwrap_or_else(|_| unreachable!());
        let mut early = hub
            .attach(&spec("early", 4))
            .unwrap_or_else(|_| unreachable!());
        let mut outputs = hub.take_outputs().unwrap_or_else(|| unreachable!());
        assert_eq!(outputs.len(), 1);
        let mut late = hub
            .attach(&spec("late", 4))
            .unwrap_or_else(|_| unreachable!());
        assert_eq!(outputs.publish(&block(&pool)).queued, 1);
        outputs.adopt();
        assert_eq!(outputs.publish(&block(&pool)).queued, 2);
        assert!(early.try_pop().is_ok());
        assert!(early.try_pop().is_ok());
        assert!(late.try_pop().is_ok());
        assert!(late.try_pop().is_err());
        hub.return_outputs(outputs);
        let names: Vec<_> = hub.subscribers().into_iter().map(|s| s.name).collect();
        assert_eq!(names, ["early", "late"]);
    }

    #[test]
    fn a_detached_subscriber_is_removed_and_its_blocks_return_to_the_pool() {
        let hub = hub(2);
        let pool = BlockPool::<Cs16>::new(8, 4).unwrap_or_else(|_| unreachable!());
        let kept = hub
            .attach(&spec("kept", 8))
            .unwrap_or_else(|_| unreachable!());
        let gone = hub
            .attach(&spec("gone", 8))
            .unwrap_or_else(|_| unreachable!());
        let mut outputs = hub.take_outputs().unwrap_or_else(|| unreachable!());
        outputs.publish(&block(&pool));
        outputs.publish(&block(&pool));
        assert_eq!(pool.available(), 6);
        drop(gone);
        assert_eq!(outputs.publish(&block(&pool)).queued, 1);
        assert_eq!(outputs.len(), 1);
        assert_eq!(hub.subscribers().len(), 1);
        // A slot is free again for a new subscriber.
        assert!(hub.attach(&spec("new", 1)).is_ok());
        drop(kept);
        hub.return_outputs(outputs);
        assert_eq!(pool.available(), 8);
    }

    #[test]
    fn the_limit_and_the_capacity_are_checked() {
        let hub = hub(1);
        let first = hub.attach(&spec("a", 1)).unwrap_or_else(|_| unreachable!());
        assert_eq!(hub.attach(&spec("b", 1)).err(), Some(AttachError::Limit(1)));
        drop(first);
        assert_eq!(
            hub.attach(&spec("c", 0)).err(),
            Some(AttachError::InvalidCapacity)
        );
        assert!(hub.attach(&spec("d", 1)).is_ok());
    }

    #[test]
    fn closing_ends_every_subscriber_and_refuses_new_ones() {
        let hub = hub(2);
        let pool = BlockPool::<Cs16>::new(4, 4).unwrap_or_else(|_| unreachable!());
        let mut rx = hub.attach(&spec("a", 2)).unwrap_or_else(|_| unreachable!());
        let mut outputs = hub.take_outputs().unwrap_or_else(|| unreachable!());
        outputs.publish(&block(&pool));
        hub.close();
        hub.return_outputs(outputs);
        assert!(rx.pop_timeout(Duration::from_millis(1)).is_ok());
        assert!(matches!(
            rx.pop_timeout(Duration::from_millis(1)),
            Err(swr_core::PopTimeoutError::Closed)
        ));
        assert_eq!(hub.attach(&spec("b", 1)).err(), Some(AttachError::Closed));
        assert!(hub.take_outputs().is_none());
    }
}

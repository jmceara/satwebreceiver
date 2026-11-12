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
//!
//! Lock order on the control side: `control`, then `outputs`, then `handover`/`retired`. The
//! acquisition thread takes `outputs` only when it starts and ends, never per block.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use swr_core::{
    IqBlock, OverflowPolicy, Pushed, QueueError, QueueMonitor, Receiver, Sender, bounded,
};

use super::{SubscriberSpec, SubscriberStatus};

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

#[derive(Debug)]
struct Entry {
    name: Arc<str>,
    monitor: QueueMonitor<IqBlock>,
}

/// What the acquisition thread holds while it runs.
#[derive(Debug)]
pub(crate) struct Outputs {
    senders: Vec<Sender<IqBlock>>,
    handover: Receiver<Sender<IqBlock>>,
    retire: Sender<Sender<IqBlock>>,
}

/// Counts of one publication.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Published {
    /// Subscribers that queued the block.
    pub(crate) queued: usize,
    /// Subscribers that lost a block (this one or their oldest).
    pub(crate) lost: usize,
}

impl Outputs {
    /// Takes the outputs handed over since the last call. No allocation: the vector has the
    /// limit as capacity and the control side never hands over more than the limit.
    pub(crate) fn adopt(&mut self) {
        while let Ok(received) = self.handover.try_pop() {
            self.add(received.item);
        }
    }

    fn add(&mut self, sender: Sender<IqBlock>) {
        if self.senders.len() == self.senders.capacity() {
            self.remove_closed();
        }
        if self.senders.len() < self.senders.capacity() {
            self.senders.push(sender);
        } else {
            // Unreachable while the control side keeps the limit; refused rather than grown.
            self.retire_one(sender);
        }
    }

    fn remove_closed(&mut self) {
        let mut index = 0;
        while index < self.senders.len() {
            if self.senders[index].is_closed() {
                let sender = self.senders.swap_remove(index);
                self.retire_one(sender);
            } else {
                index += 1;
            }
        }
    }

    fn retire_one(&mut self, sender: Sender<IqBlock>) {
        // The retire queue has the limit as capacity; if the control side has not collected it,
        // the end is dropped here (the queue's memory is kept alive by its monitor anyway).
        if let Pushed::Rejected(sender) = self.retire.push(sender) {
            drop(sender);
        }
    }

    /// Offers the block to every subscriber; never blocks. A closed output is removed.
    pub(crate) fn publish(&mut self, block: &IqBlock) -> Published {
        let mut outcome = Published::default();
        let mut index = 0;
        while index < self.senders.len() {
            match self.senders[index].push(block.clone()) {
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
    handover: Mutex<Sender<Sender<IqBlock>>>,
    retired: Mutex<Receiver<Sender<IqBlock>>>,
    closed: AtomicBool,
}

impl Hub {
    pub(crate) fn new(limit: usize) -> Self {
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
        control.push(Entry {
            name: Arc::from(spec.name.as_str()),
            monitor: sender.monitor(),
        });
        let mut outputs = lock(&self.outputs);
        if let Some(outputs) = outputs.as_mut() {
            outputs.adopt();
            outputs.add(sender);
        } else if let Pushed::Rejected(_) = lock(&self.handover).push(sender) {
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
            .map(|entry| SubscriberStatus {
                name: entry.name.to_string(),
                queue: entry.monitor.stats(),
            })
            .collect()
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
            for sender in &outputs.senders {
                sender.close();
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
        SubscriberSpec::new(name, capacity, OverflowPolicy::DropNewest)
    }

    #[test]
    fn subscribers_attach_while_idle_and_while_running() {
        let hub = Hub::new(4);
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
        let hub = Hub::new(2);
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
        let hub = Hub::new(1);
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
        let hub = Hub::new(2);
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

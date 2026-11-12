// SPDX-License-Identifier: GPL-3.0-or-later

//! Fan-out: one producer, several bounded queues, each with its own capacity and policy. A slow
//! consumer only loses its own items; the others and the producer are not affected.

use std::sync::Arc;

use super::{OverflowPolicy, Pushed, QueueError, QueueStats, Receiver, Shared};

/// Builds a fan-out with one output per `(capacity, policy)`, in order.
///
/// The set of outputs is fixed at construction (no allocation while pushing); an output whose
/// receiver is dropped is closed and skipped from then on.
///
/// # Errors
///
/// `InvalidCapacity` when `outputs` is empty or a capacity is 0.
pub fn fan_out<T: Clone>(
    outputs: &[(usize, OverflowPolicy)],
) -> Result<(FanOutSender<T>, Vec<Receiver<T>>), QueueError> {
    if outputs.is_empty() {
        return Err(QueueError::InvalidCapacity);
    }
    let shared = outputs
        .iter()
        .map(|&(capacity, policy)| Shared::new(capacity, policy).map(Arc::new))
        .collect::<Result<Vec<_>, _>>()?;
    let receivers = shared
        .iter()
        .map(|s| Receiver {
            shared: Arc::clone(s),
            expected: 0,
        })
        .collect();
    Ok((
        FanOutSender {
            outputs: shared,
            next: 0,
        },
        receivers,
    ))
}

/// Outcome of a fan-out push, counted over the outputs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FanOutPushed {
    /// Outputs that queued the item.
    pub queued: usize,
    /// Outputs that lost an item (the new one or their oldest) or rejected it.
    pub lost: usize,
    /// Outputs that are closed.
    pub closed: usize,
}

/// Producer end of a fan-out. Dropping it closes every output.
pub struct FanOutSender<T> {
    outputs: Vec<Arc<Shared<T>>>,
    next: u64,
}

impl<T: Clone> FanOutSender<T> {
    /// Offers a clone of the item to every open output; never blocks. A rejected clone is dropped
    /// (counted as rejected by its output): the producer keeps the original only through the
    /// clones it handed out.
    pub fn push(&mut self, item: &T) -> FanOutPushed {
        let mut outcome = FanOutPushed::default();
        for output in &self.outputs {
            match output.push(self.next, item.clone()) {
                Pushed::Accepted => outcome.queued += 1,
                Pushed::DroppedOldest => {
                    outcome.queued += 1;
                    outcome.lost += 1;
                }
                Pushed::DroppedNewest | Pushed::Rejected(_) => outcome.lost += 1,
                Pushed::Closed(_) => outcome.closed += 1,
            }
        }
        self.next += 1;
        outcome
    }
}

impl<T> FanOutSender<T> {
    /// Closes every output (shutdown signal); consumers drain, then see `Closed`.
    pub fn close(&self) {
        for output in &self.outputs {
            output.close();
        }
    }

    /// Number of outputs.
    #[must_use]
    pub fn outputs(&self) -> usize {
        self.outputs.len()
    }

    /// Counters of output `index` (`None` beyond the outputs).
    #[must_use]
    pub fn stats(&self, index: usize) -> Option<QueueStats> {
        self.outputs.get(index).map(|o| o.stats())
    }

    /// Whether every output is closed.
    #[must_use]
    pub fn all_closed(&self) -> bool {
        self.outputs.iter().all(|o| o.ring.is_closed())
    }
}

impl<T> Drop for FanOutSender<T> {
    fn drop(&mut self) {
        self.close();
    }
}

impl<T> std::fmt::Debug for FanOutSender<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FanOutSender")
            .field("outputs", &self.outputs.len())
            .field("next", &self.next)
            .finish()
    }
}

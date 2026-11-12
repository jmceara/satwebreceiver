// SPDX-License-Identifier: GPL-3.0-or-later

//! A link between two execution units (task 070): the bounded queue of task 058 carrying units
//! downstream, whose producer waits for room instead of losing (backpressure), and a return queue
//! carrying consumed units back upstream to be reused as spares, so that steady state allocates
//! nothing.

use std::time::{Duration, Instant};

use swr_core::{
    OverflowPolicy, PopTimeoutError, Pushed, QueueMonitor, Receiver, Room, Sender, Unit, UnitKind,
    bounded,
};
use swr_plugin::Output;

/// Longest single wait of a unit on a link or on the source before it checks the stop flags
/// again. Waits are parked threads woken by the other end; this only bounds how late a stop
/// request is seen by an idle or held unit.
pub(crate) const WAIT_SLICE: Duration = Duration::from_millis(20);

/// Producer end of a link.
pub(crate) struct LinkTx {
    units: Sender<Unit>,
    returned: Receiver<Unit>,
}

/// Consumer end of a link.
pub(crate) struct LinkRx {
    units: Receiver<Unit>,
    returns: Sender<Unit>,
}

/// What a send gave.
pub(crate) enum Sent {
    /// The unit is in the link.
    Delivered,
    /// The consumer is gone; the unit is handed back.
    Closed(Unit),
    /// The wait was abandoned (stop requested); the unit is handed back.
    Aborted(Unit),
}

/// A link of `capacity` units (at least 1).
pub(crate) fn link(capacity: usize) -> (LinkTx, LinkRx) {
    let capacity = capacity.max(1);
    // `Reject` is never applied: the single producer pushes only after `wait_room` saw room.
    let (units_tx, units_rx) = bounded(capacity, OverflowPolicy::Reject)
        .unwrap_or_else(|_| unreachable!("capacity above 0"));
    // Units in flight: those in the link, the one the consumer processes and the one the
    // producer holds. A return beyond that is dropped (it cannot happen in steady state).
    let (returns_tx, returns_rx) = bounded(capacity + 2, OverflowPolicy::DropNewest)
        .unwrap_or_else(|_| unreachable!("capacity above 0"));
    (
        LinkTx {
            units: units_tx,
            returned: returns_rx,
        },
        LinkRx {
            units: units_rx,
            returns: returns_tx,
        },
    )
}

impl LinkTx {
    /// Sends `unit`, waiting for room while the link is full (the consumer's pops wake this
    /// thread). `abort` is checked each time a wait slice ends. With `timed`, a send that found
    /// the link full adds the time it waited to `held` (metrics, task 073): one clock reading
    /// when there is room, two around a wait.
    pub(crate) fn send(
        &mut self,
        unit: Unit,
        timed: Option<&mut Duration>,
        abort: impl Fn() -> bool,
    ) -> Sent {
        let Some(held) = timed else {
            return self.send_waiting(unit, abort);
        };
        if self.units.wait_room(Duration::ZERO) == Room::Available {
            return self.send_waiting(unit, abort);
        }
        let begun = Instant::now();
        let sent = self.send_waiting(unit, abort);
        *held += begun.elapsed();
        sent
    }

    fn send_waiting(&mut self, unit: Unit, abort: impl Fn() -> bool) -> Sent {
        let mut unit = unit;
        loop {
            match self.units.wait_room(WAIT_SLICE) {
                Room::Available => match self.units.push(unit) {
                    Pushed::Accepted | Pushed::DroppedOldest | Pushed::DroppedNewest => {
                        return Sent::Delivered;
                    }
                    // Not reachable with one producer; counted by the queue if it ever happens.
                    Pushed::Rejected(back) => unit = back,
                    Pushed::Closed(back) => return Sent::Closed(back),
                },
                Room::Timeout => {
                    if abort() {
                        return Sent::Aborted(unit);
                    }
                }
                Room::Closed => return Sent::Closed(unit),
            }
        }
    }

    /// Puts the units the consumer gave back into `output` as spares.
    pub(crate) fn reclaim(&mut self, output: &mut Output) {
        while let Ok(received) = self.returned.try_pop() {
            output.recycle(received.item);
        }
    }

    /// Counters of the link.
    pub(crate) fn monitor(&self) -> QueueMonitor<Unit> {
        self.units.monitor()
    }
}

impl LinkRx {
    /// The next unit, waiting up to one slice.
    pub(crate) fn recv(&mut self) -> Result<Unit, PopTimeoutError> {
        self.units
            .pop_timeout(WAIT_SLICE)
            .map(|received| received.item)
    }

    /// Gives a consumed unit back to the producer for reuse (IQ blocks return to their pool).
    pub(crate) fn give_back(&mut self, unit: Unit) {
        if unit.kind() != UnitKind::Iq {
            let _ = self.returns.push(unit);
        }
    }

    /// Closes the link and drops what it holds; returns how many units that was.
    pub(crate) fn discard(&mut self) -> u64 {
        self.units.close();
        let mut count = 0;
        while self.units.try_pop().is_ok() {
            count += 1;
        }
        count
    }
}

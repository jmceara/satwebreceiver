// SPDX-License-Identifier: GPL-3.0-or-later

//! The sources of the event stream (task 365): the buses the internal channels are fed from, read
//! once whatever the number of clients, and turned into the events of the contract.
//!
//! The index and the recorders publish to their buses as before; this task is one more
//! subscriber with a bounded queue, so nothing here can slow reception down. A queue that
//! overflowed is told to the clients as a gap.

use std::collections::{HashSet, VecDeque};
use std::future::pending;

use swr_alert::{AlertEvent, RecordKind};
use swr_core::{Delivery, ShutdownSignal, Subscription};
use swr_image::IndexEvent;
use swr_storage::index::{self, ReceptionStatus};
use swr_storage::receptions::ReceptionEvent;

use super::stream::{EventStream, EventType};
use crate::system::ApiContext;

/// Sources of an alert the stream never tells of (ADR-041 decision 2).
const SECURITY_SOURCE: &str = "security.";
/// Events each source may have waiting.
const QUEUE: usize = 256;
/// Products remembered as still being received.
const REMEMBERED: usize = 512;

/// The products seen while still being received, to tell when one is completed.
#[derive(Default)]
struct InProgress {
    ids: HashSet<String>,
    order: VecDeque<String>,
}

impl InProgress {
    fn insert(&mut self, id: &str) {
        if self.ids.insert(id.to_owned()) {
            self.order.push_back(id.to_owned());
            if self.order.len() > REMEMBERED
                && let Some(oldest) = self.order.pop_front()
            {
                self.ids.remove(&oldest);
            }
        }
    }

    fn take(&mut self, id: &str) -> bool {
        let known = self.ids.remove(id);
        if known {
            self.order.retain(|kept| kept != id);
        }
        known
    }
}

/// Receives one event of a source that may not exist.
async fn next<T>(subscription: Option<&Subscription<T>>) -> Option<Delivery<T>> {
    match subscription {
        Some(subscription) => subscription.recv().await,
        None => pending().await,
    }
}

/// Feeds the stream of `context` until `shutdown` triggers; also the signal that ends the open
/// streams. Spawned by the server beside the publishers of the channels.
pub async fn publish(context: ApiContext, shutdown: ShutdownSignal) {
    let stream = context.event_stream().clone();
    stream.attach_shutdown(shutdown.clone());
    let images = context.images().cloned();
    let products = images
        .as_ref()
        .map(|services| services.index.events().subscribe(QUEUE));
    let receptions = context
        .receptions()
        .map(|services| services.events.subscribe(QUEUE));
    let alerts = context
        .alerts()
        .map(|services| services.events.subscribe(QUEUE));
    let mut progress = InProgress::default();
    loop {
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            delivery = next(products.as_ref()) => {
                let Some(delivery) = delivery else { return };
                lost(&stream, delivery.dropped);
                if let (Some(services), Some(id)) = (&images, product_id(&delivery.event)) {
                    let status = index::get(&services.database, id)
                        .await
                        .ok()
                        .flatten()
                        .map(|row| row.entry.status);
                    product(&stream, &mut progress, &delivery.event, id, status);
                }
            }
            delivery = next(receptions.as_ref()) => {
                let Some(delivery) = delivery else { return };
                lost(&stream, delivery.dropped);
                match &delivery.event {
                    ReceptionEvent::Opened { id } => stream.record(EventType::ReceptionStarted, id),
                    ReceptionEvent::Closed { id } => stream.record(EventType::ReceptionEnded, id),
                    ReceptionEvent::Checkpointed { .. } => {}
                }
            }
            delivery = next(alerts.as_ref()) => {
                let Some(delivery) = delivery else { return };
                lost(&stream, delivery.dropped);
                alert(&stream, &delivery.event);
            }
        }
    }
}

fn lost(stream: &EventStream, dropped: u64) {
    if dropped > 0 {
        stream.record_loss();
    }
}

/// The product an index event is about, for the two events the stream tells of.
fn product_id(event: &IndexEvent) -> Option<&str> {
    match event {
        IndexEvent::Indexed { id } | IndexEvent::Updated { id } => Some(id),
        _ => None,
    }
}

/// `product.stored` when a product enters the index; `product.completed` when one that was still
/// being received (seen so at that moment) has a final status.
fn product(
    stream: &EventStream,
    progress: &mut InProgress,
    event: &IndexEvent,
    id: &str,
    status: Option<ReceptionStatus>,
) {
    let receiving = status == Some(ReceptionStatus::InProgress);
    match event {
        IndexEvent::Indexed { .. } => {
            if receiving {
                progress.insert(id);
            }
            stream.record(EventType::ProductStored, id);
        }
        IndexEvent::Updated { .. } if !receiving && status.is_some() && progress.take(id) => {
            stream.record(EventType::ProductCompleted, id);
        }
        _ => {}
    }
}

/// `alert.raised` and `alert.ended` (resolved or withdrawn; the resource says which). A repeat is
/// not an event, and an alert of a `security.*` source is never one.
fn alert(stream: &EventStream, event: &AlertEvent) {
    if event.record.source.name().starts_with(SECURITY_SOURCE) {
        return;
    }
    match event.record.kind {
        RecordKind::Raised => stream.record(EventType::AlertRaised, &event.id),
        RecordKind::Resolved | RecordKind::Withdrawn => {
            stream.record(EventType::AlertEnded, &event.id);
        }
        RecordKind::Repeated => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::external::stream::{Step, StreamLimits};

    fn stream() -> EventStream {
        EventStream::seeded(StreamLimits::default(), 1)
    }

    fn kinds(stream: &EventStream) -> Vec<(&'static str, String)> {
        match stream.after(0, 100) {
            Step::Events(events) => events
                .iter()
                .map(|e| (e.kind.name(), e.object.clone()))
                .collect(),
            _ => Vec::new(),
        }
    }

    fn indexed(id: &str) -> IndexEvent {
        IndexEvent::Indexed { id: id.to_owned() }
    }

    fn updated(id: &str) -> IndexEvent {
        IndexEvent::Updated { id: id.to_owned() }
    }

    #[test]
    fn a_product_is_stored_when_indexed_and_completed_when_its_reception_ends() {
        let s = stream();
        let mut progress = InProgress::default();
        let receiving = Some(ReceptionStatus::InProgress);
        let done = Some(ReceptionStatus::Complete);
        product(&s, &mut progress, &indexed("a"), "a", receiving);
        product(&s, &mut progress, &indexed("b"), "b", done);
        // A change of a row that was not being received is not a completion.
        product(&s, &mut progress, &updated("b"), "b", done);
        // Still being received after an update: not yet.
        product(&s, &mut progress, &updated("a"), "a", receiving);
        product(&s, &mut progress, &updated("a"), "a", done);
        // Once.
        product(&s, &mut progress, &updated("a"), "a", done);
        // A row that cannot be read tells nothing.
        product(&s, &mut progress, &indexed("c"), "c", receiving);
        product(&s, &mut progress, &updated("c"), "c", None);
        assert_eq!(
            kinds(&s),
            [
                ("product.stored", "a".to_owned()),
                ("product.stored", "b".to_owned()),
                ("product.completed", "a".to_owned()),
                ("product.stored", "c".to_owned()),
            ]
        );
    }

    #[test]
    fn what_is_remembered_as_in_progress_is_bounded() {
        let mut progress = InProgress::default();
        for n in 0..(REMEMBERED + 10) {
            progress.insert(&format!("p{n}"));
        }
        assert_eq!(progress.ids.len(), REMEMBERED);
        assert!(!progress.take("p0"));
        assert!(progress.take(&format!("p{}", REMEMBERED + 9)));
        assert_eq!(progress.ids.len(), progress.order.len());
    }

    #[test]
    fn a_loss_of_the_source_is_a_gap_of_the_stream() {
        let s = Arc::new(stream());
        lost(&s, 0);
        assert!(kinds(&s).is_empty());
        lost(&s, 3);
        assert_eq!(kinds(&s), [("stream.gap", String::new())]);
    }
}

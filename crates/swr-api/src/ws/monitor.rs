// SPDX-License-Identifier: GPL-3.0-or-later

//! The `monitor.snapshot` channel: the snapshot of every measurement, published after the
//! monitor takes samples.
//!
//! The monitor wakes the publisher after each sample; several samples that arrive within the
//! minimum gap (`interfaceUpdateIntervalMs` of the profile, 250 ms or more) become one message,
//! so the rate is limited and never grows with the number of sources. The channel is state-like
//! (`Latest`): a slow client gets the newest snapshot, never a queue of old ones.

use std::time::{Instant, SystemTime};

use swr_core::{ChannelEvent, ShutdownSignal};

use crate::monitor::SnapshotBody;
use crate::system::ApiContext;
use crate::ws::channels::MONITOR_CHANNEL;

/// Publishes `monitor.snapshot` until `shutdown` triggers.
pub(crate) async fn publish_monitor(context: ApiContext, shutdown: ShutdownSignal) {
    let min_gap = context.interface_update_interval();
    loop {
        publish(&context);
        let published = Instant::now();
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = context.monitor().changed() => {}
        }
        let wait = min_gap.saturating_sub(published.elapsed());
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = tokio::time::sleep(wait) => {}
        }
    }
}

fn publish(context: &ApiContext) {
    let body = SnapshotBody::from(context.monitor().snapshot());
    // Serializing plain data does not fail; if it ever did, the update is skipped.
    if let Ok(data) = serde_json::to_string(&body) {
        context
            .event_bus()
            .publish(ChannelEvent::new(MONITOR_CHANNEL, SystemTime::now(), data));
    }
}

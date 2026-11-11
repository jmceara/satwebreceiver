// SPDX-License-Identifier: GPL-3.0-or-later

//! The first channel, `system.status`: the state of the system and the uptime, from the same
//! source as `GET /api/v1/system/info`.
//!
//! Published on every change of the state (at most [`MIN_GAP`] apart) and, when nothing changes,
//! every `status_interval` (5 s by default) because the uptime moves. The publisher only calls
//! the event bus.

use std::time::{Duration, Instant, SystemTime};

use swr_core::{ChannelEvent, ShutdownSignal};

use crate::system::ApiContext;
use crate::ws::channels::SYSTEM_STATUS_CHANNEL;

/// Shortest time between two publications after a change of state.
const MIN_GAP: Duration = Duration::from_millis(250);

/// Publishes `system.status` until `shutdown` triggers.
pub(crate) async fn publish_system_status(context: ApiContext, shutdown: ShutdownSignal) {
    let interval = context.hub().limits().status_interval;
    loop {
        publish(&context);
        let published = Instant::now();
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = context.status().changed() => {
                let wait = MIN_GAP.saturating_sub(published.elapsed());
                tokio::select! {
                    biased;
                    () = shutdown.wait() => return,
                    () = tokio::time::sleep(wait) => {}
                }
            }
            () = tokio::time::sleep(interval) => {}
        }
    }
}

fn publish(context: &ApiContext) {
    // Serializing plain data does not fail; if it ever did, the update is skipped.
    if let Ok(data) = serde_json::to_string(&context.system_status_data()) {
        context.event_bus().publish(ChannelEvent::new(
            SYSTEM_STATUS_CHANNEL,
            SystemTime::now(),
            data,
        ));
    }
}

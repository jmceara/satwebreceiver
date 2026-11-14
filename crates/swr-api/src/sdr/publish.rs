// SPDX-License-Identifier: GPL-3.0-or-later

//! The `sdr.devices` channel: the device list after each change, so the screen follows plugged and
//! removed devices, owners and states without polling.
//!
//! The channel is state-like (`Latest`): a client that subscribes gets the current list at once,
//! and a slow one gets the newest list, never a queue. Each message is the whole list, which is
//! authoritative, plus `detected` and `removed`: the identifiers that entered and left the list
//! since the previous message (a client that missed a message still has the right list). The
//! periodic discovery cadence is the one of the device manager (`sdr.scanIntervalSeconds`); the
//! publisher only follows its events.

use std::time::{Instant, SystemTime};

use serde::Serialize;
use swr_core::{ChannelEvent, ShutdownSignal};
use swr_device::DeviceEvent;

use crate::sdr::SdrServices;
use crate::sdr::body::ListBody;
use crate::system::ApiContext;
use crate::ws::SDR_DEVICES_CHANNEL;

/// Name of the event in the data of the channel.
const EVENT: &str = "devicesChanged";

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChangedBody {
    event: &'static str,
    detected: Vec<String>,
    removed: Vec<String>,
    #[serde(flatten)]
    list: ListBody,
}

/// What entered and left the list since the last message.
#[derive(Debug, Default)]
struct Pending {
    detected: Vec<String>,
    removed: Vec<String>,
}

impl Pending {
    fn note(&mut self, event: &DeviceEvent) {
        let id = event.id().as_str().to_owned();
        match event {
            DeviceEvent::Added(_) => {
                self.removed.retain(|known| *known != id);
                if !self.detected.contains(&id) {
                    self.detected.push(id);
                }
            }
            DeviceEvent::Removed(_) => {
                self.detected.retain(|known| *known != id);
                if !self.removed.contains(&id) {
                    self.removed.push(id);
                }
            }
            DeviceEvent::Changed { .. } => {}
        }
    }
}

/// Publishes `sdr.devices` until `shutdown` triggers: first the list as it is, then after each
/// change of the list, of the state of a device and of the pipeline that owns one. Several changes
/// within the interface update interval become one message.
pub(crate) async fn publish(context: ApiContext, shutdown: ShutdownSignal) {
    let Some(services) = context.sdr().cloned() else {
        return;
    };
    let connections = services.connections().clone();
    let devices = connections.devices().events().subscribe(64);
    let states = connections.events().subscribe(64);
    let pipeline_events = context
        .pipelines()
        .map(|p| (p.changes().subscribe(16), p.transitions().subscribe(64)));
    let min_gap = context.interface_update_interval();
    let mut pending = Pending::default();
    loop {
        publish_once(&context, &services, &mut pending);
        let published = Instant::now();
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            delivery = devices.recv() => match delivery {
                Some(delivery) => pending.note(&delivery.event),
                None => return,
            },
            delivery = states.recv() => if delivery.is_none() { return },
            () = pipelines_changed(pipeline_events.as_ref()) => {}
        }
        let wait = min_gap.saturating_sub(published.elapsed());
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = tokio::time::sleep(wait) => {}
        }
        // What arrived during the pause belongs to the same message.
        while let Some(delivery) = devices.try_recv() {
            pending.note(&delivery.event);
        }
        while states.try_recv().is_some() {}
    }
}

/// Completes when an instance changes or a pipeline changes state; never when there are none.
async fn pipelines_changed(
    events: Option<&(
        swr_core::Subscription<swr_pipeline::InstanceChange>,
        swr_core::Subscription<swr_pipeline::Transition>,
    )>,
) {
    match events {
        Some((changes, transitions)) => {
            tokio::select! {
                _ = changes.recv() => {}
                _ = transitions.recv() => {}
            }
        }
        None => std::future::pending::<()>().await,
    }
}

fn publish_once(context: &ApiContext, services: &SdrServices, pending: &mut Pending) {
    let body = ChangedBody {
        event: EVENT,
        detected: std::mem::take(&mut pending.detected),
        removed: std::mem::take(&mut pending.removed),
        list: crate::sdr::current_list(context, services),
    };
    if let Ok(data) = serde_json::to_string(&body) {
        context.event_bus().publish(ChannelEvent::new(
            SDR_DEVICES_CHANNEL,
            SystemTime::now(),
            data,
        ));
    }
}

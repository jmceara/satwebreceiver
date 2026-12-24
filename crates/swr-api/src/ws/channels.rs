// SPDX-License-Identifier: GPL-3.0-or-later

//! The channels clients can subscribe to: their names and their drop policy. Channel names are a
//! stable contract (`docs/architecture/api-conventions.md#channels`).

use std::sync::Arc;

use swr_auth::Permission;

/// Name of the first channel: system state and uptime.
pub const SYSTEM_STATUS_CHANNEL: &str = "system.status";
/// Name of the monitoring channel: the snapshot of every measurement.
pub const MONITOR_CHANNEL: &str = "monitor.snapshot";
/// Name of the pipeline channel: the state of every pipeline instance (task 074).
pub const PIPELINES_CHANNEL: &str = "pipelines.state";
/// Name of the SDR device channel: the device list after each change (task 204).
pub const SDR_DEVICES_CHANNEL: &str = "sdr.devices";
/// Name of the SDR status channel: the status of every owned device, at a bounded rate (task 159).
pub const SDR_STATUS_CHANNEL: &str = "sdr.status";
/// Name of the spectrum channel: binary spectrum frames of one device (task 048). A binary
/// channel with parameters; it is fed by the spectrum service, not by the event bus.
pub const SPECTRUM_CHANNEL: &str = "spectrum.frames";
/// Name of the constellation channel: the demodulated symbols of the running pipeline (task 228),
/// published only while a client is subscribed.
pub const CONSTELLATION_CHANNEL: &str = "pipelines.constellation";

/// Name of the signal chain channel: the per-stage counters of every pipeline instance (task 413),
/// published only while a client is subscribed.
pub const CHAIN_CHANNEL: &str = "pipelines.chain";

/// Name of the product channel: a product was indexed, updated or removed, or a re-indexing
/// ended (task 088). A stream of small notices, lossy and bounded per client.
pub const PRODUCTS_CHANNEL: &str = "products.indexed";

/// Name of the reception history channel: a reception opened, was checkpointed or closed (task
/// 170). A stream of small notices, lossy and bounded per client.
pub const RECEPTIONS_CHANNEL: &str = "receptions.history";

/// Name of the animation export channel: the progress of the export jobs (task 222). A stream of
/// small notices, lossy and bounded per client.
pub const ANIMATION_EXPORT_CHANNEL: &str = "animation.export";

/// Name of the log channel: the entries as they are recorded, filtered for each client (task 156).
/// A stream of batches, lossy and bounded per client.
pub const LOGS_CHANNEL: &str = "logs.entries";

/// Name of the alert channel: each record of the alert evaluation (raised, repeated, resolved,
/// withdrawn) as it is made (task 315). A stream of small notices, lossy and bounded per client.
pub const ALERTS_CHANNEL: &str = "alerts.events";

/// Longest channel name, in characters.
const MAX_CHANNEL_CHARS: usize = 64;
/// Longest segment of a channel name, in characters.
const MAX_SEGMENT_CHARS: usize = 32;
/// Most segments of a channel name.
const MAX_SEGMENTS: usize = 5;

/// Whether `name` is a well-formed channel name: `<area>.<subject>[.<more>]`, two to five
/// dot-separated segments of lowercase letters, digits, `-` and `_`.
#[must_use]
pub fn is_valid_channel_name(name: &str) -> bool {
    if name.len() > MAX_CHANNEL_CHARS {
        return false;
    }
    let mut segments = 0;
    for segment in name.split('.') {
        segments += 1;
        let plain = !segment.is_empty()
            && segment.len() <= MAX_SEGMENT_CHARS
            && segment
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'));
        if !plain {
            return false;
        }
    }
    (2..=MAX_SEGMENTS).contains(&segments)
}

/// What a client that cannot keep up loses on a channel. The policy belongs to the channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropPolicy {
    /// State-like channel: the newest value replaces the one the client has not received yet, so
    /// a client that catches up sees the current state and the queue holds at most one message of
    /// the channel. A snapshot is sent on subscription.
    Latest,
    /// Stream-like channel (logs): messages queue in order and, when the queue of the client is
    /// full, the oldest message of the client is dropped. No snapshot.
    DropOldest,
}

/// A channel the server offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelSpec {
    name: Arc<str>,
    policy: DropPolicy,
    binary: bool,
    permission: Permission,
}

impl ChannelSpec {
    /// A channel with the given name, policy and the permission a subscription needs
    /// (`docs/security/authorization.md#channels`).
    #[must_use]
    pub fn new(name: &str, policy: DropPolicy, permission: Permission) -> Self {
        Self {
            name: Arc::from(name),
            policy,
            binary: false,
            permission,
        }
    }

    /// The permission a subscription needs.
    #[must_use]
    pub fn permission(&self) -> Permission {
        self.permission
    }

    /// A channel of binary frames (`api-conventions.md#binary-frames`): its `subscribed` answer
    /// carries a `binaryId`.
    #[must_use]
    pub fn binary(name: &str, policy: DropPolicy, permission: Permission) -> Self {
        Self {
            binary: true,
            ..Self::new(name, policy, permission)
        }
    }

    /// Whether the channel's messages are binary frames.
    #[must_use]
    pub fn is_binary(&self) -> bool {
        self.binary
    }

    /// The channel name.
    #[must_use]
    pub fn name(&self) -> &Arc<str> {
        &self.name
    }

    /// The drop policy.
    #[must_use]
    pub fn policy(&self) -> DropPolicy {
        self.policy
    }
}

/// The channels the server offers. A subscription to any other name is refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRegistry {
    channels: Vec<ChannelSpec>,
}

impl ChannelRegistry {
    /// The channels of this version: `system.status`, `monitor.snapshot`, `pipelines.state`,
    /// `sdr.devices`, `sdr.status`, `spectrum.frames`, `pipelines.constellation`,
    /// `pipelines.chain`, `products.indexed`, `receptions.history`, `animation.export`, `logs.entries` and `alerts.events`.
    #[must_use]
    pub fn standard() -> Self {
        Self {
            channels: vec![
                ChannelSpec::new(
                    SYSTEM_STATUS_CHANNEL,
                    DropPolicy::Latest,
                    Permission::DashboardView,
                ),
                ChannelSpec::new(MONITOR_CHANNEL, DropPolicy::Latest, Permission::MonitorView),
                ChannelSpec::new(
                    PIPELINES_CHANNEL,
                    DropPolicy::Latest,
                    Permission::PipelinesView,
                ),
                ChannelSpec::new(SDR_DEVICES_CHANNEL, DropPolicy::Latest, Permission::SdrView),
                ChannelSpec::new(SDR_STATUS_CHANNEL, DropPolicy::Latest, Permission::SdrView),
                ChannelSpec::binary(
                    SPECTRUM_CHANNEL,
                    DropPolicy::Latest,
                    Permission::SpectrumView,
                ),
                ChannelSpec::new(
                    CONSTELLATION_CHANNEL,
                    DropPolicy::Latest,
                    Permission::PipelinesView,
                ),
                ChannelSpec::new(CHAIN_CHANNEL, DropPolicy::Latest, Permission::PipelinesView),
                ChannelSpec::new(
                    PRODUCTS_CHANNEL,
                    DropPolicy::DropOldest,
                    Permission::ImagesView,
                ),
                ChannelSpec::new(
                    RECEPTIONS_CHANNEL,
                    DropPolicy::DropOldest,
                    Permission::ReceptionsView,
                ),
                ChannelSpec::new(
                    ANIMATION_EXPORT_CHANNEL,
                    DropPolicy::DropOldest,
                    Permission::ImagesExport,
                ),
                ChannelSpec::new(LOGS_CHANNEL, DropPolicy::DropOldest, Permission::LogsView),
                ChannelSpec::new(
                    ALERTS_CHANNEL,
                    DropPolicy::DropOldest,
                    Permission::AlertsView,
                ),
            ],
        }
    }

    /// The registry with one more channel; a name already present keeps its first definition.
    /// The name must be well formed.
    #[must_use]
    pub fn with_channel(mut self, name: &str, policy: DropPolicy, permission: Permission) -> Self {
        if is_valid_channel_name(name) && self.get(name).is_none() {
            self.channels
                .push(ChannelSpec::new(name, policy, permission));
        }
        self
    }

    /// The channel with this exact name.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&ChannelSpec> {
        self.channels.iter().find(|c| &*c.name == name)
    }

    /// Every channel.
    #[must_use]
    pub fn channels(&self) -> &[ChannelSpec] {
        &self.channels
    }
}

impl Default for ChannelRegistry {
    fn default() -> Self {
        Self::standard()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn well_formed_names() {
        for ok in [
            "system.status",
            "devices.rtl-sdr_0.status",
            "spectrum.0a1b",
            "a.b.c.d.e",
        ] {
            assert!(is_valid_channel_name(ok), "{ok}");
        }
    }

    #[test]
    fn malformed_names() {
        let long_segment = format!("a.{}", "x".repeat(33));
        let long_name = format!("{}.{}", "x".repeat(32), "y".repeat(32));
        for bad in [
            "",
            "system",
            ".status",
            "system.",
            "system..status",
            "System.Status",
            "system.status ",
            "system/status",
            "system.sta tus",
            "a.b.c.d.e.f",
            "sýstem.status",
            "system.status\n",
            "system.status\u{0}",
            "<b>.x",
            long_segment.as_str(),
            long_name.as_str(),
        ] {
            assert!(!is_valid_channel_name(bad), "{bad:?}");
        }
    }

    #[test]
    fn the_standard_registry_offers_the_system_status_monitor_pipeline_device_and_spectrum_channels()
     {
        let registry = ChannelRegistry::standard();
        assert_eq!(registry.channels().len(), 13);
        assert!(registry.get(SDR_STATUS_CHANNEL).is_some());
        assert_eq!(
            registry.get(RECEPTIONS_CHANNEL).unwrap().policy(),
            DropPolicy::DropOldest
        );
        assert_eq!(
            registry.get(CONSTELLATION_CHANNEL).unwrap().policy(),
            DropPolicy::Latest
        );
        let spectrum = registry.get(SPECTRUM_CHANNEL).unwrap();
        assert!(spectrum.is_binary());
        assert_eq!(spectrum.policy(), DropPolicy::Latest);
        assert!(!registry.get(SDR_DEVICES_CHANNEL).unwrap().is_binary());
        assert!(registry.get(PIPELINES_CHANNEL).is_some());
        assert_eq!(
            registry.get(SDR_DEVICES_CHANNEL).unwrap().policy(),
            DropPolicy::Latest
        );
        assert_eq!(
            registry.get(MONITOR_CHANNEL).unwrap().policy(),
            DropPolicy::Latest
        );
        let spec = registry.get("system.status").unwrap();
        assert_eq!(spec.policy(), DropPolicy::Latest);
        assert_eq!(&**spec.name(), "system.status");
        assert!(registry.get("system.other").is_none());
    }

    #[test]
    fn extra_channels_are_added_once_and_only_when_well_formed() {
        let registry = ChannelRegistry::standard()
            .with_channel("test.log", DropPolicy::DropOldest, Permission::LogsView)
            .with_channel("test.log", DropPolicy::Latest, Permission::LogsView)
            .with_channel("Bad Name", DropPolicy::Latest, Permission::LogsView);
        assert_eq!(registry.channels().len(), 14);
        assert_eq!(
            registry.get("test.log").unwrap().policy(),
            DropPolicy::DropOldest
        );
    }
}

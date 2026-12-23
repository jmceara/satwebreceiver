// SPDX-License-Identifier: GPL-3.0-or-later

//! Shared foundation of `SatWebReceiver` (layer 0, no workspace dependencies).

mod config_event;
pub mod confine;
mod error;
mod event_bus;
mod iq;
mod metrics;
mod net;
pub mod permissions;
mod platform;
mod queue;
pub mod recovery;
mod redact;
mod service;
mod shutdown;
mod snapshot;
mod state;
mod storage_event;
mod threads;
mod units;
mod version;

pub use config_event::ConfigurationChanged;
pub use error::{Error, ErrorClass, FieldError, is_valid_code};
pub use event_bus::{ChannelEvent, Delivery, EventBus, Subscription};
pub use iq::{
    BlockError, BlockMetadata, BlockPool, BlockReader, BlockWriter, Cf32, Cs16, Cu8, IqBlock,
    PoolStats, Sample, SampleFormat, SharedBlock, WritableBlock,
};
pub use metrics::{Counter, Gauge, HistogramSnapshot, LATENCY_BUCKETS_US, LatencyHistogram};
pub use net::{Cidr, CidrParseError};
pub use platform::{
    Board, DegradationChanged, DegradationController, DegradationLevel, DegradationState,
    DegradationThresholds, HYSTERESIS_PERCENT, LimitError, LoadInput, LoadSignal, OsCounts,
    OsFamily, Parameter, ParameterKind, PerformanceProfile, Platform, PlatformDescription,
    PlatformInfo, PlatformSources, Priority, ProfileId, ProfileOverrides, SelectionReason,
    SimdFeatures, StorageClass, SystemSources, Treatment,
};
pub use queue::{
    FanOutPushed, FanOutSender, OverflowPolicy, PopTimeoutError, Pushed, QueueError, QueueMonitor,
    QueueStats, Received, Receiver, Room, Sender, TryPopError, bounded, fan_out,
};
pub use redact::{REDACTED, Sensitive, redact_api_tokens};
pub use service::{Service, ServiceError};
pub use shutdown::ShutdownSignal;
pub use snapshot::{SNAPSHOT_CAPACITY, SNAPSHOT_MIN_INTERVAL, SymbolSnapshot};
pub use state::{ModuleDescriptor, StandardState, StateReason};
pub use storage_event::{StorageLevel, StorageThresholdCrossed};
pub use threads::{
    Applied, BodyResult, PriorityLevel, RestartPolicy, ShutdownReport, SpawnError, StopToken,
    ThreadEvent, ThreadEventKind, ThreadHandle, ThreadInfo, ThreadManager, ThreadRole, ThreadSpec,
    ThreadState,
};
pub use units::{
    BitsUnit, ComplexUnit, FileUnit, FrameUnit, Gap, MAX_FILE_NAME_BYTES, MAX_FILE_TYPE_BYTES,
    MAX_FILE_UNIT_BOUND, MAX_UNIT_BOUND, PacketUnit, Quality, RealUnit, SampleUnit, SoftBitsUnit,
    Unit, UnitError, UnitHeader, UnitKind,
};
pub use version::{BuildInfo, BuildKind};

/// Product name.
pub const APP_NAME: &str = "SatWebReceiver";

/// Product version, taken from the workspace package metadata at compile time.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new("swr-core", "Application Core", 0, StandardState::Available)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_available() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-core");
        assert_eq!(d.layer(), 0);
        assert_eq!(d.state(), &StandardState::Available);
    }

    #[test]
    fn name_is_project_name() {
        assert_eq!(APP_NAME, "SatWebReceiver");
    }

    #[test]
    fn version_matches_package_version() {
        assert_eq!(APP_VERSION, env!("CARGO_PKG_VERSION"));
        assert_ne!(APP_VERSION, "");
    }
}

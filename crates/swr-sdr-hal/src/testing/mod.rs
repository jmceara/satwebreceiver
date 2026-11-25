// SPDX-License-Identifier: GPL-3.0-or-later

//! Contract tests shared by every driver.
//!
//! [`run_contract_suite`] checks one unit of a driver against the device contract. The suite knows
//! no driver: its expectations come from the capabilities the device declares and from the small
//! declaration of a [`ContractTarget`]; its negative cases ([`negative_cases`]) are generated
//! from the declared capabilities. A driver joins with one test that builds its target and
//! asserts that the report passed. How to join: `docs/modules/swr-sdr-hal.md#contract-suite`.
//!
//! ```
//! # #[cfg(feature = "driver-simulated")]
//! # {
//! use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};
//! use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
//!
//! let unit = simulated::install(SimulatedUnit {
//!     pacing: Pacing::Unpaced,
//!     ..SimulatedUnit::new("doc-example", Profile::Minimal)
//! })
//! .unwrap();
//! let target = ContractTarget::new("simulated minimal", simulated::entry_point(), unit.descriptor());
//! let report = run_contract_suite(&target);
//! assert!(report.passed(), "{report}");
//! # }
//! ```

pub mod campaign;
mod contract_suite;
mod negative_cases;
pub mod net_server;
pub mod spyserver_server;

/// The network transport of the remote sources (`drivers/net/`, task 279), exposed to the
/// crate's integration tests: the protocol drivers are tested over it against
/// [`net_server::TestServer`].
pub mod net {
    pub use crate::drivers::net::{
        Connection, Endpoint, Link, LookupFn, NetLoss, NetReader, Resolver, SampleSink, StreamSink,
        StreamSlot, WireSample, connect, set_chunk_hook,
    };
}

pub use contract_suite::{ContractReport, ContractTarget, Violation, run_contract_suite};
pub use negative_cases::{CaseCommand, Expected, NegativeCase, negative_cases};

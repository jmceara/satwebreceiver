// SPDX-License-Identifier: GPL-3.0-or-later

//! The real-hardware campaign of the SDR-HAL (task 045).
//!
//! [`run_campaign`] runs, against one unit of one driver, the contract suite and the measurements
//! the hardware record needs: connect/disconnect cycles, sustained streaming at each sample rate
//! in each format (samples read against the nominal count, losses of both origins, read gaps,
//! CPU), setting round trips, the Bias-T and, when the operator gives the commands, the unplug
//! and replug of the unit. The result is a [`CampaignReport`] that renders as the JSON result
//! file ([`CampaignReport::to_json`]) and as the table rows of the device documents
//! ([`CampaignReport::to_markdown`]).
//!
//! The runner knows no driver: it works from the capabilities the unit declares, so it runs the
//! same against a simulated unit (its automated test) and a real one (the marked `hardware`
//! test target `tests/hardware_campaign.rs`). How to run it:
//! `docs/development/testing.md#hardware-campaign`.

// Measurements: sample counts and durations become percentages and rates; the precision lost in
// those conversions is far below what a result reports.
#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

mod host;
mod json;
mod report;
mod run;

pub use host::HostInfo;
pub use json::Json;
pub use report::{
    CampaignReport, CapabilitySummary, ContractSummary, Outcome, RoundTrip, Step, StreamRun,
};
pub use run::{CampaignConfig, UnplugHooks, run_campaign};

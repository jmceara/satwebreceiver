// SPDX-License-Identifier: GPL-3.0-or-later

//! Orbital data (task 110): orbital elements of the satellites (TLE or OMM), their validation,
//! the age of what is stored, the SGP4/SDP4 propagation to a position at a given time and the
//! fetch contract for the configured sources. Pure code: no file, no database and no network
//! lives here (the store is `swr-storage::orbital`, the HTTP client is injected by the
//! composition root through [`Fetcher`]).
//!
//! The pointing calculations of tasks 111 and 112 and the pass prediction of task 208 read the
//! elements and the [`Propagator`] defined here. An element set always carries its age: nothing
//! in this module hides how old the data behind a position is.

mod age;
mod elements;
mod fetch;
mod propagate;

pub use age::{AgeState, age_state, epoch_age};
pub use elements::{
    ElementsFormat, InputError, MAX_ELEMENTS_PER_INPUT, MAX_INPUT_BYTES, OrbitalElements,
    ParseReport, ParsedEntry, RejectReason, Rejected, parse,
};
pub use fetch::{FetchError, FetchLimits, Fetcher, SourceRequest, source_requests};
pub use propagate::{Geodetic, PropagationError, Propagator, State, gmst_radians};

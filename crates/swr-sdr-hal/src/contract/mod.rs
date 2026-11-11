// SPDX-License-Identifier: GPL-3.0-or-later

//! Device contract of the SDR-HAL.
//!
//! Task 036 (Device Contracts) defines here the operations of
//! `docs/requirements/sdr-hal.md`, the capabilities, the device status, the error kinds and the
//! sample formats. Task 035 only fixes the place and the single point through which a driver
//! module is reached: [`DriverEntryPoint`].

/// The one entry point a driver module hands to the registry: enumeration of its devices and
/// opening of one of them.
///
/// The functions it carries, their signatures and their error kinds are defined by task 036. No
/// driver provides an entry point yet, so the registry reports every compiled driver as
/// `Not Implemented`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DriverEntryPoint {}

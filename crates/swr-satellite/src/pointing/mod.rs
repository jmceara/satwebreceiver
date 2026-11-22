// SPDX-License-Identifier: GPL-3.0-or-later

//! Pointing geometry (tasks 111 and 112): the angles from a station to a satellite. Pure code in
//! double precision: no file, no database, no network. A satellite position comes from the
//! nominal longitude of a geostationary satellite ([`geostationary_ecef_km`]) or from the
//! propagation of orbital elements (`orbit::Propagator`, task 110); the station is the registered
//! location of `swr-config`.
//!
//! Formulas and references are in [swr-satellite.md](../../../../docs/modules/swr-satellite.md#pointing-geometry).
//! Every angle is in degrees, every length in kilometers, azimuth from **true north, clockwise**.

mod elevation;
mod geodesy;
mod passes;
mod skew;
mod topocentric;

pub use elevation::{
    LOW_ELEVATION_WARNING_DEG, Visibility, is_low, refraction_deg,
    visibility,
};
pub use geodesy::{GEO_RADIUS_KM, WGS84_A_KM, WGS84_F, geodetic_to_ecef_km, geostationary_ecef_km};
pub use passes::{
    Direction, HorizonMask, MAX_HORIZON_POINTS, Pass, PassOptions, PassPoint, SCAN_STEP_S,
    SPEED_OF_LIGHT_KM_S, TIME_TOLERANCE_S, predict_passes,
};
pub use skew::skew_deg;
pub use topocentric::{Topocentric, magnetic_azimuth_deg, normalize_degrees, topocentric};

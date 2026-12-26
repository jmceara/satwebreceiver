// SPDX-License-Identifier: GPL-3.0-or-later

//! Satellite Manager (layer 3).
//!
//! Versioned satellite profiles, separate from the protocol that decodes them, and the selection
//! of the active satellite per pipeline. Profiles are data: built-in files embedded at build time
//! and validated at startup, with operator overrides and the selection kept in the `satellites`
//! section of the configuration (`swr-config` is the only writer of that file).
//!
//! The built-in profiles are the GOES-R series satellites (task 167); the manager lists only
//! satellites it has verified data for.

mod catalog;
mod error;
mod magnetic;
mod manager;
mod offer;
mod orbit;
mod overrides;
mod pointing;
mod profile;
mod selection;

pub use catalog::{BUILTIN_PROFILES, Catalog, SkippedProfile};
pub use error::{ERROR_CODES, SatelliteError};
pub use magnetic::{
    MAX_ARCHIVE_BYTES, MAX_COF_BYTES, MagneticError, VALIDITY_YEARS, WMM_SOURCE_URL, WmmModel,
    decimal_year, extract_cof,
};
pub use manager::{Overview, ProfileView, SatelliteManager, Selected};
pub use offer::{
    CLEAR_HORIZON_ELEVATION_DEG, LOWEST_RECEIVABLE_ELEVATION_DEG, OfferRefusal, OfferedSatellite,
    best, offer,
};
pub use orbit::{
    AgeState, ElementsFormat, FetchError, FetchLimits, Fetcher, Geodetic, InputError,
    MAX_ELEMENTS_PER_INPUT, MAX_INPUT_BYTES, OrbitalElements, ParseReport, ParsedEntry,
    PropagationError, Propagator, RejectReason, Rejected, SourceRequest, State, age_state,
    epoch_age, gmst_radians, parse as parse_elements, source_requests,
};
pub use overrides::{
    EffectiveTransmission, IgnoredOverride, IgnoredReason, effective_transmissions,
    ignored_overrides,
};
pub use pointing::{
    Direction, GEO_RADIUS_KM, HorizonMask, LOW_ELEVATION_WARNING_DEG, MAX_HORIZON_POINTS, Pass,
    PassOptions, PassPoint, SCAN_STEP_S, SPEED_OF_LIGHT_KM_S, TIME_TOLERANCE_S, Topocentric,
    Visibility, WGS84_A_KM, WGS84_F, geodetic_to_ecef_km, geostationary_ecef_km, is_low,
    magnetic_azimuth_deg, normalize_degrees, predict_passes, refraction_deg, skew_deg, topocentric,
    visibility,
};
pub use profile::{
    MAX_NORAD_ID, MAX_POINTING_NOTES_CHARS, MAX_PROFILE_BYTES, MAX_TEXT_CHARS, MAX_TRANSMISSIONS,
    MIN_PROFILE_SCHEMA_VERSION, OperationalStatus, Orbit, POINTING_SCHEMA_VERSION,
    PROFILE_SCHEMA_VERSION, Polarization, Profile, Transmission, Verified, parse as parse_profile,
    validate as validate_profile,
};
pub use selection::{
    DEFAULT_PIPELINE_ID, SelectionSource, SelectionView, resolve, resolve_all, suggest,
};

use swr_core::{ModuleDescriptor, StandardState};

/// Module descriptor of this crate.
#[must_use]
pub fn descriptor() -> ModuleDescriptor {
    ModuleDescriptor::new(
        "swr-satellite",
        "Satellite Manager",
        3,
        StandardState::Available,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptor_reports_available_in_layer_three() {
        let d = descriptor();
        assert_eq!(d.id(), "swr-satellite");
        assert_eq!(d.layer(), 3);
        assert_eq!(d.state(), &StandardState::Available);
    }
}

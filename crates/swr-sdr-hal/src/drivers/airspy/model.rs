// SPDX-License-Identifier: GPL-3.0-or-later

//! Model identification from what the unit reports: board identifier and firmware version string.
//!
//! The driver never assumes that a unit the library opens is an Airspy: a unit is recognized only
//! by its reported identification, and any other unit of the library's family is listed with what
//! it reported and no compatibility claim. Sources: `docs/hardware/airspy.md#model-identification`.

/// Board identifier the library reports for the boards of the family (`AIRSPY_BOARD_ID_PROTO_AIRSPY`).
pub(crate) const BOARD_ID_AIRSPY: u8 = 0;

/// Start of the firmware version string of the Airspy R0/R2 boards ("NOS" firmware).
const NOS_FIRMWARE_PREFIX: &str = "AirSpy NOS";

/// Start of the firmware version string of the Airspy Mini (same board identifier as the R0/R2).
const MINI_FIRMWARE_PREFIX: &str = "AirSpy MINI";

/// First firmware release candidate with 12-bit packing on the USB link (`airspy_set_packing`):
/// v1.0.0-rc6 (firmware release notes, read 2026-11-12).
pub(crate) const PACKING_FIRMWARE_RC: u32 = 6;

/// Longest text kept from the library (FFI rule 4: bounded).
pub(crate) const MAX_TEXT: usize = 128;

/// A model the driver recognizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Model {
    /// Airspy R0 or R2: the NOS firmware does not tell them apart.
    Airspy,
    /// Airspy Mini.
    AirspyMini,
    /// A unit the library opens that the driver does not recognize.
    Unrecognized,
}

/// Identification of a unit, as reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    pub(crate) model: Model,
    pub(crate) board_id: u8,
    /// `airspy_board_id_name` of the board identifier.
    pub(crate) board_name: String,
    /// Firmware version string.
    pub(crate) firmware: String,
}

/// Bounds a library text and removes control characters.
pub(crate) fn clean_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Identifies the unit from its reported board identifier and firmware string.
pub(crate) fn identify(board_id: u8, board_name: &str, firmware: &str) -> Identity {
    let firmware = clean_text(firmware);
    let model = match board_id {
        BOARD_ID_AIRSPY if firmware.starts_with(NOS_FIRMWARE_PREFIX) => Model::Airspy,
        BOARD_ID_AIRSPY if firmware.starts_with(MINI_FIRMWARE_PREFIX) => Model::AirspyMini,
        _ => Model::Unrecognized,
    };
    Identity {
        model,
        board_id,
        board_name: clean_text(board_name),
        firmware,
    }
}

impl Identity {
    /// Manufacturer shown in the descriptor.
    pub(crate) fn manufacturer(&self) -> String {
        match self.model {
            Model::Airspy | Model::AirspyMini => "Airspy".to_owned(),
            Model::Unrecognized => format!("Unrecognized (board {})", self.board_label()),
        }
    }

    /// Model shown in the descriptor.
    pub(crate) fn model_name(&self) -> String {
        match self.model {
            Model::Airspy => "Airspy R0/R2".to_owned(),
            Model::AirspyMini => "Airspy Mini".to_owned(),
            Model::Unrecognized => {
                let firmware = if self.firmware.is_empty() {
                    "no firmware string"
                } else {
                    &self.firmware
                };
                format!("Unrecognized libairspy unit ({firmware}); not a supported model")
            }
        }
    }

    /// Release candidate number of the firmware (`v1.0.0-rc<N>` in the version string), when the
    /// string has that form.
    pub(crate) fn firmware_release_candidate(&self) -> Option<u32> {
        let start = self.firmware.find("v1.0.0-rc")? + "v1.0.0-rc".len();
        let digits: String = self.firmware[start..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        digits.parse().ok()
    }

    /// Functions the library offers that the unit's firmware does not support, with the reason.
    /// A firmware string without a recognizable version claims no limitation.
    pub(crate) fn firmware_limitations(&self) -> Vec<FirmwareLimitation> {
        let mut limits = Vec::new();
        if let Some(rc) = self.firmware_release_candidate()
            && rc < PACKING_FIRMWARE_RC
        {
            limits.push(FirmwareLimitation {
                feature: "packing",
                reason: format!(
                    "USB sample packing needs firmware v1.0.0-rc{PACKING_FIRMWARE_RC} or later; the unit reports v1.0.0-rc{rc}"
                ),
            });
        }
        limits
    }

    /// Whether the firmware supports 12-bit packing on the USB link.
    pub(crate) fn supports_packing(&self) -> bool {
        self.firmware_limitations()
            .iter()
            .all(|limit| limit.feature != "packing")
    }

    fn board_label(&self) -> String {
        if self.board_name.is_empty() {
            self.board_id.to_string()
        } else {
            format!("{} {}", self.board_id, self.board_name)
        }
    }
}

/// A library function the unit's firmware does not support: reported unsupported at Connect, with
/// the reason, instead of failing at use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct FirmwareLimitation {
    /// Feature key (`packing`).
    pub(crate) feature: &'static str,
    /// Fixed English sentence with the required and the reported firmware.
    pub(crate) reason: String,
}

/// Descriptor texts of a listed unit that could not be opened to read its identification.
pub(crate) const UNIDENTIFIED_MANUFACTURER: &str = "Unidentified";
/// See [`UNIDENTIFIED_MANUFACTURER`].
pub(crate) const UNIDENTIFIED_MODEL: &str =
    "Unidentified libairspy unit (could not be opened: in use by another program)";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nos_firmware_on_board_zero_is_an_airspy_r0_r2() {
        let id = identify(0, "AIRSPY", "AirSpy NOS v1.0.0-rc10-3-g7120e77 2018-04-28");
        assert_eq!(id.model, Model::Airspy);
        assert_eq!(id.manufacturer(), "Airspy");
        assert_eq!(id.model_name(), "Airspy R0/R2");
    }

    #[test]
    fn the_mini_firmware_on_board_zero_is_an_airspy_mini() {
        for firmware in [
            "AirSpy MINI v1.0.0-rc10-6-g4008185 2020-05-08",
            "AirSpy MINI v1.0.0-rc10-0-g946184a 2016-09-19",
        ] {
            let id = identify(0, "AIRSPY", firmware);
            assert_eq!(id.model, Model::AirspyMini);
            assert_eq!(id.manufacturer(), "Airspy");
            assert_eq!(id.model_name(), "Airspy Mini");
            assert_eq!(id.firmware_release_candidate(), Some(10));
            assert_eq!(id.firmware_limitations(), Vec::new());
            assert!(id.supports_packing());
        }
    }

    #[test]
    fn firmware_older_than_rc6_reports_packing_unsupported_with_the_reason() {
        let id = identify(0, "AIRSPY", "AirSpy MINI v1.0.0-rc5 2015-01-01");
        assert_eq!(id.model, Model::AirspyMini);
        assert!(!id.supports_packing());
        let limits = id.firmware_limitations();
        assert_eq!(limits.len(), 1);
        assert_eq!(limits[0].feature, "packing");
        assert!(limits[0].reason.contains("v1.0.0-rc6"));
        assert!(limits[0].reason.contains("v1.0.0-rc5"));
        // A string without a version claims nothing.
        let unknown = identify(0, "AIRSPY", "AirSpy MINI custom build");
        assert_eq!(unknown.firmware_release_candidate(), None);
        assert!(unknown.supports_packing());
    }

    #[test]
    fn other_units_are_listed_as_reported_without_a_claim() {
        let lowercase = identify(0, "AIRSPY", "Airspy mini v1.0.0-rc10");
        assert_eq!(lowercase.model, Model::Unrecognized);
        assert!(lowercase.model_name().contains("Airspy mini v1.0.0"));
        assert!(lowercase.model_name().contains("not a supported model"));
        let mini_on_other_board = identify(3, "", "AirSpy MINI v1.0.0-rc10");
        assert_eq!(mini_on_other_board.model, Model::Unrecognized);
        let other_board = identify(7, "", "AirSpy NOS v1.0.0");
        assert_eq!(other_board.model, Model::Unrecognized);
        assert_eq!(other_board.manufacturer(), "Unrecognized (board 7)");
        let blank = identify(0xFF, "INVALID", "");
        assert!(blank.model_name().contains("no firmware string"));
    }

    #[test]
    fn library_text_is_bounded_and_cleaned() {
        let long = "x".repeat(500);
        assert_eq!(clean_text(&long).len(), MAX_TEXT);
        assert_eq!(clean_text("AirSpy\u{0} NOS\n "), "AirSpy NOS");
    }
}

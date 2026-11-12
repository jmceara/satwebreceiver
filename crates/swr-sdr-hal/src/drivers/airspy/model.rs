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

/// Longest text kept from the library (FFI rule 4: bounded).
pub(crate) const MAX_TEXT: usize = 128;

/// A model the driver recognizes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Model {
    /// Airspy R0 or R2: the NOS firmware does not tell them apart.
    Airspy,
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
    let model = if board_id == BOARD_ID_AIRSPY && firmware.starts_with(NOS_FIRMWARE_PREFIX) {
        Model::Airspy
    } else {
        Model::Unrecognized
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
            Model::Airspy => "Airspy".to_owned(),
            Model::Unrecognized => format!("Unrecognized (board {})", self.board_label()),
        }
    }

    /// Model shown in the descriptor.
    pub(crate) fn model_name(&self) -> String {
        match self.model {
            Model::Airspy => "Airspy R0/R2".to_owned(),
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

    fn board_label(&self) -> String {
        if self.board_name.is_empty() {
            self.board_id.to_string()
        } else {
            format!("{} {}", self.board_id, self.board_name)
        }
    }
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
    fn other_units_are_listed_as_reported_without_a_claim() {
        let mini = identify(0, "AIRSPY", "AirSpy MINI v1.0.0-rc10-6-g4008185 2020-05-08");
        assert_eq!(mini.model, Model::Unrecognized);
        assert!(mini.model_name().contains("AirSpy MINI v1.0.0"));
        assert!(mini.model_name().contains("not a supported model"));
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

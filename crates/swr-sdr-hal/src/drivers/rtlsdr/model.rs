// SPDX-License-Identifier: GPL-3.0-or-later

//! Identification of a unit from what it reports: the three USB strings, the tuner, and the EEPROM
//! flag that makes the RTL-SDR Blog library force the Bias-T on.
//!
//! An RTL-SDR Blog V3 reports the same strings and tuner as other RTL2832U boards with an R820T
//! tuner (`Realtek`, `RTL2838UHIDIR`, R820T), so no unit is named an RTL-SDR Blog V3: the descriptor
//! shows what the unit reports, and the capabilities follow its tuner
//! (`docs/hardware/rtl-sdr.md#model-identification`).

use super::library::{Tuner, UsbStrings};

/// Longest text kept from the library (FFI rule 4: bounded).
pub(crate) const MAX_TEXT: usize = 128;

/// Offset of the EEPROM configuration byte that holds the IR endpoint flag.
pub(crate) const EEPROM_CONFIG_OFFSET: u8 = 7;
/// IR endpoint flag of the configuration byte. The RTL-SDR Blog library forces the Bias-T on when
/// it is clear (`rtlsdr_open`, release V1.4.0).
pub(crate) const EEPROM_IR_ENDPOINT: u8 = 0x02;

/// Bounds a library text and removes control characters.
pub(crate) fn clean_text(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(MAX_TEXT)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Identification of a unit, as reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Identity {
    /// USB strings; `None` when they could not be read.
    pub(crate) strings: Option<UsbStrings>,
    /// Tuner; `None` before the unit is opened (Discovery does not open it).
    pub(crate) tuner: Option<Tuner>,
    /// Whether the EEPROM makes the library keep the Bias-T on.
    pub(crate) bias_tee_forced: bool,
}

impl Identity {
    /// What Discovery knows: the strings, or nothing when they could not be read.
    pub(crate) fn listed(strings: Option<UsbStrings>) -> Self {
        Self {
            strings,
            tuner: None,
            bias_tee_forced: false,
        }
    }

    /// The serial, when the unit reports a non-empty one.
    pub(crate) fn serial(&self) -> Option<String> {
        self.strings
            .as_ref()
            .map(|s| s.serial.clone())
            .filter(|s| !s.is_empty())
    }

    /// Manufacturer shown in the descriptor: the reported string.
    pub(crate) fn manufacturer(&self) -> String {
        match &self.strings {
            None => UNIDENTIFIED_MANUFACTURER.to_owned(),
            Some(s) if s.manufacturer.is_empty() => "Unknown manufacturer".to_owned(),
            Some(s) => s.manufacturer.clone(),
        }
    }

    /// Model shown in the descriptor: the reported product string, the chip and, once the unit is
    /// open, its tuner.
    pub(crate) fn model_name(&self) -> String {
        let Some(strings) = &self.strings else {
            return UNIDENTIFIED_MODEL.to_owned();
        };
        let product = if strings.product.is_empty() {
            "RTL2832U unit"
        } else {
            &strings.product
        };
        match self.tuner {
            None => format!("{product} (RTL2832U)"),
            Some(Tuner::Unknown) => format!("{product} (RTL2832U, no supported tuner)"),
            Some(tuner) => format!("{product} (RTL2832U, {} tuner)", tuner.name()),
        }
    }
}

/// Descriptor texts of a listed unit whose strings could not be read.
pub(crate) const UNIDENTIFIED_MANUFACTURER: &str = "Unidentified";
/// See [`UNIDENTIFIED_MANUFACTURER`].
pub(crate) const UNIDENTIFIED_MODEL: &str =
    "Unidentified RTL2832U unit (could not be opened: in use by another program or not permitted)";

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::unnecessary_wraps)] // builds the `Option` an identity holds
    fn strings(manufacturer: &str, product: &str, serial: &str) -> Option<UsbStrings> {
        Some(UsbStrings {
            manufacturer: manufacturer.into(),
            product: product.into(),
            serial: serial.into(),
        })
    }

    #[test]
    fn a_unit_is_named_by_what_it_reports() {
        let listed = Identity::listed(strings("Realtek", "RTL2838UHIDIR", "00000001"));
        assert_eq!(listed.manufacturer(), "Realtek");
        assert_eq!(listed.model_name(), "RTL2838UHIDIR (RTL2832U)");
        assert_eq!(listed.serial().as_deref(), Some("00000001"));
        let open = Identity {
            tuner: Some(Tuner::R820t),
            ..listed
        };
        assert_eq!(open.model_name(), "RTL2838UHIDIR (RTL2832U, R820T tuner)");
        // Nothing names an RTL-SDR Blog V3: the unit cannot tell.
        assert!(!open.model_name().contains("Blog"));
    }

    #[test]
    fn missing_strings_and_tuners_are_said_so() {
        let blank = Identity {
            strings: strings("", "", ""),
            tuner: Some(Tuner::Unknown),
            bias_tee_forced: false,
        };
        assert_eq!(blank.manufacturer(), "Unknown manufacturer");
        assert_eq!(
            blank.model_name(),
            "RTL2832U unit (RTL2832U, no supported tuner)"
        );
        assert_eq!(blank.serial(), None);
        let unread = Identity::listed(None);
        assert_eq!(unread.manufacturer(), "Unidentified");
        assert!(unread.model_name().contains("in use by another program"));
    }

    #[test]
    fn library_text_is_bounded_and_cleaned() {
        assert_eq!(clean_text(&"x".repeat(500)).len(), MAX_TEXT);
        assert_eq!(clean_text("Realtek\u{0}\n "), "Realtek");
    }
}

// SPDX-License-Identifier: GPL-3.0-or-later

//! Board identification from the device tree (`model` and `compatible`).

/// The board, as far as the profile selection is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Board {
    /// Raspberry Pi 3 family: 3 B, 3 B+, 3 A+, Compute Module 3 and 3+ (BCM2837).
    RaspberryPi3,
    /// Raspberry Pi 4 family: 4 B, 400, Compute Module 4 and 4S (BCM2711).
    RaspberryPi4,
    /// Raspberry Pi 5 family: 5, 500, Compute Module 5 (BCM2712).
    RaspberryPi5,
    /// A board or computer that is identified and is none of the above (PCs included, and
    /// Raspberry Pi models without a profile such as the Zero 2 W).
    Other,
    /// Nothing identifies the board.
    Unknown,
}

impl Board {
    /// Stable name used in the API: `raspberry_pi_3`, `raspberry_pi_4`, `raspberry_pi_5`,
    /// `other`, `unknown`.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::RaspberryPi3 => "raspberry_pi_3",
            Self::RaspberryPi4 => "raspberry_pi_4",
            Self::RaspberryPi5 => "raspberry_pi_5",
            Self::Other => "other",
            Self::Unknown => "unknown",
        }
    }
}

/// Identifies the board from the device tree model text and the `compatible` list (NUL
/// separated). The model text decides when it names a known board; otherwise the board entries of
/// `compatible` are tried. Only the board entries count: the `SoC` alone does not identify the board
/// (the Zero 2 W uses the BCM2837 of the Raspberry Pi 3 with half its memory).
pub(crate) fn identify(model: Option<&str>, compatible: Option<&str>) -> Board {
    if let Some(board) = model.and_then(from_model) {
        return board;
    }
    if let Some(board) = compatible.and_then(from_compatible) {
        return board;
    }
    if model.is_some_and(|m| {
        !m.trim_matches(|c: char| c.is_whitespace() || c == '\0')
            .is_empty()
    }) {
        Board::Other
    } else {
        Board::Unknown
    }
}

fn from_model(model: &str) -> Option<Board> {
    let model = model.trim_matches(|c: char| c.is_whitespace() || c == '\0');
    let rest = model.strip_prefix("Raspberry Pi ")?;
    let rest = rest.strip_prefix("Compute Module ").unwrap_or(rest);
    let family = rest.split([' ', '\0']).next().unwrap_or("");
    match family {
        "3" => Some(Board::RaspberryPi3),
        "4" | "4S" | "400" => Some(Board::RaspberryPi4),
        "5" | "500" => Some(Board::RaspberryPi5),
        _ => Some(Board::Other),
    }
}

fn from_compatible(compatible: &str) -> Option<Board> {
    compatible.split('\0').map(str::trim).find_map(|entry| {
        match entry.strip_prefix("raspberrypi,")? {
            "3-model-b" | "3-model-b-plus" | "3-model-a-plus" | "3-compute-module" => {
                Some(Board::RaspberryPi3)
            }
            "4-model-b" | "400" | "4-compute-module" => Some(Board::RaspberryPi4),
            "5-model-b" | "500" | "5-compute-module" => Some(Board::RaspberryPi5),
            _ => Some(Board::Other),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn models_of_each_family_are_recognized() {
        let cases = [
            ("Raspberry Pi 3 Model B Rev 1.2", Board::RaspberryPi3),
            ("Raspberry Pi 3 Model B Plus Rev 1.3", Board::RaspberryPi3),
            ("Raspberry Pi 3 Model A Plus Rev 1.0", Board::RaspberryPi3),
            (
                "Raspberry Pi Compute Module 3 Plus Rev 1.0",
                Board::RaspberryPi3,
            ),
            ("Raspberry Pi 4 Model B Rev 1.4\0", Board::RaspberryPi4),
            ("Raspberry Pi 400 Rev 1.0", Board::RaspberryPi4),
            ("Raspberry Pi Compute Module 4 Rev 1.1", Board::RaspberryPi4),
            ("Raspberry Pi 5 Model B Rev 1.0", Board::RaspberryPi5),
            ("Raspberry Pi 500 Rev 1.0", Board::RaspberryPi5),
            ("Raspberry Pi Compute Module 5 Rev 1.0", Board::RaspberryPi5),
            ("Raspberry Pi Zero 2 W Rev 1.0", Board::Other),
            ("Raspberry Pi 2 Model B Rev 1.2", Board::Other),
            ("Pine64 RockPro64 v2.1", Board::Other),
            ("ThinkPad T14", Board::Other),
        ];
        for (model, board) in cases {
            assert_eq!(identify(Some(model), None), board, "{model}");
        }
    }

    #[test]
    fn compatible_identifies_the_board_when_the_model_does_not() {
        assert_eq!(
            identify(None, Some("raspberrypi,4-model-b\0brcm,bcm2711\0")),
            Board::RaspberryPi4
        );
        assert_eq!(
            identify(Some(""), Some("raspberrypi,5-model-b\0brcm,bcm2712\0")),
            Board::RaspberryPi5
        );
        assert_eq!(
            identify(None, Some("raspberrypi,3-model-b-plus\0brcm,bcm2837\0")),
            Board::RaspberryPi3
        );
    }

    #[test]
    fn the_soc_alone_does_not_identify_the_board() {
        assert_eq!(
            identify(None, Some("raspberrypi,model-zero-2-w\0brcm,bcm2837\0")),
            Board::Other
        );
        assert_eq!(identify(None, Some("brcm,bcm2711\0")), Board::Unknown);
        assert_eq!(identify(None, None), Board::Unknown);
        assert_eq!(
            identify(
                Some(
                    "\0\0
"
                ),
                None
            ),
            Board::Unknown
        );
    }

    #[test]
    fn names_are_stable() {
        assert_eq!(Board::RaspberryPi3.name(), "raspberry_pi_3");
        assert_eq!(Board::Unknown.name(), "unknown");
    }
}

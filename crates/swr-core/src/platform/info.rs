// SPDX-License-Identifier: GPL-3.0-or-later

//! Read-only identification of the operating system and hardware model (task 024).
//!
//! Every value is read from the operating system. A value that cannot be determined is `None`:
//! nothing is inferred from the architecture or guessed (`docs/modules/swr-core.md`).

/// Identification of the operating system, the architecture and the hardware model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformInfo {
    os_name: Option<String>,
    os_version: Option<String>,
    architecture: &'static str,
    hardware_model: Option<String>,
}

impl PlatformInfo {
    /// Creates the identification from known values. Blank values become absent.
    #[must_use]
    pub fn new(
        os_name: Option<String>,
        os_version: Option<String>,
        architecture: &'static str,
        hardware_model: Option<String>,
    ) -> Self {
        Self {
            os_name: clean(os_name),
            os_version: clean(os_version),
            architecture,
            hardware_model: clean(hardware_model),
        }
    }

    /// Reads the identification from the operating system. Reads files and calls the operating
    /// system: call it once at startup and keep the result, never from a request handler.
    #[must_use]
    pub fn detect() -> Self {
        Self::new(
            sysinfo::System::name().ok(),
            sysinfo::System::os_version().ok(),
            std::env::consts::ARCH,
            hardware_model(),
        )
    }

    /// Operating system name, for example `Windows` or `Debian GNU/Linux`.
    #[must_use]
    pub fn os_name(&self) -> Option<&str> {
        self.os_name.as_deref()
    }

    /// Operating system version, as the operating system reports it.
    #[must_use]
    pub fn os_version(&self) -> Option<&str> {
        self.os_version.as_deref()
    }

    /// CPU architecture the binary was built for (`x86_64`, `aarch64`).
    #[must_use]
    pub fn architecture(&self) -> &'static str {
        self.architecture
    }

    /// Hardware model, for example `Raspberry Pi 4 Model B Rev 1.4`.
    #[must_use]
    pub fn hardware_model(&self) -> Option<&str> {
        self.hardware_model.as_deref()
    }
}

/// Trims the value and drops it when nothing is left.
fn clean(value: Option<String>) -> Option<String> {
    value
        .map(|text| {
            text.trim_matches(|c: char| c.is_whitespace() || c == '\0')
                .to_owned()
        })
        .filter(|text| !text.is_empty())
}

/// Values firmware vendors leave in the table instead of a model name.
const PLACEHOLDER_MODELS: [&str; 6] = [
    "to be filled by o.e.m.",
    "default string",
    "system product name",
    "not specified",
    "unknown",
    "none",
];

/// Model text from a firmware table, or `None` for blank text and vendor placeholders.
#[cfg_attr(not(any(test, target_os = "linux")), allow(dead_code))]
fn real_model(text: &str) -> Option<String> {
    let text = clean(Some(text.to_owned()))?;
    let lower = text.to_ascii_lowercase();
    if PLACEHOLDER_MODELS.contains(&lower.as_str()) {
        None
    } else {
        Some(text)
    }
}

/// Linux: the device tree model (Raspberry Pi and other boards) first, then the firmware product
/// name (PCs).
#[cfg(target_os = "linux")]
fn hardware_model() -> Option<String> {
    const SOURCES: [&str; 2] = [
        "/sys/firmware/devicetree/base/model",
        "/sys/class/dmi/id/product_name",
    ];
    SOURCES.iter().find_map(|path| {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|text| real_model(&text))
    })
}

/// Other platforms: the product name the manufacturer assigned, as `sysinfo` reads it.
#[cfg(not(target_os = "linux"))]
fn hardware_model() -> Option<String> {
    sysinfo::Product::name()
        .ok()
        .and_then(|text| real_model(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_values_are_absent() {
        let info = PlatformInfo::new(
            Some("  ".to_owned()),
            Some(String::new()),
            "x86_64",
            Some("\0".to_owned()),
        );
        assert_eq!(info.os_name(), None);
        assert_eq!(info.os_version(), None);
        assert_eq!(info.hardware_model(), None);
        assert_eq!(info.architecture(), "x86_64");
    }

    #[test]
    fn values_are_trimmed_of_whitespace_and_nul() {
        let info = PlatformInfo::new(
            Some("Debian GNU/Linux".to_owned()),
            Some(" 12 ".to_owned()),
            "aarch64",
            Some("Raspberry Pi 4 Model B Rev 1.4\0".to_owned()),
        );
        assert_eq!(info.os_name(), Some("Debian GNU/Linux"));
        assert_eq!(info.os_version(), Some("12"));
        assert_eq!(
            info.hardware_model(),
            Some("Raspberry Pi 4 Model B Rev 1.4")
        );
    }

    #[test]
    fn firmware_placeholders_are_not_a_model() {
        assert_eq!(real_model("To Be Filled By O.E.M."), None);
        assert_eq!(real_model("Default string\n"), None);
        assert_eq!(real_model(""), None);
        assert_eq!(real_model("20AN\n"), Some("20AN".to_owned()));
    }

    #[test]
    fn detect_reports_the_build_architecture_and_never_blank_values() {
        let info = PlatformInfo::detect();
        assert_eq!(info.architecture(), std::env::consts::ARCH);
        for value in [info.os_name(), info.os_version(), info.hardware_model()]
            .into_iter()
            .flatten()
        {
            assert_eq!(value, value.trim());
            assert_ne!(value, "");
        }
    }
}

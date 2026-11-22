// SPDX-License-Identifier: GPL-3.0-or-later

//! Identity of a discovered device: its identifier, whether that identifier is stable, and the
//! merge of one unit reported both by a native driver and by an alternative driver.

use std::collections::HashMap;
use std::fmt;

use swr_core::{StandardState, StateReason};
use swr_sdr_hal::{DeviceDescriptor, DriverId};

/// Identifier of a device in the list, unique in the list and safe in a URL path segment.
///
/// - `<driver>:sn:<serial>` when the unit has a serial that no other unit of the same driver
///   reports: stable, the device keeps it on any port.
/// - `<driver>:path:<connection path>` otherwise (missing or repeated serial): not stable, it
///   changes when the unit is moved to another port.
///
/// - `<driver>:net:<source id>` for a remote source (task 280): stable, the source keeps it when
///   its host or port change.
///
/// Bytes other than ASCII letters, digits, `.`, `_` and `-` are percent-encoded.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(String);

impl DeviceId {
    fn by_serial(driver: DriverId, serial: &str) -> Self {
        Self(format!("{}:sn:{}", driver.as_str(), encode(serial)))
    }

    fn by_path(driver: DriverId, path: &str) -> Self {
        Self(format!("{}:path:{}", driver.as_str(), encode(path)))
    }

    /// The identifier of the remote source `source_id` served by `driver`.
    #[must_use]
    pub fn remote(driver: DriverId, source_id: &str) -> Self {
        Self(format!(
            "{}:{}:{}",
            driver.as_str(),
            swr_config::REMOTE_ID_KIND,
            encode(source_id)
        ))
    }

    /// Whether the identifier names a remote source.
    #[must_use]
    pub fn is_remote(&self) -> bool {
        crate::remote::is_remote_text(&self.0)
    }

    /// The identifier as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// An identifier read back from text (a configuration key, an API path): `None` unless it has
    /// the form `<driver>:sn:<text>`, `<driver>:path:<text>` or `<driver>:net:<source id>` of a
    /// known driver, with only the bytes an identifier contains.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (driver, rest) = text.split_once(':')?;
        DriverId::ALL.iter().find(|d| d.as_str() == driver)?;
        if crate::remote::is_remote_text(text) {
            return Some(Self(text.to_owned()));
        }
        let (kind, value) = rest.split_once(':')?;
        let valid = matches!(kind, "sn" | "path")
            && !value.is_empty()
            && value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'%'));
        valid.then(|| Self(text.to_owned()))
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Percent-encoding of every byte outside `[A-Za-z0-9._-]`.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(byte >> 4)]));
            out.push(char::from(HEX[usize::from(byte & 0x0f)]));
        }
    }
    out
}

/// One device of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceEntry {
    /// Identifier in the list.
    pub id: DeviceId,
    /// Manufacturer, model, serial, driver, connection path and simulated flag, as reported by
    /// the driver.
    pub descriptor: DeviceDescriptor,
    /// Whether the identifier survives moving the unit to another port (derived from a serial
    /// that is present and not repeated).
    pub stable_identifier: bool,
    /// Alternative drivers that also reported the unit; the entry's own driver handles it.
    pub alternative_drivers: Vec<DriverId>,
    /// For a remote source (task 280): the source and its reachability; `None` for a unit found
    /// by Discovery.
    pub remote: Option<RemoteListing>,
}

/// What the list says of a remote source (ADR-034 decision 3). Listing never opens a connection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteListing {
    /// Identifier of the source in `sdr.remoteSources`.
    pub source_id: String,
    /// Name of the source.
    pub name: String,
    /// State of the source's driver: `Available`, or `Unsupported` / `Not Implemented` when this
    /// build cannot open it (its Connect is then refused with the driver's code).
    pub driver_state: StandardState,
    /// `None` before any attempt and after one that answered; otherwise why the last attempt
    /// failed.
    pub unreachable: Option<StateReason>,
}

impl DeviceEntry {
    /// Whether the entry is a remote source.
    #[must_use]
    pub fn is_remote(&self) -> bool {
        self.remote.is_some()
    }
}

/// The serial as used for identity: trimmed, `None` when absent or blank.
fn serial_of(descriptor: &DeviceDescriptor) -> Option<&str> {
    descriptor
        .serial
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Identifies the units one driver reported in one scan. A serial repeated within the driver
/// gives every unit that has it a path identifier. Two units with the same identifier (the same
/// path reported twice) are kept once, the first.
pub(crate) fn identify(driver: DriverId, descriptors: Vec<DeviceDescriptor>) -> Vec<DeviceEntry> {
    let mut serial_count: HashMap<String, usize> = HashMap::new();
    for descriptor in &descriptors {
        if let Some(serial) = serial_of(descriptor) {
            *serial_count.entry(serial.to_owned()).or_default() += 1;
        }
    }
    let mut entries: Vec<DeviceEntry> = Vec::with_capacity(descriptors.len());
    for descriptor in descriptors {
        let unique_serial = serial_of(&descriptor)
            .filter(|serial| serial_count.get(*serial).copied() == Some(1))
            .map(str::to_owned);
        let (id, stable) = match unique_serial {
            Some(serial) => (DeviceId::by_serial(driver, &serial), true),
            None => (DeviceId::by_path(driver, &descriptor.path), false),
        };
        if entries.iter().any(|e| e.id == id) {
            continue;
        }
        entries.push(DeviceEntry {
            id,
            descriptor,
            stable_identifier: stable,
            alternative_drivers: Vec::new(),
            remote: None,
        });
    }
    entries
}

/// Merges the units reported both by a native driver and by an alternative driver: the native
/// entry stays and records the alternative driver. Two entries are the same unit when both have
/// a stable identifier, neither is simulated and their serials are equal ignoring ASCII case.
pub(crate) fn merge_alternatives(
    entries: Vec<DeviceEntry>,
    is_alternative: impl Fn(DriverId) -> bool,
) -> Vec<DeviceEntry> {
    let (alternatives, mut kept): (Vec<_>, Vec<_>) = entries
        .into_iter()
        .partition(|e| is_alternative(e.descriptor.driver));
    for alternative in alternatives {
        let serial = serial_of(&alternative.descriptor)
            .filter(|_| alternative.stable_identifier && !alternative.descriptor.simulated);
        let native = serial.and_then(|serial| {
            kept.iter_mut().find(|e| {
                e.stable_identifier
                    && !e.descriptor.simulated
                    && !is_alternative(e.descriptor.driver)
                    && serial_of(&e.descriptor).is_some_and(|s| s.eq_ignore_ascii_case(serial))
            })
        });
        match native {
            Some(native) => {
                let driver = alternative.descriptor.driver;
                if !native.alternative_drivers.contains(&driver) {
                    native.alternative_drivers.push(driver);
                }
            }
            None => kept.push(alternative),
        }
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_read_back_from_text_only_in_their_own_form() {
        let id = identify(
            DriverId::RtlSdr,
            vec![unit(DriverId::RtlSdr, None, "usb:1-2")],
        )
        .remove(0)
        .id;
        assert_eq!(DeviceId::parse(id.as_str()), Some(id));
        assert!(DeviceId::parse("simulated:sn:SIM-demo").is_some());
        assert_eq!(DeviceId::parse("nodriver:sn:A1"), None);
        assert_eq!(DeviceId::parse("rtlsdr:serial:A1"), None);
        assert_eq!(DeviceId::parse("rtlsdr:sn:"), None);
        assert_eq!(DeviceId::parse("rtlsdr:sn:a b"), None);
        assert_eq!(DeviceId::parse("rtlsdr"), None);
    }

    fn unit(driver: DriverId, serial: Option<&str>, path: &str) -> DeviceDescriptor {
        DeviceDescriptor {
            driver,
            manufacturer: "Maker".to_owned(),
            model: "Model".to_owned(),
            serial: serial.map(str::to_owned),
            path: path.to_owned(),
            simulated: false,
        }
    }

    #[test]
    fn identifiers_are_encoded_for_a_url_segment() {
        assert_eq!(encode("AB-12_x.y"), "AB-12_x.y");
        assert_eq!(encode("usb:1-1.2/3 é"), "usb%3A1-1.2%2F3%20%C3%A9");
        let id = DeviceId::by_serial(DriverId::RtlSdr, "00000001");
        assert_eq!(id.as_str(), "rtlsdr:sn:00000001");
        assert_eq!(id.to_string(), id.as_str());
    }

    #[test]
    fn unique_serials_are_stable_and_missing_or_repeated_ones_are_not() {
        let entries = identify(
            DriverId::RtlSdr,
            vec![
                unit(DriverId::RtlSdr, Some("A1"), "usb:1"),
                unit(DriverId::RtlSdr, Some("dup"), "usb:2"),
                unit(DriverId::RtlSdr, Some(" dup "), "usb:3"),
                unit(DriverId::RtlSdr, None, "usb:4"),
                unit(DriverId::RtlSdr, Some("  "), "usb:5"),
                unit(DriverId::RtlSdr, None, "usb:4"),
            ],
        );
        let ids: Vec<_> = entries
            .iter()
            .map(|e| (e.id.as_str(), e.stable_identifier))
            .collect();
        assert_eq!(
            ids,
            [
                ("rtlsdr:sn:A1", true),
                ("rtlsdr:path:usb%3A2", false),
                ("rtlsdr:path:usb%3A3", false),
                ("rtlsdr:path:usb%3A4", false),
                ("rtlsdr:path:usb%3A5", false),
            ]
        );
    }

    #[test]
    fn the_native_driver_keeps_a_unit_the_alternative_also_reports() {
        let mut entries = identify(
            DriverId::RtlSdr,
            vec![unit(DriverId::RtlSdr, Some("abc"), "usb:1")],
        );
        entries.extend(identify(
            DriverId::SoapySdr,
            vec![
                unit(DriverId::SoapySdr, Some("ABC"), "soapy:0"),
                unit(DriverId::SoapySdr, Some("other"), "soapy:1"),
                unit(DriverId::SoapySdr, None, "soapy:2"),
            ],
        ));
        let merged = merge_alternatives(entries, |d| d == DriverId::SoapySdr);
        assert_eq!(merged.len(), 3);
        assert_eq!(merged[0].id.as_str(), "rtlsdr:sn:abc");
        assert_eq!(merged[0].alternative_drivers, [DriverId::SoapySdr]);
        assert!(
            merged[1..]
                .iter()
                .all(|e| e.descriptor.driver == DriverId::SoapySdr)
        );
    }

    #[test]
    fn simulated_units_are_never_merged() {
        let mut native = unit(DriverId::RtlSdr, Some("s"), "usb:1");
        native.simulated = true;
        let mut entries = identify(DriverId::RtlSdr, vec![native]);
        entries.extend(identify(
            DriverId::SoapySdr,
            vec![unit(DriverId::SoapySdr, Some("s"), "soapy:0")],
        ));
        assert_eq!(
            merge_alternatives(entries, |d| d == DriverId::SoapySdr).len(),
            2
        );
    }
}

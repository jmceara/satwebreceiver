// SPDX-License-Identifier: GPL-3.0-or-later

//! Identity of a unit from the arguments the enumeration reports: which units are listed, their
//! connection path and their descriptor.

use crate::contract::DeviceDescriptor;
use crate::registry::DriverId;

use super::library::Args;

/// Most units taken from one enumeration.
pub(crate) const MAX_UNITS: usize = 64;
/// Longest text of a descriptor, in characters.
const MAX_TEXT: usize = 128;

/// Prefix of the connection path.
const PATH_PREFIX: &str = "driver=";

/// Modules whose results are not receivers of this machine: `null` is the library's empty device;
/// `remote` lists servers of the network, which are configured and never discovered (ADR-034).
const IGNORED_MODULES: [&str; 2] = ["null", "remote"];

/// Arguments left out of the path of a unit without serial number: they are texts for the operator
/// or change with the state of the unit (SoapyRTLSDR gives `tuner=unavailable` for a busy unit).
const VOLATILE_KEYS: [&str; 3] = ["driver", "label", "tuner"];

fn value<'a>(args: &'a Args, key: &str) -> Option<&'a str> {
    args.get(key).map(|v| v.trim()).filter(|v| !v.is_empty())
}

fn bounded(text: &str) -> String {
    text.chars().take(MAX_TEXT).collect()
}

/// Connection path of a unit: its module and serial number, or without a serial number every
/// argument that identifies it.
pub(crate) fn path_of(args: &Args) -> String {
    let mut path = format!("{PATH_PREFIX}{}", value(args, "driver").unwrap_or_default());
    if let Some(serial) = value(args, "serial") {
        path.push_str(",serial=");
        path.push_str(serial);
        return path;
    }
    for (key, value) in args {
        if !VOLATILE_KEYS.contains(&key.as_str()) && !value.trim().is_empty() {
            path.push(',');
            path.push_str(key);
            path.push('=');
            path.push_str(value.trim());
        }
    }
    path
}

/// Serial number in the form the native driver of the same unit reports, so that the device
/// manager recognizes the unit: SoapyAirspy prints the 64-bit serial without its leading zeros.
fn serial_of(args: &Args) -> Option<String> {
    let serial = value(args, "serial")?;
    if value(args, "driver") == Some("airspy")
        && let Ok(number) = u64::from_str_radix(serial, 16)
    {
        return Some(format!("{number:016X}"));
    }
    Some(bounded(serial))
}

/// Descriptor of a unit, from the texts its module reports and nothing else.
pub(crate) fn descriptor_of(args: &Args) -> DeviceDescriptor {
    let module = value(args, "driver").unwrap_or("unknown");
    DeviceDescriptor {
        driver: DriverId::SoapySdr,
        manufacturer: value(args, "manufacturer").map_or_else(
            || bounded(&format!("Not reported (SoapySDR module {module})")),
            bounded,
        ),
        model: ["product", "label", "device"]
            .iter()
            .find_map(|key| value(args, key))
            .map_or_else(|| bounded(module), bounded),
        serial: serial_of(args),
        path: path_of(args),
        simulated: false,
    }
}

/// The units of an enumeration the driver lists. Two results with one path cannot be told apart
/// (two units of a module with one serial number): the first is listed.
pub(crate) fn listed(found: Vec<Args>) -> Vec<Args> {
    let mut units: Vec<Args> = Vec::new();
    for args in found {
        let Some(module) = value(&args, "driver") else {
            continue;
        };
        if IGNORED_MODULES.contains(&module) || units.iter().any(|u| path_of(u) == path_of(&args)) {
            continue;
        }
        units.push(args);
        if units.len() == MAX_UNITS {
            break;
        }
    }
    units
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(pairs: &[(&str, &str)]) -> Args {
        pairs
            .iter()
            .map(|&(k, v)| (k.to_owned(), v.to_owned()))
            .collect()
    }

    #[test]
    fn the_descriptor_holds_what_the_module_reports() {
        // Arguments of SoapyRTLSDR (`Registration.cpp`).
        let rtl = args(&[
            ("driver", "rtlsdr"),
            ("label", "Generic RTL2832U OEM :: 00000020"),
            ("manufacturer", "RTLSDRBlog"),
            ("product", "Blog V3"),
            ("serial", "00000020"),
            ("tuner", "Rafael Micro R820T"),
        ]);
        let unit = descriptor_of(&rtl);
        assert_eq!(unit.driver, DriverId::SoapySdr);
        assert_eq!(unit.manufacturer, "RTLSDRBlog");
        assert_eq!(unit.model, "Blog V3");
        assert_eq!(unit.serial.as_deref(), Some("00000020"));
        assert_eq!(unit.path, "driver=rtlsdr,serial=00000020");
        assert!(!unit.simulated);

        let bare = descriptor_of(&args(&[("driver", "thing"), ("serial", " ")]));
        assert_eq!(bare.manufacturer, "Not reported (SoapySDR module thing)");
        assert_eq!(bare.model, "thing");
        assert_eq!(bare.serial, None);
    }

    #[test]
    fn an_airspy_serial_has_the_form_of_the_native_driver() {
        let unit = descriptor_of(&args(&[
            ("driver", "airspy"),
            ("label", "AirSpy One [4464c83833444f]"),
            ("serial", "4464c83833444f"),
        ]));
        assert_eq!(unit.serial.as_deref(), Some("004464C83833444F"));
        assert_eq!(unit.model, "AirSpy One [4464c83833444f]");
        // The path keeps the argument as reported.
        assert_eq!(unit.path, "driver=airspy,serial=4464c83833444f");
    }

    #[test]
    fn a_path_without_serial_ignores_what_changes_with_the_state() {
        let free = args(&[
            ("driver", "rtlsdr"),
            ("label", "a"),
            ("product", "RTL2838"),
            ("tuner", "R820T"),
        ]);
        let mut busy = free.clone();
        busy.insert("tuner".into(), "unavailable".into());
        assert_eq!(path_of(&free), "driver=rtlsdr,product=RTL2838");
        assert_eq!(path_of(&free), path_of(&busy));
    }

    #[test]
    fn network_servers_the_null_device_and_repetitions_are_not_listed() {
        let unit = args(&[("driver", "hackrf"), ("serial", "1")]);
        let found = vec![
            args(&[("driver", "remote"), ("remote", "tcp://10.0.0.1:55132")]),
            args(&[("driver", "null"), ("type", "null")]),
            args(&[("serial", "no module")]),
            unit.clone(),
            unit.clone(),
        ];
        assert_eq!(listed(found), vec![unit]);
        let many = (0..100)
            .map(|k| args(&[("driver", "x"), ("serial", &k.to_string())]))
            .collect();
        assert_eq!(listed(many).len(), MAX_UNITS);
    }
}

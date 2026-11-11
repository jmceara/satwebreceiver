// SPDX-License-Identifier: GPL-3.0-or-later

//! CPU temperature and the Raspberry Pi throttling flag.
//!
//! Only local files are read (`/sys`), never an external command. On Linux the thermal zones
//! (the `SoC` of a Raspberry Pi, `x86_pkg_temp` on `x86_64`) come first and the `hwmon` devices
//! (`coretemp`, `k10temp`) second. Where no sensor is found, and always on Windows (no standard
//! API gives a temperature without elevated privileges), the measurement is `unavailable`:
//! a temperature is never invented.

use std::io::Read;
use std::path::{Path, PathBuf};

use crate::source::{
    IntervalGroup, MeasurementSource, MeasurementSpec, Reading, SourceFailure, Value,
};

/// Name of the CPU (`SoC`) temperature, degrees Celsius.
pub const TEMPERATURE_CPU: &str = "temperature.cpu_celsius";
/// Name of the throttling flag: `1` while the firmware reports under-voltage, a capped frequency,
/// throttling or the soft temperature limit; `0` otherwise. Only the Raspberry Pi firmware
/// provides it.
pub const TEMPERATURE_THROTTLED: &str = "temperature.throttled";

/// Smallest plausible CPU temperature, Celsius; a reading outside the range is a faulty sensor.
const MIN_PLAUSIBLE: f64 = -40.0;
/// Largest plausible CPU temperature, Celsius.
const MAX_PLAUSIBLE: f64 = 150.0;
/// Most bytes read from one file.
const MAX_FILE_BYTES: u64 = 4096;

const THERMAL_ROOT: &str = "/sys/class/thermal";
const HWMON_ROOT: &str = "/sys/class/hwmon";
const THROTTLED_FILE: &str = "/sys/devices/platform/soc/soc:firmware/get_throttled";

/// Thermal zone types that describe the processor, best first.
const ZONE_TYPES: [&str; 6] = [
    "cpu-thermal",
    "cpu_thermal",
    "x86_pkg_temp",
    "soc-thermal",
    "soc_thermal",
    "k10temp",
];

/// `hwmon` device names that describe the processor, best first, with the label of the sensor to
/// prefer (`None`: the first `temp*_input`).
const HWMON_NAMES: [(&str, Option<&str>); 4] = [
    ("coretemp", Some("Package id 0")),
    ("k10temp", Some("Tctl")),
    ("zenpower", Some("Tdie")),
    ("cpu_thermal", None),
];

/// Bits of the firmware throttling word that mean "now": under-voltage, frequency capped,
/// throttled, soft temperature limit.
const THROTTLED_NOW: u32 = 0xF;

/// The files the temperature is read from; tests give recorded ones.
pub trait ThermalFs: Send {
    /// The text of a file, `None` when it does not exist or cannot be read.
    fn read(&self, path: &Path) -> Option<String>;
    /// The entries of a directory, sorted by name; empty when it cannot be read.
    fn list(&self, dir: &Path) -> Vec<PathBuf>;
}

/// The real `/sys`. Reads nothing on other systems than Linux.
#[derive(Debug, Clone, Copy, Default)]
pub struct LinuxThermal;

impl ThermalFs for LinuxThermal {
    fn read(&self, path: &Path) -> Option<String> {
        if !cfg!(target_os = "linux") {
            return None;
        }
        let file = std::fs::File::open(path).ok()?;
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES).read_to_end(&mut bytes).ok()?;
        String::from_utf8(bytes).ok()
    }

    fn list(&self, dir: &Path) -> Vec<PathBuf> {
        if !cfg!(target_os = "linux") {
            return Vec::new();
        }
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .map(|entries| entries.filter_map(|e| e.ok().map(|e| e.path())).collect())
            .unwrap_or_default();
        entries.sort();
        entries
    }
}

/// A temperature in thousandths of a degree Celsius, as the kernel writes it (`54932`), to degrees.
/// `None` for text that is not a whole number or a value outside the plausible range.
#[must_use]
pub fn parse_millidegrees(text: &str) -> Option<f64> {
    let milli: i64 = text.trim().parse().ok()?;
    #[allow(clippy::cast_precision_loss)]
    let celsius = milli as f64 / 1000.0;
    (MIN_PLAUSIBLE..=MAX_PLAUSIBLE)
        .contains(&celsius)
        .then_some(celsius)
}

/// The firmware throttling word (`0x50005` or `50005`, hexadecimal) as the flag: `Some(true)` when
/// a "now" bit is set.
#[must_use]
pub fn parse_throttled(text: &str) -> Option<bool> {
    let text = text.trim();
    let digits = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    let word = u32::from_str_radix(digits, 16).ok()?;
    Some(word & THROTTLED_NOW != 0)
}

fn file_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
}

fn text(fs: &dyn ThermalFs, path: &Path) -> Option<String> {
    fs.read(path).map(|t| t.trim().to_owned())
}

fn zone_temperature(fs: &dyn ThermalFs) -> Option<f64> {
    let zones: Vec<(String, f64)> = fs
        .list(Path::new(THERMAL_ROOT))
        .into_iter()
        .filter(|zone| file_name(zone).starts_with("thermal_zone"))
        .filter_map(|zone| {
            let kind = text(fs, &zone.join("type"))?;
            let celsius = parse_millidegrees(&fs.read(&zone.join("temp"))?)?;
            Some((kind, celsius))
        })
        .collect();
    ZONE_TYPES
        .iter()
        .find_map(|kind| zones.iter().find(|(zone, _)| zone == kind))
        .map(|(_, celsius)| *celsius)
}

fn hwmon_temperature(fs: &dyn ThermalFs) -> Option<f64> {
    let devices: Vec<(String, PathBuf)> = fs
        .list(Path::new(HWMON_ROOT))
        .into_iter()
        .filter(|dir| file_name(dir).starts_with("hwmon"))
        .filter_map(|dir| Some((text(fs, &dir.join("name"))?, dir)))
        .collect();
    HWMON_NAMES.iter().find_map(|(name, label)| {
        let (_, dir) = devices.iter().find(|(device, _)| device == name)?;
        let inputs: Vec<PathBuf> = fs
            .list(dir)
            .into_iter()
            .filter(|f| {
                let n = file_name(f);
                n.starts_with("temp") && n.ends_with("_input")
            })
            .collect();
        let preferred = label.and_then(|wanted| {
            inputs.iter().find(|input| {
                let name = file_name(input).replace("_input", "_label");
                text(fs, &dir.join(name)).as_deref() == Some(wanted)
            })
        });
        preferred
            .or_else(|| inputs.first())
            .and_then(|input| parse_millidegrees(&fs.read(input)?))
    })
}

/// The CPU temperature in degrees Celsius, `None` when no known sensor answers.
#[must_use]
pub fn cpu_temperature(fs: &dyn ThermalFs) -> Option<f64> {
    zone_temperature(fs).or_else(|| hwmon_temperature(fs))
}

/// The temperature source.
pub struct TemperatureSource {
    fs: Box<dyn ThermalFs>,
    thresholds: (f64, f64),
}

impl TemperatureSource {
    /// A source over `fs`; `thresholds` are the warning and error temperatures, Celsius.
    #[must_use]
    pub fn new(fs: Box<dyn ThermalFs>, thresholds: (f64, f64)) -> Self {
        Self { fs, thresholds }
    }
}

impl MeasurementSource for TemperatureSource {
    fn id(&self) -> &'static str {
        "temperature"
    }

    fn group(&self) -> IntervalGroup {
        IntervalGroup::Fast
    }

    fn specs(&self) -> Vec<MeasurementSpec> {
        vec![
            MeasurementSpec::new(TEMPERATURE_CPU, "celsius", true)
                .with_thresholds(self.thresholds.0, self.thresholds.1),
            MeasurementSpec::new(TEMPERATURE_THROTTLED, "flag", false),
        ]
    }

    /// An absent sensor is not a failure: the readings are `unavailable`.
    fn sample(&mut self) -> Result<Vec<Reading>, SourceFailure> {
        let cpu = cpu_temperature(self.fs.as_ref()).map_or_else(
            || Reading::unavailable(TEMPERATURE_CPU),
            |celsius| Reading::measured(TEMPERATURE_CPU, Value::Number(celsius)),
        );
        let throttled = self
            .fs
            .read(Path::new(THROTTLED_FILE))
            .and_then(|word| parse_throttled(&word))
            .map_or_else(
                || Reading::unavailable(TEMPERATURE_THROTTLED),
                |now| Reading::measured(TEMPERATURE_THROTTLED, Value::Integer(u64::from(now))),
            );
        let readings = vec![cpu, throttled];
        Ok(readings)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::Provenance;
    use std::collections::BTreeMap;

    /// Recorded files of a computer.
    #[derive(Default)]
    struct Recorded(BTreeMap<String, String>);

    impl Recorded {
        fn with(mut self, path: &str, content: &str) -> Self {
            self.0.insert(path.to_owned(), content.to_owned());
            self
        }
    }

    impl ThermalFs for Recorded {
        fn read(&self, path: &Path) -> Option<String> {
            self.0
                .get(path.to_str()?.replace('\\', "/").as_str())
                .cloned()
        }
        fn list(&self, dir: &Path) -> Vec<PathBuf> {
            let prefix = format!("{}/", dir.to_str().unwrap().replace('\\', "/"));
            let mut names: Vec<String> = self
                .0
                .keys()
                .filter_map(|key| key.strip_prefix(&prefix))
                .filter_map(|rest| rest.split('/').next())
                .map(str::to_owned)
                .collect();
            names.dedup();
            names.into_iter().map(|n| dir.join(n)).collect()
        }
    }

    fn raspberry_pi(temp: &str) -> Recorded {
        Recorded::default()
            .with("/sys/class/thermal/thermal_zone0/type", "cpu-thermal\n")
            .with("/sys/class/thermal/thermal_zone0/temp", temp)
    }

    fn x86_64() -> Recorded {
        Recorded::default()
            .with("/sys/class/thermal/thermal_zone0/type", "acpitz\n")
            .with("/sys/class/thermal/thermal_zone0/temp", "27800\n")
            .with("/sys/class/thermal/thermal_zone1/type", "x86_pkg_temp\n")
            .with("/sys/class/thermal/thermal_zone1/temp", "47000\n")
    }

    #[test]
    fn parses_kernel_millidegrees() {
        assert_eq!(parse_millidegrees("54932\n"), Some(54.932));
        assert_eq!(parse_millidegrees(" 0 "), Some(0.0));
        assert_eq!(parse_millidegrees("-5000"), Some(-5.0));
    }

    #[test]
    fn refuses_text_that_is_not_a_temperature_and_implausible_values() {
        for bad in ["", "hot", "54.9", "999999", "-80000", "0x10"] {
            assert_eq!(parse_millidegrees(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn parses_the_firmware_throttling_word() {
        assert_eq!(parse_throttled("0\n"), Some(false));
        assert_eq!(parse_throttled("0x0"), Some(false));
        // Bits 16 and 18 set (it happened, not now): no flag.
        assert_eq!(parse_throttled("0x50000"), Some(false));
        // Under-voltage now.
        assert_eq!(parse_throttled("0x50005"), Some(true));
        assert_eq!(parse_throttled("8"), Some(true));
        assert_eq!(parse_throttled("zz"), None);
        assert_eq!(parse_throttled(""), None);
    }

    #[test]
    fn reads_the_soc_of_each_raspberry_pi_generation() {
        // Recorded values of a Raspberry Pi 3, 4 and 5 under light load.
        for (temp, expected) in [("48312\n", 48.312), ("52127\n", 52.127), ("61450\n", 61.45)] {
            assert_eq!(cpu_temperature(&raspberry_pi(temp)), Some(expected));
        }
    }

    #[test]
    fn prefers_the_package_zone_over_the_acpi_zone_on_x86_64() {
        assert_eq!(cpu_temperature(&x86_64()), Some(47.0));
    }

    #[test]
    fn falls_back_to_the_package_sensor_of_coretemp() {
        let fs = Recorded::default()
            .with("/sys/class/hwmon/hwmon0/name", "nvme\n")
            .with("/sys/class/hwmon/hwmon0/temp1_input", "31850\n")
            .with("/sys/class/hwmon/hwmon2/name", "coretemp\n")
            .with("/sys/class/hwmon/hwmon2/temp1_label", "Package id 0\n")
            .with("/sys/class/hwmon/hwmon2/temp1_input", "58000\n")
            .with("/sys/class/hwmon/hwmon2/temp2_label", "Core 0\n")
            .with("/sys/class/hwmon/hwmon2/temp2_input", "55000\n");
        assert_eq!(cpu_temperature(&fs), Some(58.0));
    }

    #[test]
    fn k10temp_uses_the_control_temperature_and_a_nameless_label_the_first_input() {
        let amd = Recorded::default()
            .with("/sys/class/hwmon/hwmon1/name", "k10temp\n")
            .with("/sys/class/hwmon/hwmon1/temp1_label", "Tctl\n")
            .with("/sys/class/hwmon/hwmon1/temp1_input", "44125\n");
        assert_eq!(cpu_temperature(&amd), Some(44.125));
        let plain = Recorded::default()
            .with("/sys/class/hwmon/hwmon0/name", "cpu_thermal\n")
            .with("/sys/class/hwmon/hwmon0/temp1_input", "50000\n");
        assert_eq!(cpu_temperature(&plain), Some(50.0));
    }

    #[test]
    fn a_zone_that_is_not_the_processor_is_not_used() {
        let fs = Recorded::default()
            .with("/sys/class/thermal/thermal_zone0/type", "acpitz\n")
            .with("/sys/class/thermal/thermal_zone0/temp", "27800\n");
        assert_eq!(cpu_temperature(&fs), None);
    }

    #[test]
    fn a_missing_sensor_gives_none_and_an_implausible_one_is_ignored() {
        assert_eq!(cpu_temperature(&Recorded::default()), None);
        assert_eq!(cpu_temperature(&raspberry_pi("-274000\n")), None);
    }

    #[test]
    fn the_source_reports_measured_values_with_the_flag_and_the_thresholds() {
        let fs = raspberry_pi("71500\n").with(THROTTLED_FILE, "0x20002\n");
        let mut source = TemperatureSource::new(Box::new(fs), (70.0, 80.0));
        let readings = source.sample().unwrap();
        assert_eq!(readings[0].value, Some(Value::Number(71.5)));
        assert_eq!(readings[0].provenance, Provenance::Measured);
        // Bit 1 (frequency capped) is set now.
        assert_eq!(readings[1].value, Some(Value::Integer(1)));
        let specs = source.specs();
        let thresholds = specs[0].thresholds.unwrap();
        assert_eq!((thresholds.warning, thresholds.error), (70.0, 80.0));
        assert!(specs[1].thresholds.is_none());
    }

    #[test]
    fn without_sensors_every_reading_is_unavailable_and_it_is_not_a_failure() {
        let mut source = TemperatureSource::new(Box::new(Recorded::default()), (70.0, 80.0));
        let readings = source.sample().unwrap();
        assert!(readings.iter().all(|r| r.value.is_none()));
        assert!(
            readings
                .iter()
                .all(|r| r.provenance == Provenance::Unavailable)
        );
    }

    #[test]
    fn a_computer_without_the_pi_firmware_has_no_throttling_flag() {
        let mut source = TemperatureSource::new(Box::new(x86_64()), (75.0, 90.0));
        let readings = source.sample().unwrap();
        assert_eq!(readings[0].value, Some(Value::Number(47.0)));
        assert_eq!(readings[1].provenance, Provenance::Unavailable);
    }

    #[test]
    fn the_real_filesystem_answers_without_panicking() {
        // On Windows nothing is read; on Linux the result depends on the machine.
        let temperature = cpu_temperature(&LinuxThermal);
        if let Some(celsius) = temperature {
            assert!((MIN_PLAUSIBLE..=MAX_PLAUSIBLE).contains(&celsius));
        }
        if cfg!(not(target_os = "linux")) {
            assert_eq!(temperature, None);
        }
    }
}

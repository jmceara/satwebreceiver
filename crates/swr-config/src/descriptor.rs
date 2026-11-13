// SPDX-License-Identifier: GPL-3.0-or-later

//! Machine-readable metadata of every option, for validation (task 028) and the configuration
//! screen (task 034). Maintained beside the typed structures; a test fails when an option of the
//! document has no descriptor or a descriptor names no option.

use serde::Serialize;
use serde_json::Value;

use crate::schema::{
    InterfaceLanguage, LogLevel, MAX_DEVICE_ENTRIES, MAX_DEVICE_ID_BYTES, MAX_IDENTIFIER_BYTES,
    MAX_SATELLITE_ENTRIES, Settings,
};

/// Type of an option's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "type")]
pub enum FieldKind {
    /// `true` or `false`.
    Boolean,
    /// An integer.
    Integer,
    /// A file system path.
    Path,
    /// One of a fixed set of texts.
    Enumeration {
        /// The accepted texts.
        values: &'static [&'static str],
    },
    /// An IPv4 or IPv6 address.
    IpAddress,
    /// A list of networks in CIDR notation.
    NetworkList,
    /// A list of host names.
    HostNameList,
    /// Overrides of performance profile values: an object whose keys are profile parameters and
    /// whose values are numbers (or `true`/`false` for flags) inside each parameter's hard limits.
    /// The parameters, units and limits are those of `swr_core::Parameter`, reported with the
    /// profile by `GET /api/v1/system/platform`.
    ProfileOverrides,
    /// The active satellite profile per pipeline: an object whose keys are pipeline identifiers
    /// and whose values are satellite profile identifiers. Whether a profile exists is decided by
    /// `swr-satellite`.
    SatelliteSelection,
    /// Corrected transmission frequencies of satellite profiles: an object whose keys are
    /// `<profile id>/<transmission id>` and whose values are frequencies in hertz.
    SatelliteFrequencyOverrides,
    /// SDR device entries: an object whose keys are device identifiers and whose values are
    /// objects (`connectAtStartup`, `reconnect`, `settings`, `biasTee`, `recordAtStartup`); shape
    /// and limits in
    /// `docs/operations/configuration.md`. Written by the device manager as settings are applied.
    SdrDevices,
    /// Raw IQ files declared for playback (task 198): an object whose keys are file names and
    /// whose values are objects (`path`, `format`, `sampleRate`, `frequencyHz`); shape and limits
    /// in `docs/operations/configuration.md`.
    SdrPlaybackFiles,
    /// Pipeline instances (task 074): an object whose keys are instance names and whose values
    /// are objects (`plugin`, `pipeline`, `source`, `satellite`, `parameters`, `autostart`); shape
    /// and limits in `docs/operations/configuration.md`.
    PipelineInstances,
}

impl FieldKind {
    /// Whether the value is an object edited as a whole (its keys are data, not options).
    #[must_use]
    pub const fn is_map(self) -> bool {
        matches!(
            self,
            Self::ProfileOverrides
                | Self::SatelliteSelection
                | Self::SatelliteFrequencyOverrides
                | Self::SdrDevices
                | Self::SdrPlaybackFiles
                | Self::PipelineInstances
        )
    }
}

/// Metadata of one option.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldDescriptor {
    /// Key, `section.option`.
    pub key: &'static str,
    /// Value type.
    pub kind: FieldKind,
    /// Default value, as written in the file.
    pub default: Value,
    /// Smallest accepted number, for numbers.
    pub minimum: Option<i64>,
    /// Largest accepted number, for numbers.
    pub maximum: Option<i64>,
    /// Longest accepted text (or list item), in bytes.
    pub max_length: Option<usize>,
    /// Most entries accepted, for lists.
    pub max_items: Option<usize>,
    /// Unit of a number, when it has one.
    pub unit: Option<&'static str>,
    /// A change is stored at once but takes effect only after a restart.
    pub restart_required: bool,
    /// A change can interrupt or alter an ongoing reception.
    pub affects_reception: bool,
    /// Environment variable that overrides the option, if any.
    pub environment: Option<&'static str>,
    /// Translation key of the operator-facing description.
    pub description_key: &'static str,
    /// The value is a secret: it is never sent to the interface, which only learns whether it is
    /// set. No option is secret yet; the flag is the mechanism the first one (task 116) uses.
    pub secret: bool,
}

/// The static part of a descriptor; the default is read from [`Settings::default`].
struct Spec {
    key: &'static str,
    kind: FieldKind,
    minimum: Option<i64>,
    maximum: Option<i64>,
    max_length: Option<usize>,
    max_items: Option<usize>,
    unit: Option<&'static str>,
    restart_required: bool,
    affects_reception: bool,
    environment: Option<&'static str>,
    description_key: &'static str,
    secret: bool,
}

impl Spec {
    const fn new(key: &'static str, kind: FieldKind, description_key: &'static str) -> Self {
        Self {
            key,
            kind,
            minimum: None,
            maximum: None,
            max_length: None,
            max_items: None,
            unit: None,
            // Every option consumed so far is read once at startup.
            restart_required: true,
            affects_reception: false,
            environment: None,
            description_key,
            secret: false,
        }
    }
}

/// Longest path accepted, in bytes.
pub(crate) const MAX_PATH_BYTES: usize = 4096;
/// Most entries accepted in a list option.
pub(crate) const MAX_LIST_ENTRIES: usize = 64;
/// Longest host name accepted, in bytes.
pub(crate) const MAX_HOST_BYTES: usize = 253;

const SPECS: &[Spec] = &[
    Spec {
        max_length: Some(MAX_PATH_BYTES),
        environment: Some(crate::env_names::DATA_DIR),
        ..Spec::new("general.dataDir", FieldKind::Path, "config.general.dataDir")
    },
    Spec {
        environment: Some(crate::env_names::LOG_LEVEL),
        ..Spec::new(
            "general.logLevel",
            FieldKind::Enumeration {
                values: &LogLevel::NAMES,
            },
            "config.general.logLevel",
        )
    },
    Spec {
        // Applied at once: the interface reads it from the server and switches language.
        restart_required: false,
        ..Spec::new(
            "interface.language",
            FieldKind::Enumeration {
                values: &InterfaceLanguage::NAMES,
            },
            "config.interface.language",
        )
    },
    Spec {
        environment: Some(crate::env_names::LISTEN_ADDRESS),
        ..Spec::new(
            "network.listenAddress",
            FieldKind::IpAddress,
            "config.network.listenAddress",
        )
    },
    Spec {
        minimum: Some(1),
        maximum: Some(65535),
        environment: Some(crate::env_names::PORT),
        ..Spec::new("network.port", FieldKind::Integer, "config.network.port")
    },
    Spec {
        environment: Some(crate::env_names::ALLOW_UNAUTHENTICATED_REMOTE),
        ..Spec::new(
            "network.allowUnauthenticatedRemote",
            FieldKind::Boolean,
            "config.network.allowUnauthenticatedRemote",
        )
    },
    Spec {
        max_items: Some(MAX_LIST_ENTRIES),
        environment: Some(crate::env_names::ALLOWED_CLIENT_NETWORKS),
        ..Spec::new(
            "network.allowedClientNetworks",
            FieldKind::NetworkList,
            "config.network.allowedClientNetworks",
        )
    },
    Spec {
        max_items: Some(MAX_LIST_ENTRIES),
        max_length: Some(MAX_HOST_BYTES),
        environment: Some(crate::env_names::ALLOWED_HOSTS),
        ..Spec::new(
            "network.allowedHosts",
            FieldKind::HostNameList,
            "config.network.allowedHosts",
        )
    },
    Spec {
        environment: Some(crate::env_names::PROFILE_OVERRIDES),
        // Buffer, queue and thread sizing of the acquisition and processing path.
        affects_reception: true,
        ..Spec::new(
            "processing.profileOverrides",
            FieldKind::ProfileOverrides,
            "config.processing.profileOverrides",
        )
    },
    Spec {
        // Read by the device manager when it starts. The limits are those of
        // `MIN_SCAN_INTERVAL_SECONDS` and `MAX_SCAN_INTERVAL_SECONDS` (checked by a test).
        minimum: Some(1),
        maximum: Some(60),
        unit: Some("s"),
        ..Spec::new(
            "sdr.scanIntervalSeconds",
            FieldKind::Integer,
            "config.sdr.scanIntervalSeconds",
        )
    },
    Spec {
        // Read by the device manager when it starts.
        ..Spec::new(
            "sdr.simulatedDevicesEnabled",
            FieldKind::Boolean,
            "config.sdr.simulatedDevicesEnabled",
        )
    },
    Spec {
        // Read by the device manager when it starts. The limits are those of
        // `MAX_CONNECTED_DEVICES` (checked by a test).
        minimum: Some(1),
        maximum: Some(8),
        ..Spec::new(
            "sdr.maxConnectedDevices",
            FieldKind::Integer,
            "config.sdr.maxConnectedDevices",
        )
    },
    Spec {
        // Read when a device connects; the device manager writes the applied settings here.
        restart_required: false,
        max_items: Some(MAX_DEVICE_ENTRIES),
        max_length: Some(MAX_DEVICE_ID_BYTES),
        // Settings and reconnection policy of the receivers.
        affects_reception: true,
        ..Spec::new("sdr.devices", FieldKind::SdrDevices, "config.sdr.devices")
    },
    Spec {
        // Read when the application starts; the instance manager writes the parameter values
        // changed from the interface.
        max_items: Some(crate::MAX_PIPELINE_INSTANCES),
        max_length: Some(crate::MAX_IDENTIFIER_BYTES),
        // Instances decide what is received.
        affects_reception: true,
        ..Spec::new(
            "pipelines.instances",
            FieldKind::PipelineInstances,
            "config.pipelines.instances",
        )
    },
    Spec {
        // Read when a pipeline instance is built: a change applies at its next start.
        restart_required: false,
        ..Spec::new(
            "plugins.goesHritStoreLritFiles",
            FieldKind::Boolean,
            "config.plugins.goesHritStoreLritFiles",
        )
    },
    Spec {
        // Read by the composition root when it starts (the file source is configured once).
        max_items: Some(crate::MAX_PLAYBACK_FILES),
        max_length: Some(crate::MAX_PLAYBACK_PATH_BYTES),
        ..Spec::new(
            "sdr.playbackFiles",
            FieldKind::SdrPlaybackFiles,
            "config.sdr.playbackFiles",
        )
    },
    Spec {
        // Read when a pipeline is assembled; the selection screen applies it at once.
        restart_required: false,
        max_items: Some(MAX_SATELLITE_ENTRIES),
        max_length: Some(MAX_IDENTIFIER_BYTES),
        // Changing the satellite of a running pipeline changes what is received.
        affects_reception: true,
        ..Spec::new(
            "satellites.selection",
            FieldKind::SatelliteSelection,
            "config.satellites.selection",
        )
    },
    Spec {
        restart_required: false,
        max_items: Some(MAX_SATELLITE_ENTRIES),
        minimum: Some(1_000_000),
        maximum: Some(40_000_000_000),
        unit: Some("Hz"),
        affects_reception: true,
        ..Spec::new(
            "satellites.frequencyOverrides",
            FieldKind::SatelliteFrequencyOverrides,
            "config.satellites.frequencyOverrides",
        )
    },
];

/// Descriptors of every option of the document, in schema order.
#[must_use]
pub fn fields() -> Vec<FieldDescriptor> {
    let defaults = Settings::default().to_value().unwrap_or(Value::Null);
    SPECS
        .iter()
        .map(|spec| FieldDescriptor {
            key: spec.key,
            kind: spec.kind,
            default: value_at(&defaults, spec.key)
                .cloned()
                .unwrap_or(Value::Null),
            minimum: spec.minimum,
            maximum: spec.maximum,
            max_length: spec.max_length,
            max_items: spec.max_items,
            unit: spec.unit,
            restart_required: spec.restart_required,
            affects_reception: spec.affects_reception,
            environment: spec.environment,
            description_key: spec.description_key,
            secret: spec.secret,
        })
        .collect()
}

/// Descriptor of the option with the given key.
#[must_use]
pub fn field(key: &str) -> Option<FieldDescriptor> {
    fields().into_iter().find(|field| field.key == key)
}

/// Value at a dotted key (`section.option`) of a document.
pub(crate) fn value_at<'a>(document: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.')
        .try_fold(document, |value, part| value.get(part))
}

/// Restart-required options whose value differs between two documents, in schema order.
pub(crate) fn restart_keys(effective: &Settings, stored: &Settings) -> Vec<&'static str> {
    let (Ok(effective), Ok(stored)) = (effective.to_value(), stored.to_value()) else {
        return Vec::new();
    };
    SPECS
        .iter()
        .filter(|spec| spec.restart_required)
        .filter(|spec| value_at(&effective, spec.key) != value_at(&stored, spec.key))
        .map(|spec| spec.key)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::SCHEMA_VERSION_KEY;

    /// Every option key of a document: the dotted path of each value that is not an object, and
    /// of the options whose value is an object.
    fn leaf_keys(prefix: &str, value: &Value, keys: &mut Vec<String>) {
        let object_option = fields().iter().any(|f| f.key == prefix && f.kind.is_map());
        match value {
            Value::Object(_) if object_option => keys.push(prefix.to_owned()),
            Value::Object(map) => {
                for (name, child) in map {
                    let key = if prefix.is_empty() {
                        name.clone()
                    } else {
                        format!("{prefix}.{name}")
                    };
                    leaf_keys(&key, child, keys);
                }
            }
            _ => keys.push(prefix.to_owned()),
        }
    }

    #[test]
    fn every_option_has_exactly_one_descriptor_and_every_descriptor_an_option() {
        let document = Settings::default().to_value().unwrap();
        let mut options = Vec::new();
        leaf_keys("", &document, &mut options);
        options.retain(|key| key != SCHEMA_VERSION_KEY);
        let described: Vec<&str> = fields().iter().map(|f| f.key).collect();
        for option in &options {
            assert_eq!(
                described.iter().filter(|k| *k == option).count(),
                1,
                "option `{option}` needs exactly one descriptor"
            );
        }
        for key in &described {
            assert!(
                options.iter().any(|o| o == key),
                "descriptor `{key}` names no option"
            );
        }
    }

    #[test]
    fn descriptors_carry_defaults_limits_flags_and_description_keys() {
        for field in fields() {
            assert_ne!(field.default, Value::Null, "{}", field.key);
            assert_eq!(field.description_key, format!("config.{}", field.key));
            // Only the file sets the language, the satellite, pipeline, SDR and plugin options: no
            // environment variable.
            assert!(
                field
                    .environment
                    .is_some_and(|e| e.starts_with(crate::ENV_PREFIX))
                    || field.key == "interface.language"
                    || field.key.starts_with("satellites.")
                    || field.key.starts_with("sdr.")
                    || field.key.starts_with("pipelines.")
                    || field.key.starts_with("plugins.")
            );
            assert!(!field.secret, "{}", field.key);
        }
        let port = field("network.port").unwrap();
        assert_eq!(port.default, Value::from(crate::DEFAULT_PORT));
        assert_eq!((port.minimum, port.maximum), (Some(1), Some(65535)));
        assert!(port.restart_required);
        assert!(!port.affects_reception);
        let overrides = field("processing.profileOverrides").unwrap();
        assert_eq!(overrides.default, serde_json::json!({}));
        assert!(overrides.restart_required);
        assert!(overrides.affects_reception);
        assert_eq!(field("network.listenAddress").unwrap().default, "127.0.0.1");
        assert_eq!(
            field("network.allowUnauthenticatedRemote").unwrap().default,
            false
        );
        let interval = field("sdr.scanIntervalSeconds").unwrap();
        assert_eq!(interval.default, Value::from(3));
        assert_eq!(
            (interval.minimum, interval.maximum),
            (
                i64::try_from(crate::MIN_SCAN_INTERVAL_SECONDS).ok(),
                i64::try_from(crate::MAX_SCAN_INTERVAL_SECONDS).ok()
            )
        );
        assert_eq!(interval.unit, Some("s"));
        assert_eq!(field("sdr.simulatedDevicesEnabled").unwrap().default, false);
        let limit = field("sdr.maxConnectedDevices").unwrap();
        assert_eq!(
            limit.default,
            Value::from(crate::DEFAULT_MAX_CONNECTED_DEVICES)
        );
        assert_eq!(
            limit.maximum,
            i64::try_from(crate::MAX_CONNECTED_DEVICES).ok()
        );
        let devices = field("sdr.devices").unwrap();
        assert_eq!(devices.default, serde_json::json!({}));
        assert!(!devices.restart_required);
        assert_eq!(devices.max_items, Some(crate::MAX_DEVICE_ENTRIES));
        let files = field("sdr.playbackFiles").unwrap();
        assert_eq!(files.default, serde_json::json!({}));
        assert!(files.restart_required);
        assert_eq!(files.max_items, Some(crate::MAX_PLAYBACK_FILES));
        assert!(files.kind.is_map());
        assert!(field("nonexistent.key").is_none());
    }

    #[test]
    fn descriptors_serialize_for_the_interface() {
        let text = serde_json::to_string(&field("general.logLevel").unwrap()).unwrap();
        assert!(text.contains(r#""kind":{"type":"enumeration","values":["error","warning","information","debug","trace"]}"#), "{text}");
        assert!(text.contains(r#""restartRequired":true"#));
        assert!(text.contains(r#""affectsReception":false"#));
    }

    #[test]
    fn restart_keys_list_the_changed_restart_options() {
        let startup = Settings::default();
        let mut stored = startup.clone();
        assert_eq!(restart_keys(&startup, &stored), Vec::<&str>::new());
        stored.network.port = 1;
        stored.general.log_level = LogLevel::Debug;
        assert_eq!(
            restart_keys(&startup, &stored),
            ["general.logLevel", "network.port"]
        );
    }
}

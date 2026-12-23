# swr-alert

Alert Engine (`crates/swr-alert`), layer 3 ([modules.md](../architecture/modules.md)). Design:
[ADR-039](../architecture/decisions/ADR-039-alert-subsystem.md).

## Purpose and state

Holds the rule model the evaluation reads. State `Not Implemented`: task 311 delivered the rule types and the
configuration section; the evaluation (312), the history and the wiring (313, 314), the API (315), the interface
(316, 317) and the external channels (318–321) are pending. The crate is not in the module list of the application
until it is wired.

## Layer and allowed dependencies

Layer 3: `swr-core` and `swr-config`. Enforced by `crates/app/tests/dependency_direction.rs`. No thread, file,
database or network in this crate.

## Contract

| Item | Description |
|---|---|
| `Rule { id, source, trigger, hold, severity }` | An enabled rule; `hold` is the time the trigger must last before it fires |
| `Trigger` | `Active`, `Occurs`, `Above(f64)`, `Below(f64)`, `Absent(Duration)`: the condition joined with its threshold |
| `Rule::from_config(id, &AlertRule)` | `None` for a rule without the threshold it needs (the validation refuses such a document) |
| `enabled_rules(&Alerts)` | The enabled rules of the section, by identifier |
| `AlertSource`, `AlertCondition`, `AlertSeverity` | Re-exported from `swr-config`, which owns the names ([Alert options](swr-config.md#alert-options-task-311)) |

## Source catalogue

The operator's view of the same sources, with thresholds and ranges:
[configuration.md](../operations/configuration.md#alert-rules). "Bus" is a typed event on an `EventBus`; "sampled" is
a value read at a bounded rate. Every source is waiting for the task in the last column.

| Source | Publisher today | Kind | Subject | Task |
|---|---|---|---|---|
| `device.disconnected` | `swr-device`: `ConnectionEvent::StateChanged` to `Reconnecting`, `Lost` or `Failed` (`DeviceManager::events`), and `DeviceEvent::Removed` of the discovery for a device that was in use | Bus | Device | 313 |
| `module.warning`, `module.error` | `SystemStatus` of `swr-api` (a `StandardState` with its reason, change notification), the source of `system.status`. It is the state of the station as a whole: no bus carries the state of each module, so the reason code tells what is wrong | State | Reason code | 313 |
| `pipeline.warning`, `pipeline.error` | `swr-pipeline`: `Transition` (`InstanceManager::transitions`), the source of `pipelines.state` | Bus | Pipeline | 313 |
| `pipeline.lock_lost` | The same `Transition`, to `Warning` with the reason `pipeline.lock_lost`; `pipeline.locked` is the sampled equivalent for GOES | Bus | Pipeline | 313 |
| `reception.sample_loss` | `StreamStats::total_lost` of `swr-device`, published as `reception.sample_loss` (cumulative: the alert reads the increase over 60 s) | Sampled | Station | 314 |
| `reception.buffer_overruns` | `reception.buffer_overruns` (cumulative, as above) | Sampled | Station | 314 |
| `signal.mer` | `pipeline.mer_db`, only while the demodulator is locked | Sampled | Station | 314 |
| `signal.channel_error_rate` | `pipeline.channel_error_rate_percent` (an estimate) | Sampled | Station | 314 |
| `products.received` | `swr-storage`: `ReceptionEvent::Checkpointed` and `Closed`, with the files and images counted in the statistics of that reception. The event carries only the identifier: the counts are read from the repository | Bus | Station | 313 |
| `storage.low_space`, `storage.critical_space` | `StorageThresholdCrossed` (`swr-core`, published by the storage source of `swr-monitor`) with its level | Bus | Volume | 313 |
| `storage.used` | `storage.volume<N>_used_percent` | Sampled | Volume | 314 |
| `storage.retention_executed` | `ProductRemoved` (`swr-storage`), one per removed product: grouping joins them | Bus | Station | 313 |
| `system.temperature` | `temperature.cpu_celsius`; unavailable on Windows | Sampled | Station | 314 |
| `system.cpu`, `system.memory` | `cpu.usage_percent`, `memory.used_percent` | Sampled | Station | 314 |
| `security.sign_in_failed`, `security.lockout` | **No bus event today**: only entries of the Security log written by `swr-api`. Task 314 adds a typed event without secrets | Bus | Client address | 314 |
| `configuration.changed` | `ConfigurationChanged` (`swr-core`, published by the configuration manager): changed sections, no value | Bus | Section | 313 |
| `backup.failed` | `BackupEvent::CreateFailed` (`swr-storage`, available since task 030; one subscriber today, the log service of `crates/app/src/backup.rs`) | Bus | Backup kind | 314 |

An unavailable measurement is not a value: it neither fires nor clears a rule.

## Tests

`cargo test -p swr-alert`: the descriptor, the default rules turned into triggers and durations, disabled rules left
out, a rule without its threshold refused. The rules of the document are tested in `swr-config`.

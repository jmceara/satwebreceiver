# swr-alert

Alert Engine (`crates/swr-alert`), layer 3 ([modules.md](../architecture/modules.md)). Design:
[ADR-039](../architecture/decisions/ADR-039-alert-subsystem.md).

## Purpose and state

Holds the rule model and evaluates it: observations and the passing of time in, alert records out. State
`Available`: the application feeds it from the event buses, the monitor and the security and backup events and stores
the records ([Alerts](app.md#alerts), tasks 313 and 314). Every source of the catalogue is read; the external channels
(318–321) are pending. An enabled rule on a source nothing reads (`AlertSource::is_connected` of `swr-config`, true for every
source since task 314) would be accepted with the warning `config.not_implemented`.
The API and the `alerts.events` channel (task 315) read the history and the record bus: [swr-api.md](swr-api.md#alerts-task-315).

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
| `Clock` | Injected time: `elapsed` (monotonic, for every interval), `utc` (for the records) and `utc_offset_seconds` (the time zone of the station now, for the quiet periods) |
| `Evaluator::new(clock, &Alerts)` | An evaluator of the enabled rules. It has no thread: the caller owns it |
| `observe(&Observation, &mut out)` | One reading of a source about a subject: `State(bool)`, `Value(f64)`, `Event` or `Unavailable`. A reading the condition does not use is ignored |
| `tick(&mut out)` | The passing of time; call it about once a second |
| `reload(&Alerts, &mut out)` | Takes a changed configuration ([below](#bounds-and-reload)) |
| `counters()`, `active_alerts()`, `followed_subjects()` | What was dropped or suppressed, and the size of the state |
| `AlertRecord`, `RecordKind` | `Raised`, `Repeated`, `Resolved` or `Withdrawn`, with the number of the alert (unique in the life of the evaluator), rule, source, trigger, severity, subjects, value, occurrences and times. Codes and values only |
| `AlertEvent { id, record }` | A record as the application publishes it, with the identifier of the alert in the history |

## Evaluation

| Condition | Fires | Clears |
|---|---|---|
| `active` | The state lasted for the duration of the rule, by time alone | The state ends |
| `above`, `below` | A reading confirms the threshold after the duration; any reading on the other side restarts it | A reading on the other side; the threshold itself is not beyond it |
| `absent` | No event for the interval, counted from the start, the reload or the last event. One subject, `station` | An event |
| `occurs` | At once | The event did not happen again within the repeat interval (at once when that is 0) |

`Unavailable` (also a value that is not finite) neither fires nor clears: a condition waiting for its duration starts
again, and an active alert stays without repeats until the source is read. For `absent` it restarts the interval, so
the caller reports it regularly while nothing can arrive. A sampled source that stops must report it: silence is not
seen as a gap.

## Noise control

A rule that fired waits until the settings allow the notice; if it clears before, nothing is raised and `suppressed`
counts it.

- **Repeat interval.** Least time between two notices about the same subject of a rule. An alert that stays active is
  repeated at each interval; one that cleared and fires again is raised, as a new alert, only when the interval since
  the last notice is over. So a value flapping around its threshold raises at most one alert per interval. With 0
  there are no repeats and no such limit: only the duration of the rule holds flapping back.
- **Grouping.** The first subject that fires waits for the window, and every subject of the rule due by then joins the
  same alert. It therefore delays every alert by the window. A joined alert resolves when its last subject clears; its
  repeats list those still active. With 0 each subject has its own alert.
- **Quiet periods.** Below the passing severity, raised, repeated and resolved records wait for the end of the period.
  An alert still active then is raised, joined with the others of its rule when grouping is on; an event is not lost;
  a held resolution keeps its real time in `resolved`.

## Bounds and reload

Per rule, at most `MAX_SUBJECTS` (64) subjects are followed: those whose condition holds and those notified within the
interval. Each active alert has at least one of its own, so the same number bounds the alerts. At the bound the oldest
subject is dropped, one that cleared if there is any, and counted; an alert that loses its last subject is `Withdrawn`
and counted. The bound is per rule so that a source with many subjects (client addresses) never pushes out the alert of
another rule. Subjects are cut at 256 bytes and a record lists at most 16. Memory is allocated only for a new subject
or a record.

On a reload a rule that is equal in every field keeps its state and alerts; the alerts of a rule that changed, was
disabled or left are `Withdrawn`. The noise settings apply from the next evaluation. A new or changed rule knows
nothing, so **the caller observes the current states again after a reload**.

## Source catalogue

The operator's view of the same sources, with thresholds and ranges:
[configuration.md](../operations/configuration.md#alert-rules). "Bus" is a typed event on an `EventBus`; "sampled" is
a value read at a bounded rate. Every source is connected (tasks 313 and 314).

| Source | Publisher today | Kind | Subject | Task |
|---|---|---|---|---|
| `device.disconnected` | `swr-device`: `ConnectionEvent::StateChanged` to `Reconnecting`, `Lost` or `Failed` (`ConnectionManager::events`). A device in use stays in the discovery list, so `DeviceEvent::Removed` is never about one | Bus | Device | 313 |
| `module.warning`, `module.error` | `SystemStatus` of `swr-api` (a `StandardState` with its reason), the source of `system.status`, read at each step of the evaluation (1 s). It is the state of the station as a whole: no bus carries the state of each module, so the reason code tells what is wrong | State | Reason code | 313 |
| `pipeline.warning`, `pipeline.error` | `swr-pipeline`: `Transition` (`InstanceManager::transitions`), the source of `pipelines.state` | Bus | Pipeline | 313 |
| `pipeline.lock_lost` | The same `Transition`, to `Warning` with the reason `pipeline.lock_lost`; `pipeline.locked` is the sampled equivalent for GOES | Bus | Pipeline | 313 |
| `reception.sample_loss` | `StreamStats::total_lost` of `swr-device`, published as `reception.sample_loss` (cumulative: the value is the increase over the last 60 s; a counter that goes down restarted and counts from there) | Sampled | Station | 314 |
| `reception.buffer_overruns` | `reception.buffer_overruns` (cumulative, as above) | Sampled | Station | 314 |
| `signal.mer` | `pipeline.mer_db`, only while the demodulator is locked (no value otherwise: unavailable) | Sampled | Station | 314 |
| `signal.channel_error_rate` | `pipeline.channel_error_rate_percent` (an estimate) | Sampled | Station | 314 |
| `products.received` | `swr-storage`: `ReceptionEvent::Checkpointed` and `Closed`, with the files and images counted in the statistics of that reception. The event carries only the identifier: the counts are read from the repository | Bus | Station | 313 |
| `storage.low_space`, `storage.critical_space` | `StorageThresholdCrossed` (`swr-core`, published by the storage source of `swr-monitor`) with its level | Bus | Volume | 313 |
| `storage.used` | `storage.volume<N>_used_percent`; the subject is `volume<N>` (N from 0 to 3, the order of the monitor). A volume with no reading has no subject | Sampled | Volume | 314 |
| `storage.retention_executed` | `ProductRemoved` (`swr-storage`), one per removed product: grouping joins them | Bus | Station | 313 |
| `system.temperature` | `temperature.cpu_celsius`; unavailable on Windows | Sampled | Station | 314 |
| `system.cpu`, `system.memory` | `cpu.usage_percent`, `memory.used_percent` | Sampled | Station | 314 |
| `security.sign_in_failed` | `SecurityEvent::SignInFailed` (`swr-auth`, `Authenticator::security_events`): client address and the user name only when the account exists, never a password, token or hash. The application counts them per client over the last 60 s (at most 64 clients; the least recently active is forgotten and counted in `alerts.events_lost`), and the user name is not read | Bus, counted | Client address | 314 |
| `security.lockout` | `SecurityEvent::Lockout`, reported by the sign-in throttle of `swr-api` when it refuses an address: at most once per address and minute, like its Security log entry | Bus | Client address | 314 |
| `configuration.changed` | `ConfigurationChanged` (`swr-core`, published by the configuration manager): changed sections, no value | Bus | Section | 313 |
| `backup.failed` | `BackupEvent::CreateFailed` (`swr-storage`, task 030; the log service of `crates/app/src/backup.rs` and the alerts subscribe); the subject is the kind of the backup (`manual`, `automatic`, `safety`), the error code stays in the log | Bus | Backup kind | 314 |

An unavailable measurement is not a value: it neither fires nor clears a rule. The sampled sources are read from
`Monitor::snapshot` every 5 s (and at once after a reload of the rules), not at each step, and only turn values the
monitor already holds into observations.

## Tests

`cargo test -p swr-alert`: the descriptor, the default rules turned into triggers and durations, disabled rules left
out, a rule without its threshold refused; under a simulated clock, each condition with and without duration, flapping,
repeats, grouping, quiet periods (across midnight, in the time zone of the station, a severity that passes), the bound
and the reload; a property test that no sequence of observations exceeds the bounds or breaks the order of the records
of an alert. The rules of the document are tested in `swr-config`.

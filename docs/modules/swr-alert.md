# swr-alert

Alert Engine (`crates/swr-alert`), layer 3 ([modules.md](../architecture/modules.md)). Design:
[ADR-039](../architecture/decisions/ADR-039-alert-subsystem.md).

## Purpose and state

Holds the rule model and evaluates it: observations and the passing of time in, alert records out. State
`Available`: the application feeds it from the event buses, the monitor and the security and backup events and stores
the records ([Alerts](app.md#alerts), tasks 313 and 314). Every source of the catalogue is read. The
[external delivery](#external-delivery) has four channels, the webhook (task 318), Telegram (task 320), ntfy (task 321) and e-mail (task 319). An enabled rule on a source nothing reads (`AlertSource::is_connected` of `swr-config`, true for every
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

## External delivery

Task 318, ADR-039 decisions 5 to 7. `src/delivery.rs` has the part without network: which records a channel takes, what the
message says, where a connection may go, what a failure is and when it is tried again. The queues and the transport are in the
application ([app.md](app.md#external-delivery)); the settings in [configuration.md](../operations/configuration.md#alert-channels).

| Item | Description |
|---|---|
| `Channel` | A way out (`webhook`, `telegram`, `ntfy`, `email`): its stable name is the configuration key, the API name and the subject of a failed delivery; `secret_name()` names its secret in the credential store |
| `Channel::takes(minimum, &AlertRecord)` | At or over the least severity of the channel, and never the alert about its own failure |
| `DeliveryError` | Codes `not_configured`, `destination_refused`, `host_not_found`, `connection_failed`, `tls_failed`, `timeout`, `redirected`, `rejected`, `server_failed`, `authentication_failed` (e-mail), `secret_unavailable`, `failed`; an HTTP status (e-mail: the SMTP reply code, 4xx temporary and 5xx final, `of_smtp`) when there was one, never the address or the answer |
| `Retry` | Four attempts, with waits of 15, 60 and 300 s. Only a temporary failure is tried again: host not found, connection, timeout, status 408, 425, 429 or 5xx, secret that cannot be read. Any other one is final |
| `place_of(IpAddr)` | Whether an address is public, inside (loopback, private, shared, unique local: only with `allowPrivate`) or never allowed (link-local with the cloud metadata address, multicast, unspecified, reserved); an IPv4 address carried in an IPv6 one is read as IPv4 |
| `webhook_body(&AlertEvent, time)`, `webhook_test_body(time)` | The body below |
| `email_message(&AlertEvent, InterfaceLanguage)`, `email_test_message(InterfaceLanguage, time)` | The e-mail without its addresses, below |
| `ntfy_message(&AlertEvent, InterfaceLanguage)`, `ntfy_test_message`, `ntfy_topic_url(server, topic)` | The ntfy notification, below |
| `telegram_text(&AlertEvent, InterfaceLanguage)`, `telegram_test_text`, `telegram_body(chat, text)`, `telegram_retry_after(answer)` | The Telegram message, below |

A new channel adds its variant, its settings under `alerts.channels`, its message and its transport; the queue, the retries, the
status, the test and the secret are common.

### Webhook message

`POST` with `Content-Type: application/json` and, when a secret is set, the header `headerName` with the secret as its whole value.
Any 2xx status is a delivery; the body of the answer is not read. Names and values are codes, the same as in the API; a key may be
added without a new `version`.

```json
{ "version": 1, "application": "SatWebReceiver", "event": "raised", "test": false, "time": "2026-12-23T10:00:00Z",
  "alert": { "id": "…", "rule": "receiver-lost", "source": "device.disconnected", "condition": "active", "threshold": null,
    "unit": null, "severity": "critical", "subjects": ["airspy:1"], "subjectCount": 1, "value": null, "occurrences": 1,
    "since": "2026-12-23T09:59:00Z", "raised": "2026-12-23T10:00:00Z", "ended": null } }
```

`event` is `raised`, `repeated`, `resolved`, `withdrawn` or `test`. A test has `"test": true` and `"alert": null`. An alert tried
again is the same message, so a receiver that must not repeat itself compares `alert.id`, `event` and `time`.

### Telegram message

Task 320. Source: Telegram Bot API reference, <https://core.telegram.org/bots/api> (Bot API 10.5 of 2026-11-22), read on 2026-12-23:
`POST https://api.telegram.org/bot<token>/sendMessage` with JSON `chat_id` and `text` (1 to 4096 characters after parsing); the answer is
`{ "ok", "description", "error_code", "parameters" }`, and a flood-control refusal (HTTP 429) carries `parameters.retry_after`, the
seconds to wait. An invalid token answers 401 (an unknown one, 404).

The message is plain text (no `parse_mode`, so no name inside it is read as markup), at most 4096 characters, with the kind (raised,
still active, resolved, withdrawn), the severity, the rule, the source code, the value with its unit, up to ten subjects with the
count of the others, and the time since. The words are in the language of the interface (`en`, `pt-BR`); codes and names are as in
the API. A test says only that it is a test. The chat is a number (negative for a group or channel) or `@name` of a public channel.
The token is the secret `alerts.telegram` of the credential store and is part of the path of the request, so the address is built
at each attempt, held in a redacted type and never logged or returned. The host is fixed: no setting changes it. A 429 is a temporary
failure; the next attempt waits at least `retry_after` seconds (at most 300), and the usual waits otherwise. 401, 403 (the bot may not
write in the chat), 400 (chat not found) and 404 are final and reported as `rejected` with the status. Receiving commands from Telegram is out of scope.

### ntfy notification

Task 321. Source: ntfy documentation, "Publishing", <https://docs.ntfy.sh/publish/>, read on 2026-12-23: a `POST` (or `PUT`) to
`<server>/<topic>` publishes the request body as the message; the headers `X-Title`, `X-Priority` (1 min, 2 low, 3 default, 4 high,
5 max) and `X-Tags` (comma-separated, emoji short codes) set the title, priority and tags; a message over 4096 bytes becomes an
attachment; a topic has letters, digits, underscores and dashes, up to 64 characters, and on a public server it is as good as a
password; a rate limit answers 429. The page was read only up to its message-templating section, so the authentication section
(an access token as `Authorization: Bearer <token>`) is taken from the ntfy documentation as known and is **not confirmed by this
task's read**: the real-server check is pending (see the execution log of task 321).

The request is `POST <server>/<topic>` with a plain-text body. The server is the saved address, which may have a path and which
follows the destination policy of ADR-039 (`allowPrivate` for a server on this computer or the local network; no redirect, no
query). The body is the text of the Telegram message, cut at 4000 bytes so that it never becomes an attachment, in the language of
the interface. `X-Title` is fixed ASCII text per kind (`SatWebReceiver: alert raised`, `… still active`, `… resolved`,
`… withdrawn`, `… test`, and their Portuguese forms), so that it is a valid header whatever the rule is called. The severity gives
the priority and the tag: information 3 `information_source`, warning 4 `warning`, critical 5 `rotating_light`; a resolution has the
tag `white_check_mark` and a test priority 3. The optional access token is the secret `alerts.ntfy` of the credential store and is
sent as `Authorization: Bearer <token>`, built at each attempt, held in a redacted type and never logged or returned. A 429 is a
temporary failure, with the usual waits; 401 and 403 are final and reported as `rejected` with the status. Subscribing to a topic is
out of scope.

### E-mail

Task 319. Plain text through the SMTP server of the operator (RFC 5321, `STARTTLS` of RFC 3207, `AUTH` of RFC 4954, implicit TLS of
RFC 8314). The subject is the ntfy title with the rule (`SatWebReceiver: alert raised (hot)`, a test `SatWebReceiver: test`), reduced to
plain ASCII; the body is the text of the Telegram message in the language of the interface, as UTF-8 in base64. `Message-ID` is made of the
record, its kind and its time, so every attempt of one message has the same one; `Auto-Submitted: auto-generated` keeps automatic answers away. The
client presents itself as `[127.0.0.1]`, never with the name or address of the station.

The password is the secret `alerts.email`. A user name without a password is `not_configured`; without a user name there is no sign-in.
A 5xx to the credentials, or a server that offers neither `PLAIN` nor `LOGIN`, is `authentication_failed` and final. Other replies: 4xx is
`server_failed` and tried again, 5xx is `rejected` and final. A missing `STARTTLS` and a certificate outside the Mozilla roots are
`tls_failed`. All recipients get the message or none does. If the connection is lost between the message and the answer of the server, the next
attempt can deliver it twice. HTML and receiving mail are out of scope.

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
| `alert.delivery_failed` | The application, when a channel gives a record up; the subject is the channel. Never published for the alert of this very source, so failures do not feed themselves | Bus | Channel | 318 |

An unavailable measurement is not a value: it neither fires nor clears a rule. The sampled sources are read from
`Monitor::snapshot` every 5 s (and at once after a reload of the rules), not at each step, and only turn values the
monitor already holds into observations.

## Tests

`cargo test -p swr-alert`: the descriptor, the default rules turned into triggers and durations, disabled rules left
out, a rule without its threshold refused; under a simulated clock, each condition with and without duration, flapping,
repeats, grouping, quiet periods (across midnight, in the time zone of the station, a severity that passes), the bound
and the reload; a property test that no sequence of observations exceeds the bounds or breaks the order of the records
of an alert; the message of each kind of record and of the test, the filter of a channel, the retry bound and the place of
each kind of address. The rules of the document are tested in `swr-config`.

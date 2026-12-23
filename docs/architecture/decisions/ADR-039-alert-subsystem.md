# ADR-039 — Alert subsystem: crate, data flow, delivery and destination policy

- **Status:** Accepted within task 311, on the owner's order of 2026-11-25 (epic 186 released, split into 311–322;
  external channels e-mail, webhook, Telegram and ntfy). The owner is asked to review decisions 5 and 6 in the task report.
- **Date:** 2026-12-23
- **Related:** epic 186 and tasks 311–322 (whose files called this decision ADR-038 before that number was taken),
  [ADR-013](ADR-013-runtime-agnostic-core.md), [ADR-015](ADR-015-credential-storage.md),
  [ADR-030](ADR-030-orbital-data-sources-and-outbound-requests.md), [swr-alert](../../modules/swr-alert.md),
  [data-flow.md](../data-flow.md#controlled-degradation), [baseline.md](../../security/baseline.md) (NET-9).

## Context

A station runs unattended, and its states, metrics and logs help only someone who is looking. Alerts read what the
modules already publish. They must not touch reception, must not become a way to make the server call arbitrary
addresses, and must keep the secrets of external services out of the configuration, the logs and the API.

## Decision

1. **Crate.** `swr-alert`, layer 3, may depend on `swr-core` and `swr-config`. It holds the rule model as evaluated,
   the pure evaluation with an injected clock (312) and the message formatting (318): no thread, file, database or
   network. The rules as written, their validation and the source names are plain data of `swr-config` (section
   `alerts`), like every other section, so a rule is checked by the same gate as the rest of the document.
2. **Composition.** The evaluator task, the subscriptions to the sources and the outbound transports live in the
   composition root (`app`), as ADR-030 does for the orbital data. The history is a repository of `swr-storage`,
   with its own row types; `app` maps between them. The API and the `alerts.events` channel are in `swr-api`, which
   may depend on `swr-alert`.
3. **Data flow.** Source buses and sampled metrics → bounded queues → evaluator → history and a typed bus of alert
   records → API and channels. Nothing is added to the acquisition and signal segments: the evaluator only
   subscribes to buses and reads snapshots. Every queue is bounded, a full one drops its oldest entry and counts it,
   and the count is a metric and itself visible.
4. **Degradation.** Evaluation and delivery rank with "update of operational information" (level 5): under load they
   sample and send less often, and never delay reception, decoding or storage. Alerts only inform; no alert starts,
   stops or changes anything.
5. **Destinations of external channels.** Off by default. A request goes only to a destination an administrator
   saved in the configuration; no request of the API carries an address. The host is resolved, and the connection is
   made to an address that was checked: loopback, private (RFC 1918, `fc00::/7`, `100.64.0.0/10`), link-local (cloud
   metadata included), unspecified, multicast and broadcast addresses are refused, IPv4-mapped IPv6 ones as the IPv4
   address they carry. One saved destination can be allowed explicitly (`allowPrivate`, per destination, never
   global) for a home automation server or a local ntfy; link-local, unspecified, multicast and broadcast stay
   refused even then. Redirects are not followed. Deadline, body limit, no proxy from the environment and fixed
   `User-Agent` as in ADR-030.
6. **Secrets.** Passwords and tokens of the channels go to the `secrets` table of `auth.sqlite` (ADR-015), written
   by task 318 with its migration. They are write-only in the API and the interface, which learn only whether one is
   set, and never enter `satwebreceiver.json`, a log, an error or an alert. A failure is reported without the address
   or the answer of the server.
7. **Delivery.** One bounded queue per channel with a limited number of retries and backoff, then a final failure
   shown in the interface. A failed delivery may raise an alert, which is never sent through the channel that failed.
8. **Schema.** The section is additive with defaults, so `schemaVersion` stays 2 and there is no migration step, as the
   rule for schema changes requires ([configuration.md](../../operations/configuration.md#schema-versions-and-migration)). The rules a
   station starts with are all disabled. Source, condition and severity names are a stable contract.
9. **Texts** come from the translation catalog in English and Brazilian Portuguese; records carry codes and values.

## Consequences

- The sources need no change, except where no typed event exists: sign-in failures and lockouts (314).
- The outbound HTTP of the application gains a second user; NET-9 and
  [network-security.md](../../security/network-security.md) are extended by task 318, when the first request exists.
- A local webhook needs one explicit choice more, which is intended.
- The interface shows the `alerts` section as `Not Implemented` and an enabled rule is accepted with a warning until
  the evaluation is wired (313, 314) and an editor exists (317).

## Alternatives considered

- **Evaluation inside `swr-monitor`:** it sees only `swr-core`, and alerts also read events and configuration.
- **Rule types only in `swr-alert`, with a validator registered in `swr-config`:** the document could no longer be
  read into a typed `Settings` by `swr-config` alone.
- **A new schema version:** contradicts the rule for additive options, and would make a file unreadable by the
  previous version even for a station that uses no alert.
- **A global switch for private addresses:** one local webhook would open the whole local network to every channel.
- **Automatic corrective actions:** excluded by the epic.

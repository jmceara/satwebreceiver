# Architectural decisions (ADRs) — index

One decision per file. An accepted ADR only changes through another ADR that supersedes it (the old
one receives the status "Superseded by ADR-NNN"). Statuses: **Proposed**, **Accepted**,
**Superseded**, **Rejected**.

| ADR | Decision | Status |
|---|---|---|
| [ADR-001](ADR-001-project-identity.md) | Project name, identifiers and language policy | Accepted |
| [ADR-002](ADR-002-modular-monolith.md) | Modular monolith in a Cargo workspace; internal plugins | Accepted |
| [ADR-003](ADR-003-acquisition-processing-separation.md) | IQ acquisition separated from processing | Accepted |
| [ADR-004](ADR-004-technology-stack.md) | Technology stack | Accepted |
| [ADR-005](ADR-005-frontend-visual-identity.md) | Visual identity ported from the reference theme | Accepted |
| [ADR-006](ADR-006-persistence.md) | JSON for configuration, SQLite for metadata, files for products | Accepted — amended by ADR-021 |
| [ADR-007](ADR-007-project-license.md) | Main license GPL-3.0-or-later | Accepted |
| [ADR-008](ADR-008-documentation-and-task-governance.md) | Modular documentation and one file per task | Accepted |
| [ADR-009](ADR-009-sdr-hal-native-drivers.md) | SDR-HAL with native drivers; SoapySDR optional | Accepted 2026-11-25 (task 045): native drivers measured on the Airspy Mini and the RTL-SDR Blog V3; SoapySDR not needed for a priority device |
| [ADR-010](ADR-010-milestone-ordered-execution.md) | Execution ordered by milestones; first usable receiver first | Accepted |
| [ADR-011](ADR-011-claude-model-recommendation.md) | Claude model and effort recommended per task | Accepted |
| [ADR-012](ADR-012-version-and-build-number.md) | Tracked SemVer plus untracked per-host build number | Accepted |
| [ADR-013](ADR-013-runtime-agnostic-core.md) | Runtime-agnostic `swr-core` with shared real-time primitives; native-format sample blocks | Accepted |
| [ADR-014](ADR-014-reference-data-format.md) | Reference data: SigMF recordings in native format plus a set manifest | Accepted |
| [ADR-015](ADR-015-credential-storage.md) | Credentials in a dedicated SQLite database with owner-only permissions | Accepted |
| [ADR-016](ADR-016-lan-access-before-authentication.md) | Explicit opt-in for LAN access before authentication exists (ends at M4) | Superseded (task 116) |
| [ADR-017](ADR-017-pipeline-topology-and-contract-placement.md) | Pipelines: acyclic graph fed by one source, linear chains in contract v1; contract placement | Accepted |
| [ADR-018](ADR-018-no-code-in-the-interface.md) | Configuration edited only through typed controls; JSON stays the storage and transport format | Accepted |
| [ADR-019](ADR-019-weather-bulletin-triage.md) | Weather text bulletins classified and kept by retention tier, not stored wholesale | Proposed — confirm with tasks 216 and 212 |
| [ADR-020](ADR-020-rice-decoder-reimplementation.md) | Rice decompression (CCSDS 121.0) reimplemented in Rust instead of libaec | Accepted |
| [ADR-021](ADR-021-image-storage-tiers-and-reduced-fidelity-archival.md) | Image storage tiers: received, display, lossless compaction and opt-in reduced-fidelity archival | Accepted |
| [ADR-022](ADR-022-file-unit-bound.md) | A separate 32 MiB bound for file units and a byte budget on the product store queue | Accepted |
| [ADR-023](ADR-023-simple-and-advanced-configuration.md) | Simple reception setup by default (receiver, satellite, products folder); full editors as advanced mode; saved receptions apply without restart | Accepted; extended by ADR-026 |
| [ADR-024](ADR-024-database-backends.md) | Database behind a backend-neutral contract: SQLite by default, PostgreSQL and MariaDB selectable; server password in an owner-only file, never in the JSON | Accepted |
| [ADR-025](ADR-025-product-storage-policy.md) | Product storage policy: names sanitized, repeats idempotent, file first and reference after, a space guard that drops instead of holding, paths relative to the area | Accepted |
| [ADR-026](ADR-026-global-interface-mode.md) | One global Simple / Advanced interface mode, its only switch in Configuration → General, and a mode registry of every module, section, panel and option; advanced screens keep their address under a banner | Accepted |
| [ADR-027](ADR-027-automatic-derived-products.md) | Automatic derived products: rules in the configuration run on index events and back-fills below reception and storage, a bounded queue that drops and counts, outputs listed with their rule as product lines of their own | Accepted |
| [ADR-028](ADR-028-milestone-exception-antenna-signal-page.md) | Milestone exception: tasks 107, 160, 114 and 260 start before their milestones close, so the signal and gain page comes first; the compass page (259, needs 124) is unchanged; amended for task 262 | Accepted |
| [ADR-029](ADR-029-live-gain-of-a-pipeline-owned-device.md) | Live gain, AGC and Bias-T of a device a running pipeline reads: a station rule in the SDR control path, recorded with the reception, switches on the antenna alignment screen; frequency, rate and bandwidth stay refused | Accepted (revision 2, 2026-11-19) |
| [ADR-030](ADR-030-orbital-data-sources-and-outbound-requests.md) | Orbital data: configured sources, the network fetch off by default and the only outbound HTTP of the application (`ureq` with rustls), the latest elements per satellite in SQLite, SGP4 in the AFSPC mode checked against the official vectors | Accepted within task 110, TLS dependency pending the owner's review |
| [ADR-031](ADR-031-open-network-access-by-default.md) | Listen on `0.0.0.0` by default and always use the configured address: no loopback fallback while no administrator exists | Accepted |
| [ADR-032](ADR-032-native-https-and-trusted-proxies.md) | Native HTTPS (`off`, `files`, `generated`: a local authority and a server certificate), one TLS stack (rustls, ring), HSTS rules, trusted reverse proxies and the request route; HTTPS that cannot be served stops the start | Accepted within task 124 |
| [ADR-033](ADR-033-world-magnetic-model.md) | World Magnetic Model: the station evaluates the declination; the coefficients are downloaded from one fixed NOAA address only when an operator asks, checked and kept in the data directory; the operator's declination wins | Accepted (2026-11-21) |
| [ADR-034](ADR-034-remote-sdr-sources.md) | Remote SDR sources: `sdr.remoteSources` (16 at most), one pure Rust driver per protocol (rtl_tcp, SpyServer) over a shared transport, contract 1.2 hands the endpoint at each connection, always listed, network failures retried without an operator, changed compatible receiver a warning, read-only SpyServer, one device limit, NET-9 extended to the configured hosts | Accepted within task 278, pending the owner's review |
| [ADR-035](ADR-035-sub-records-edited-in-dialogs.md) | Sub-records and the settings of a record are edited in dialogs that save themselves; a page lists, one dialog per item, a setting appears once, a value the driver fixes is a fact | Accepted (2026-11-22) |
| [ADR-036](ADR-036-public-gallery-anonymous-access.md) | Public gallery: separate read-only routes under `/api/v1/public/gallery`, off by default (404 while off), only the selected products (rule, channel or title selectors, age window), minimal bodies, station position only rounded and when allowed, same rate limiter, `public` cache of five minutes for images | Accepted (2026-11-23) |
| [ADR-037](ADR-037-composition-of-pass-images-with-known-gaps.md) | RGB composition the operator asks for: an incomplete source whose missing parts are all known composes, the composition carries the gaps of every source and is stored incomplete; three sources of one reception need no satellite or region (Meteor LRPT pass images); the automatic products and the composites keep the strict rules | Accepted (2026-11-25) |
| [ADR-038](ADR-038-layout-styles-for-collection-screens.md) | Collection screens built from one screen description and drawn by a layout style the viewer chooses (`swr.layoutStyle`: automatic, list + detail, table + side panel, a page per item, levels; automatic is levels up to 880 px), one route scheme, settings edited in the item's detail (amends ADR-035 decision 1), one place per subject; full-screen Point and Signal modes on the phone; Amendment 1: a collection that is not a module becomes a module of the registry (task 339); Amendment 2: a collection inside a tab of a module, with routed tabs (task 341) | Accepted (2026-11-26); Amendments 1 and 2 accepted (2026-11-26) |
| [ADR-039](ADR-039-alert-subsystem.md) | Alert subsystem: crate `swr-alert` (layer 3, pure), wiring and outbound transports in the composition root, bounded queues at the rank of operational information, external destinations only from the configuration with private addresses refused unless allowed one by one, secrets in the credential store, rules in the additive `alerts` section | Accepted within task 311, destination and secrets policy for the owner's review |
| [ADR-040](ADR-040-export-and-integration-hooks.md) | Data export and hooks: CSV and JSON tables as versioned contracts, NetCDF classic with CF by a writer of the project, scheduled export only into configured roots and never deleting, webhook under the destination policy of ADR-039, no new permission, additive `exports` and `hooks` sections; local commands refused by the owner on 2026-12-23 (decision 8; FILE-2 unchanged) | Accepted within task 350; decision 8 (local commands) refused by the owner, 2026-12-23 |
| [ADR-041](ADR-041-public-api.md) | Public API: own prefix `/api/external/v1`, read only and by token only; tokens created by administrators with their password, hashed, expiring by default (90 days, at most one year) and, as amended by the owner on 2026-12-23, optionally without expiry; seven scopes in a catalog of their own mapped to existing permissions (no new permission, set stays at 30 of 32); server-sent events; OpenAPI 3.1 written by hand and checked against the code; additive changes only, 12 months of notice | Accepted within task 360; the five review points were answered by the owner on 2026-12-23 ([Owner review](ADR-041-public-api.md#owner-review-2026-12-23); expiry made optional, applied by task 384) |
| [ADR-042](ADR-042-text-search-database.md) | Search database of the received text: a copy for queries in its own SQLite file behind a trait, FTS5, written from a bounded memory buffer (drop-oldest, one transaction per flush, flush at shutdown), queries merging buffer and database, retention by days, size cap or bulletin tiers | Accepted (task 376; reviewed by the owner and accepted as is, 2026-12-23) |

## How to create an ADR

File `ADR-NNN-short-title.md` with: Status, Date, Context, Decision, Consequences and Alternatives
considered. One page. Add the row to this table in the same change.

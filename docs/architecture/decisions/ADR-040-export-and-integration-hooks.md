# ADR-040 — Data export and integration hooks: formats, destinations and threat model

- **Status:** Accepted within task 350. **Decision 8 (local commands) was decided by the owner on 2026-12-23: not
  allowed.** There are no local command hooks; control FILE-2 applies unchanged and FILE-7 is not created. Task 357 is
  closed as not done; tasks 358 and 359 no longer wait for it.
- **Date:** 2026-12-23
- **Related:** epic 192 and tasks 350–359, [ADR-015](ADR-015-credential-storage.md),
  [ADR-025](ADR-025-product-storage-policy.md), [ADR-027](ADR-027-automatic-derived-products.md),
  [ADR-030](ADR-030-orbital-data-sources-and-outbound-requests.md), [ADR-039](ADR-039-alert-subsystem.md),
  [baseline.md](../../security/baseline.md), [threat-model.md](../../security/threat-model.md).

## Context

Operators want the products, their metadata and the reception history in other tools, by download or by themselves, and a
message or a program when a product arrives. Each of these crosses a boundary: files are written outside the data
directory, requests leave the station, and a program could run. Names and headers of products come from the air and
are untrusted. Nothing of this may delay reception, and nothing is on by default.

## Decision

### 1. Placement

No new crate and no new dependency between crates.

| Part | Where |
|---|---|
| Table writer (CSV and JSON) and the columns of the reception history | `swr-storage` (it owns the rows; 351) |
| Columns of the product list, metadata document, NetCDF writer | `swr-image` (352, 353) |
| Records of the export runs | repository and migration of `swr-storage` (354) |
| Export runner, webhook and command execution | composition root, `crates/app/src/exports/` and `hooks/`; requests only through `outbound.rs` (354, 356); no command execution (decision 8) |
| Configuration sections | `swr-config`; routes: `swr-api` |

### 2. Tables: CSV and JSON

- **Contract.** Format names `swr.receptions` and `swr.products`, version 1. A new column goes at the end and keeps the
  version; removing, renaming or changing the meaning of one raises it. Readers select columns by name.
- **CSV.** UTF-8 without a byte order mark, RFC 4180 (comma, CRLF, a header row, quotes only where needed), `.` as decimal
  separator. Unknown is an empty field, never zero. Times are RFC 3339 in UTC; units are in the names.
- **Spreadsheet formulas.** A **text** value that starts with `=`, `+`, `-`, `@`, tab or carriage return is written with a leading
  apostrophe. Numbers and times are never changed. JSON carries the value as it is.
- **JSON.** One object `{format, version, generatedAtUtc, total, truncated, items}`; each item is flat, has the CSV names, and
  `null` for unknown.
- **Limit.** 100 000 rows, read in pages and streamed. The answer states the total, the rows sent and the truncation in headers
  (`X-Export-Total`, `X-Export-Rows`, `X-Export-Truncated`, `X-Export-Format`): a CSV has no line that is not data.
- **Text v1 (task 378).** `swr.text-bulletins` and `swr.text-dcs`, version 1, only in CSV and JSON (JSON Lines, NetCDF and XLSX are not offered for text). The columns are the ones the user selected from the fields catalogue, in that order; names and meaning are those of the catalogue. The export holds the messages received up to the start of the request, at most 100 000 rows and 128 MiB; it needs `images.export`.
- **Receptions v1:** `id, instance, startedAtUtc, endedAtUtc, endedAtIsCheckpoint, inProgress, durationSeconds, endReason, endDetail,
  lastCheckpointAtUtc, satellite, satelliteVersion, plugin, pluginVersion, pipeline, pipelineVersion, sourceKind, sourceModel,
  sourceSerialMasked, frequencyHz, sampleRateHz, passGated, packetsReceived, packetsLost, decodingErrors, filesReconstructed,
  imagesReceived, sampleLoss, bufferOverruns, qualityIndicator, qualitySamples, qualityMin, qualityAvg, qualityMax, productCount`.
  Left out on purpose: the source identifier (it holds the whole serial, HW-2) and the rise, set and maximum elevation of a
  predicted pass, because a few of them give the position of the station (OPS-7). An export file travels further than a screen.
- **Products v1:** `id, satellite, channel, region, productType, title, format, status, timeUtc, timeFromReception, indexedAtUtc,
  reception, relayedVia, derivedFrom, rule, widthPx, heightPx, bitDepth, sizeBytes, sha256, segmentsReceived, segmentsExpected`.
- **Metadata document** `swr.product-metadata` v1: the product, its file (name, size, SHA-256, no path), reception, completeness,
  parents and recipe, calibration, navigation, and the source headers as a list of `{name, value, truncated, replaced}`. A
  header is always a value, never the name of a field or of a file. It says that it is not an official product.
- **No CSV library:** the writer is a few dozen lines with an exact contract, and `csv` does not provide the formula rule.

### 3. NetCDF

- **Container:** classic data model, 64-bit offset (`CDF\x02`), read by every netCDF library. One variable is limited to just under
  4 GiB; a larger image is refused. No compression: a calibrated full disk of 5 424 x 5 424 takes about 118 MB. The rule editor says so.
- **Convention:** `Conventions = "CF-1.13"` (released 2025-12-17; 1.14 is a draft).
- **Values.** With a calibration: `float` physical values from the table of the image, `_FillValue` for lines not received and for counts
  without a value. The counts are not packed with `scale_factor`: the tables are not guaranteed to be linear, and one exact
  path is better than two. Without a calibration but with navigation: the counts as `short` (`int` above 15 bits), no unit,
  fill `-1`, `valid_range`. The producer's fill count is not a missing-data marker, because a measurement can have it.
- **Names.** `standard_name` and `units` only from a closed list in the code (for example `toa_brightness_temperature`, `K`). Any
  other text of the image goes, cleaned and bounded, into `long_name` or an attribute of the project.
- **Position.** Dimensions `(y, x)`; `x` and `y` as `double` scan angles in `rad`, `standard_name` `projection_x_angular_coordinate` and
  `projection_y_angular_coordinate`; a `grid_mapping` variable `geostationary` with `longitude_of_projection_origin`,
  `latitude_of_projection_origin`, `perspective_point_height`, the two axes of the ellipsoid and `sweep_angle_axis`, all from the
  navigation of the image. A scalar `time`.
- **Global attributes:** title, satellite, channel, software and version, history, and a comment that it is not an official
  product. Never the name or location of the station.
- **Refused:** neither scale nor navigation, colour versions, text.
- **Writer of the project, no library** ([evaluation](../../development/dependencies.md#netcdf-task-350)): header, then rows, to
  any sink without seeking.

GeoTIFF comes with task 187. The formats are an open list in the code: 187 adds an entry and the scheduled export offers it.

### 4. Destination of the scheduled export

- **Roots.** `exports.roots`: at most 8, by identifier, each an absolute path of an **existing** directory. Only `config.change`
  (administrator) adds one, as for `storage.productsDir`. The application never creates a root: a missing one is an unavailable
  destination, so an unmounted disk is not silently replaced by a folder. A root that equals, contains or lies inside the data,
  products, recordings or configuration directory is refused, compared by real path.
- **Folder of a rule:** a plain relative path under one root (`swr_core::confine`). Below it the code adds `<satellite>/<YYYY>/<MM>/<DD>/`
  from sanitized parts. No symbolic link is followed below the root.
- **Names** come from `export::file_name`. The extension comes from a closed list by format (`png, jpg, gif, webp, txt, json, csv, nc`; else
  `bin`): what is received can never become an executable, a script or a shortcut in a shared folder.
- **Writing:** temporary file created new in the same directory, flushed, then given its final name without replacing. Where the
  file system offers no such step, the name is checked and then renamed; the remaining race is documented. A leftover temporary
  file of the application is the only thing it ever removes.
- **Collisions:** the same content (size and SHA-256) counts as done and is not written again; different content gets `-2` to `-99`,
  then the item fails. Nothing is overwritten.
- **Space:** `storage.minFreeMib` applies to the volume of the root; below it the rule waits and says so. **The application never deletes
  an exported file**: rotation belongs to the operator, and the interface says so.
- **Runner:** one low-priority thread, a queue of 256 identifiers; a full queue drops and counts, and the next pass finds what was dropped
  through the records. Only complete images; one record per rule and product makes it once across restarts.

### 5. Load

Exports and hooks rank with "update of operational information" (level 5 of
[controlled degradation](../data-flow.md#controlled-degradation)): `reduced` lengthens the pauses, `minimal` stops starting work, and
the records and queues resume it. They subscribe to index events and add nothing to the acquisition, signal, decoding or
storage segments. An interactive export is of the heavy rate class.

### 6. Webhook

- **Destination:** decision 5 of ADR-039 unchanged: one saved address per hook, off by default, inside addresses refused unless
  that hook has `allowPrivate`, link-local always refused, the checked address is the one connected to, no redirect, no proxy, deadline of
  20 s, answer body not read. No request of the API carries an address; the test uses the saved hook, one at a time.
- **Authentication:** a secret header (name configurable, default `Authorization`), as the alert webhook. No signature in this version: it
  would need a new dependency (`hmac`). Over `http://` the secret is visible on the network, and the editor says so.
- **The secret** is in the `secrets` table of ADR-015, write-only, and is stored **with the origin (scheme, host, port) it was set for**. It is
  sent only to that origin: after the address changes the hook reports that the secret must be set again and sends nothing.
  Removing the hook removes the secret.
- **Message** `swr.hook` v1: `format, version, event, test, deliveryId, sentAtUtc` and `product` with `id, satellite, type, channel, region,
  timeUtc, status, sizeBytes, sha256` and the relative address of the resource; for `export.written`, the root identifier and the relative path.
  Events: `product.stored`, `product.completed`, `export.written`. `deliveryId` is the same in every retry. No station
  name, location, absolute path, client address, secret or image content.
- **Bounds:** 16 hooks; per hook a queue of 64 (a full one drops the oldest and counts), one delivery at a time, 60 messages a minute and
  the four attempts of the alerts. At most four deliveries at once in the application.
- A hook only informs: nothing the receiver answers changes the station.

### 7. Permissions

**No new permission.** The set stays at 30 of its 32 bits.

| Action | Permission |
|---|---|
| Export of the reception history | `receptions.view` (it holds nothing the list does not show) |
| Product list, metadata document, NetCDF | `images.export` |
| Export rules, hooks and their state | `config.view` |
| Change rules, roots and hooks; preview, run now, test, secret | `config.change` |

Saved connections already work this way (*Test connection* of the remote sources). **For task 360:** both free bits are left to the
public API. The mask is a private `u32` of `swr-auth` and clients receive names, so widening it to `u64` changes no contract and is the
answer if more than two are needed. A scope of a token that covers exports maps to the permissions above.

### 8. Local commands — decided: not allowed (owner, 2026-12-23)

**Decision of the owner: local command hooks are not allowed.** No hook runs a program of the station, no command file or start-up
argument exists, and **FILE-2 stays as written** (no external process is started with input from the network or the air). Hooks are
webhooks only (decision 6). Task 357 is closed as not done, and 358 and 359 leave the command out. The text below is kept as the record of what
was proposed and refused; it is **not in force** and must not be implemented without a new ADR approved by the owner.

A command hook would have amended **FILE-2**, which today forbids starting an external process with operator input. Proposed text (refused):

> No shell command is built with external data, and no external process is started with input from the network or the air. The one
> exception is a command the host administrator declared in the command file of the station (FILE-7).

Proposed control **FILE-7** and design:

- **Declaration** only in a JSON file on the station, named by a start-up argument (`--hook-commands <file>`). There is no default
  path and no configuration key, so without that argument the feature does not exist. The API, a configuration change and a restored backup
  can neither write the file nor point to another one. It is read once at start-up.
- **File check:** regular file, not a link, owned by the service account or root/Administrators, not writable by anyone else, as its
  directory. The same for each program, checked again before each run. A failure disables the command and says why.
- **An entry:** identifier, description, absolute program path, fixed argument list, fixed environment, time limit (1 to 300 s,
  default 30). At most 16 entries. A program of the search path, a relative path and, on Windows, anything but an `.exe` are refused.
- **No shell.** An argument is replaced only when the **whole** argument is a placeholder, and only by values the station makes
  itself: `{id}`, `{event}`, `{timeUtc}`, `{path}`. None can begin with `-`. Values that come from the air (satellite, channel, region, type,
  title) go only into environment variables of a closed list (`SWR_…`), without control characters and at most 1 KiB each, so they can never be read as
  an option of the program.
- **Process:** environment emptied except the closed list, the declared entries and what the system requires; no standard input; own
  working directory; lower priority; no window; the process tree ended at the time limit. One process at a time, a queue of 16, and
  8 KiB of output kept, scrubbed, for the state.
- **Interface:** a hook names a command by its identifier; the browser sees identifier and description, never the program or its
  arguments. No test run from the web in this version.
- **What remains.** A declared program runs with every right of the service account, the credential store included: it is trusted code of the
  host administrator. On Linux a child that leaves the process group survives the time limit unless the service manager ends it.

**Questions for the owner.** (a) *Answered 2026-12-23: refused.* 357 closes as not done and 358 leaves the command
out; the webhook covers most uses. (b) *Still open, separate from this decision:* The review found that `images.animationFfmpegPath` (task 222) already lets an administrator choose
in the browser, or through a restored backup, an absolute program path that the station runs. The arguments are fixed and there is no shell, but the
program is operator input and FILE-2 records no exception for it. Recommendation: move that path to the same kind of start-up
declaration, or record it as an accepted exception. This ADR changes nothing about it.

### 9. Configuration

Two additive sections with defaults; `schemaVersion` does not change.

| Option | Default |
|---|---|
| `exports.enabled` | `false` |
| `exports.roots.<id>.path` | none |
| `exports.rules.<id>`: `name`, `enabled`, `source` (`products`, `receptions`), `satellites`, `regions`, `channels`, `products`, `productTypes`, `enhancementRules`, `formats`, `metadata`, `root`, `folder`, `trigger` (`arrival`, `daily`), `time` (`HH:MM`, station time zone) | none (32 at most) |
| `hooks.enabled` | `false` |
| `hooks.items.<id>`: `name`, `enabled`, `kind` (`webhook` only; a command hook is refused, decision 8), `events`, the same selector, `url`, `allowPrivate`, `headerName` | none (16 at most) |

A `receptions` rule is always daily and writes the previous UTC day. A rule whose root does not exist in the section is a warning and
an unavailable destination, not an invalid document. **Restore of a backup:** `exports.enabled`, `exports.roots` and `hooks.enabled` are machine-local, like
`general.dataDir`, and keep the value of the station, so a restored archive cannot switch exports or hooks on or choose a folder.

## Threats

T29 to T34 of the [threat model](../../security/threat-model.md#threats-and-controls), answered by NET-9 (extended), FILE-6, OPS-8. FILE-7 was
not created (decision 8) and T33 keeps only the case of `images.animationFfmpegPath`.

## Consequences

- The export is large where NetCDF is chosen; the space guard stops it before it harms reception.
- A changed webhook address needs the secret again, unlike the alert webhook, whose behaviour stays as it is.
- An apostrophe in front of a few text cells is visible to a script that reads the CSV; JSON is the exact form.

## Alternatives considered

- **A new crate `swr-export`:** three small writers whose rows belong to two existing crates.
- **netCDF-4 through `netcdf`, or `netcdf3`:** see the evaluation.
- **Free destination folder in a rule:** a rule editor would become a way to write anywhere; roots make the places few and visible.
- **Replacing or rotating exported files:** other tools use them; deletion outside the data directory is not the station's to do.
- **A permission `exports.manage`:** every action already belongs to the administrator, and it would use half of the free bits.
- **Commands in `satwebreceiver.json` or edited in the browser:** a stolen administrator session would run programs on the host.
- **A shell line with escaping:** differs per platform and shell, and one mistake runs what a transmitter sent.

## Sources

Read on 2026-12-23: [CF Conventions](https://cfconventions.org/cf-conventions/cf-conventions.html) (sections 2.2 and 8.1, appendix F
*Geostationary projection*, revision history); [NetCDF file format specifications](https://docs.unidata.ucar.edu/netcdf-c/current/file_format_specifications.html)
(classic and 64-bit offset formats).

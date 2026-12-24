# Retention of received files

How the station deletes received files, how it stores image originals again in a smaller lossless form, and the
guarantees around both (tasks 171, 223 and 257). Requirement:
[../requirements/backup.md](../requirements/backup.md#retention); security rule OPS-6 of
[../security/baseline.md](../security/baseline.md). Implementation: [swr-storage](../modules/swr-storage.md#retention);
configuration schema: [swr-config](../modules/swr-config.md#storage-options-task-233); endpoints:
[swr-api](../modules/swr-api.md#retention). Operator guide: [../user-guide/retention.md](../user-guide/retention.md).

## Guarantees

- **Nothing is deleted or changed without a configured and enabled policy.** The only policies a configuration has
  without writing them are the four of the [USRG composites](#short-retention-of-the-usrg-composites) (task 431); a
  configuration that has the key `storage.retentionPolicies`, even `{}`, replaces them and then nothing is deleted
  without a policy the administrator wrote. The disk-space
  guard never deletes ([storage.md](storage.md)): low space only raises its state.
- A policy is **created disabled** and is **enabled only by the enable command**, which needs the digest of the
  policy's preview: the interface shows the preview and asks for confirmation first. Saving the `storage` section with a
  new policy enabled, or with a disabled one switched on, is refused (`config.retention_enable_requires_preview`). A
  change of what a policy selects (area, selectors, action or criterion) disables it again; renaming it or changing its
  schedule does not.
- **Preview and run use one evaluation.** A run evaluates the policy again before every batch of 50 files and never
  uses a list a client sent, so it removes exactly what the preview of the same store lists.
- Every removal is **audited**: one `Storage` log line (area and path relative to the area, size, policy, criterion)
  and one row of the retention history in the database; every run records start, end, policy, trigger, outcome,
  files removed, octets released and errors.

## Policies

`storage.retentionPolicies` is an object of policies by identifier (lowercase letters, digits and hyphens, at most 64;
at most 32 policies):

```json
"retentionPolicies": {
  "old-text": {
    "name": "Old text and DCS", "enabled": false, "action": "delete", "area": "products",
    "satellites": ["goes-18", "goes-19"], "productTypes": ["emwin-text", "unhandled-dcs"], "statuses": [],
    "maxAge": { "value": 12, "unit": "hours" },
    "schedule": { "every": 30, "unit": "minutes" }
  }
}
```

| Option | Meaning |
|---|---|
| `name` | Shown to the operator, 1 to 64 bytes |
| `enabled` | Whether the policy runs; absent is `false` |
| `action` | `delete` (absent is `delete`), `reduce` ([below](#reduced-fidelity-archival); area `products`, criterion `maxAge` of at least 7 days, no status, plus `scaleDivisor`, `encoding`, `quality`), or `compactLossless` ([below](#lossless-compaction); area `products`, criterion `maxAge` and no `statuses` only). `reduce` (task 224) is reserved and refused as not implemented |
| `area` | `products` (received originals), `derived` (derived versions) or `all` |
| `satellites`, `productTypes` | Selector **sets** (task 257): only the files of those satellite profiles or product types; empty or absent selects all. At most 64 each; kept sorted without repeats |
| `statuses` | Selector set of the reception status in the image index: `complete`, `incomplete`; empty or absent selects any. A file the index does not know (an EMWIN file, a text, a DCS file) has no status and is **never selected by a status policy**; a product `in_progress` is never selected whatever the policy says. Not available to a compaction |
| `rule` | Optional (task 249): only the derived versions one rule of automatic enhanced products made, by the identifier of the rule (for example `fc`); absent: every file. Meaningful with the area `derived` or `all` |
| one of `maxAge`, `maxTotalMib` (1–2^30), `maxFiles` (1–10^9) | The criterion: files whose product time is older than the age; the oldest files beyond the total size of the target; the oldest files beyond the number of files of the target. `maxAge` is `{ "value": N, "unit": "minutes" \| "hours" \| "days" \| "weeks" }`, from **5 minutes** to 100 years (36 500 days) |
| `schedule` | Optional: how often **this** policy runs, `{ "every": N, "unit": "minutes" \| "hours" \| "days" \| "weeks" }`, from 5 minutes to 52 weeks. Absent: every `storage.retentionIntervalMinutes` |

Two policies with the same action, area, selector sets, status set and kind of criterion contradict each other and are
refused (`config.retention_conflict`); the sets must be equal for that, so a policy over one satellite and another over
two do not contradict each other. `storage.retentionIntervalMinutes` (5 to 10 080, default 60) is the interval of a
policy that has no `schedule`. Both options apply without a restart.

## Short retention of the USRG composites

USRG GeoColor and USRG GeoFusion (task 381) make two files of about 49 MB for each full disk: close to 5 GB a day with a
visible full disk every 30 minutes. A configuration **without** the key `storage.retentionPolicies` therefore has four
enabled policies, one for each rule of the composites (`usrg-geocolor`, `usrg-geofusion` and the forms for the relayed
Himawari-9, `usrg-geocolor-himawari9`, `usrg-geofusion-himawari9`), keyed `composite-<rule>`: action `delete`, area
`derived`, selector `rule`, criterion `maxAge` of **2 days** (about 10 GB of composites at most; the value is the
constant `COMPOSITE_RETENTION_DAYS`). The plain false-colour products and every other product are not selected. A
composite already stored is covered at the next pass (every `retentionIntervalMinutes`, no migration), and a deleted
composite leaves the gallery and the product list like any retained product. They show in the retention panel with the
other policies, where the administrator changes the age, disables or deletes them; saving the document writes them to the
file, and a file with the key (even `{}`) keeps exactly what it says. A station whose file already has the key is not
changed: add the policies there if wanted.

### Shapes before task 257

A file or a request in the earlier shape still loads: `satellite` and `productType` (one text or `null`) are read as
one-element sets, and `maxAgeDays` (1–36 500) as `maxAge` in days. The configuration is **written in the new shape**
(saving rewrites it), the API accepts both shapes in a save and always answers in the new one, and a request that
mixes the old and the new key of one selector, or two criteria, is refused. The policy digest of the preview changed
with the shape (it is made from the sets, the statuses and the criterion in words): a preview shown before the update
must be made again. No database change is needed: the policies live in the configuration, and the run history keeps the
criterion text it recorded (`maxAgeDays=30` for an old run, `maxAge=30 days` for a new one).

### Schedule of each policy

The scheduler thread keeps, for every enabled policy, the time its count started: when it first saw the policy enabled,
or when its last scheduled run ended. The policy runs when its own interval has elapsed since then (a policy without a
`schedule` uses `storage.retentionIntervalMinutes`). Disabling or removing a policy forgets its count, so enabling it
again starts a new one. A manual run does not move the count. The state resource's `nextRun` is the earliest of the
enabled policies (`null` when none is enabled).

### Product types of the form

`GET /api/v1/storage/retention/product-types` (permission `config.view`) lists what the form offers, never typed:
`{ items: [{ productType, group, count, bytes, deliverable }] }` by name. It is the union of the types present in the
store (products and derived versions, with their counts and sizes from the references) and the types the receiving
plugin can deliver (`swr_plugin_goes_hrit::selection::PRODUCT_TYPES`, which holds every type of the plugin's
`OUTPUT_FORMATS` that is a stored file and classifies it). `group` is `images` for the satellite images and the original
image files (`image-abi`, `image-nws`, `image-other`, `lrit-image`) and `other` for everything else; a type only the
store knows is `images` when the image index records one of its files as an image, never guessed otherwise.

## Ready choices of the Simple mode

The Simple mode of Configuration → Storage shows four choices, each with a switch (task 257). A choice is an **ordinary
policy** saved under a fixed identifier, listed and editable in the Advanced mode; the Simple mode keeps no rule of its
own. Every choice is saved disabled and enabled only after its preview, like any policy.

| Choice | Identifier | Policy |
|---|---|---|
| Delete files that are not images | `simple-non-images` | area `products`, `productTypes` = the types of the group `other`, `maxAge` 5 minutes ("any age": the shortest the server accepts; what is stored in the last 10 minutes is protected anyway) |
| Delete incomplete images | `simple-incomplete-images` | area `products`, `productTypes` = the types of the group `images`, `statuses` `incomplete`, `maxAge` 5 minutes |
| Delete received images older than N days or weeks | `simple-old-images` | area `products`, `productTypes` = the image types, `maxAge` N days or weeks |
| Keep at most N GiB | `simple-size-cap` | area `products`, all types, `maxTotalMib` = N × 1024 |

Switching a choice on saves the policy and asks for its preview (*This would delete N files (X)*). Nothing is deleted
until a button confirms it: **Delete now** enables the policy with the digest of the preview, requests a run, waits for
that run to end in the history, and switches the policy off again (a one-time cleaning); **Keep deleting
automatically** enables it with the same digest and requests the run, and the policy stays enabled at the default
interval. When nothing is selected only the second button is offered. A choice that is on locks its numbers: switch it off
to change them. The list of non-image types is the types present at the time plus those the plugin can deliver, so it
also covers files that arrive later while *Keep only images* is off. With `storage.keepOnlyImages` on (task 255) the form
says *New files that are not images are no longer stored; this cleans what was stored before.*

## What a policy selects

From the stored-file references (`stored_files`) of its area and selectors, **oldest first** (product time, then
identifier). Sizes and counts are those of the references; the preview also shows the size of each file on disk and
says *unavailable* when the file is missing (never estimated). Never selected (protection rules):

- a file stored less than 10 minutes ago (it may still be completed or indexed);
- a product of a reception in progress (`receptions.end_reason` is empty) or an image still in reception
  (`product_index.reception_status = in_progress`);
- a reference whose path is not a plain relative path; at removal, a symbolic link, something that is not a regular
  file, or a file whose real location is outside the directory of its area is refused and logged
  (`outside_data_root`). The products directory may be configured outside the data root (`storage.productsDir`):
  its files are inside *their area* and are candidates.

For a size or count criterion the protected files still count in the totals; a file a run could not remove counts as
handled, so a failure never makes the run remove a newer file instead.

## A run

On the `swr-retention` thread (low priority), at the interval of each enabled policy ([schedule](#schedule-of-each-policy))
and on demand for one enabled policy (the run command needs the digest of the preview). Between batches it waits while the product store has
products queued (writes come first), and it stops at the batch boundary when the policy is disabled or changed or the
application stops. For each file: its derived versions first, then its metadata record (`<name>.record`), the file
(read-only originals are made writable first), then in one transaction the index row, the reference (its metadata,
history and tile access go with it) and the history row; then its thumbnails and renditions in the cache, and the
`product removed` event for the image index (the gallery is told). A file whose removal fails keeps its reference; the
failure is a `RemovalFailed` log warning and a `failed` history row. After 100 failures the run ends with `error`.

A run interrupted by a stop or a crash is closed as `interrupted` at the next start (log warning). What it removed is
recorded; what it did not reach is selected again by the next run, and a reference whose file is already gone is
removed then. The retention state is `Stopped` with no enabled policy, `Available` when policies are enabled and idle,
`Running` during a run, `Error` (`storage.retention_failed`) after a run that ended with an error, until the next run.

## Lossless compaction

Owner decision of 2026-11-14 ([ADR-021](../architecture/decisions/ADR-021-image-storage-tiers-and-reduced-fidelity-archival.md)
item 3, task 223). The action `compactLossless` stores an image original again as **lossless WebP** when that is smaller,
after checking that its decoded pixels are identical. No pixel is lost; the file is no longer the PNG that was received
(the bytes change, the picture does not).

```json
"retentionPolicies": {
  "compact-old-images": {
    "name": "Compact images older than 30 days", "enabled": false, "action": "compactLossless",
    "area": "products", "satellites": [], "productTypes": ["image-abi"], "statuses": [],
    "maxAge": { "value": 30, "unit": "days" }
  }
}
```

The policy takes the same fields as any other, with two restrictions the validation enforces: the area is `products`
and the criterion is a **maximum age** (5 minutes or more), with no status. It is created disabled and enabled only after its preview,
exactly like a deletion.

**What it selects.** The same evaluation as every action (oldest first, protected files never selected), and from those
only the images the compaction takes: the index says it is an image (`media`) whose format is `png` (the lossless
format of task 085) and whose bit depth is 8 or fewer, not a derived version, status not `in_progress` and not
`reduced`, not already compacted, and not looked at before and left as received. A 10-bit or 16-bit image, an image
whose PNG carries anything besides its pixels (colour, interlacing, extra chunks) and anything that is not an image are
not selected or are left as received.

**What it does to each file**, in this order (`swr-storage`, [compaction](../modules/swr-storage.md#lossless-compaction)):

1. The file is read and its SHA-256 must be the one the reference records; a file that no longer matches is damaged or
   was changed and is left alone (`checksum_mismatch`, counted as an error).
2. It is decoded to its samples and encoded as WebP; the encoder's output is **decoded again and compared with the
   samples, pixel by pixel**. One difference discards it (`verify_failed`).
3. It must be at least **2 % smaller**. If not it is discarded, the file stays as received and the reference is marked
   (`compaction_skipped`): it is not tried again.
4. The new file is written beside the original under a hidden name, synchronized, **read back** and checked again (its
   checksum, and its decoded pixels against the pixel checksum of the original).
5. The original is renamed to a hidden backup name, the new file takes its place, and **one transaction** updates the
   reference (new size and checksum, `received_checksum` = the checksum of the bytes as received, `pixel_checksum`,
   `compacted_at`), the index format (`webp`) and the product history (entry `compacted`, with the sizes before and
   after, the policy and the pixel checksum). Then the backup is removed.

The **path and the identifier of the file do not change**: the identifier derives from the path, and the metadata record
(`<name>.record`), the thumbnails and the renditions are named by it. The file keeps its name (for example `….png`);
the content is WebP, which the index (`format`), the media type served and the name offered for download
(`….webp`) say. Renditions are **not regenerated**: the pixels are the same, the thumbnail, the preview and the zoom
tiles in the cache stay valid (the tile manifest compares with the checksum of the received bytes too), and when they are
made again from the WebP they are byte for byte the same.

**Failure.** The original is never lost: any failure before the transaction leaves the original in place and removes
what was written. A failed verification is logged in the `Storage` category as an **error**, counted
(`compaction.verify_failed`, in the retention status) and the file is not tried again. A failed reference update puts
the original back. After 100 failures a run ends with `error`.

**A stop or a crash during a compaction** is settled at the next start, before anything runs, from the journal
(`retention_compactions`: a row is `pending` from before the first byte is written until the reference is updated):
before the transaction the original is restored (a hidden new file is removed, a backup moved back), after it the
backup is removed and the compaction stands; a state that is neither (for example both files differ from what the
journal says) is left exactly as found, reported `unresolved` and looked at again at the next start. This is the entry of
the compaction in the recovery after an unexpected shutdown (task 158 registers `swr_storage::compaction::recover_blocking`
in its contract; until then the retention calls it itself at its start).

**Preview.** Besides the current size of each candidate, the preview of a compaction **really encodes up to 5 of the
candidates in memory (nothing is written)** and extends the saving to everything selected. It is labelled "estimate from
N samples" and is an estimate: the real saving is what the run records.

**Audit.** The run row counts files compacted (`files_removed`), octets saved (`bytes_released`), files left as received
(`files_skipped`) and errors; `retention_compactions` has one row for each file (sizes, checksums, outcome `compacted`,
`skipped`, `failed` with its reason); the `Storage` log has one line for each file.

**What the images give.** Lossless WebP is not always smaller than a PNG: on the reference images of the project it saves
little and often less than the 2 % threshold (measurement in [swr-image](../modules/swr-image.md#lossless-compaction)). The
action is kept and the operator decides; the preview says what the saving would be before anything runs.

## IQ recordings

The IQ recordings (task 064) are written by their own writer and have **no stored-file reference**: retention never
deletes them (it never deletes by path). Recordings get retention only if a later task registers them in the
references.

## Reduced fidelity archival

Task 224, [ADR-021](../architecture/decisions/ADR-021-image-storage-tiers-and-reduced-fidelity-archival.md) item 4. The
action `reduce` **replaces an image original irreversibly** by a smaller version. Like every action it is created
disabled and needs the preview of the API to be enabled or run.

```json
"archive-old-images": {
  "name": "Half resolution after 90 days", "enabled": false, "action": "reduce",
  "area": "products", "satellites": [], "productTypes": ["image-abi"], "statuses": [],
  "maxAge": { "value": 90, "unit": "days" }, "scaleDivisor": 2, "encoding": "jpeg", "quality": 85
}
```

Parameters (`config.*` problems at the key): `scaleDivisor` is `1`, `2` or `4` (required); `encoding` is `jpeg` (with
`quality` 60 to 95, required) or `webpLossless` (no `quality`); `scaleDivisor` 1 with `webpLossless` is refused
(`config.not_allowed_value` at `encoding`: that is the [lossless compaction](#lossless-compaction)); the age must be at
least 7 days (`config.out_of_range`); the area, the criterion and the statuses are restricted as for a compaction; the
three keys are refused on another action.

**What it takes.** The index says it is an image (`media`) in `png` or `webp`, not already reduced, not the derived
version of another product, with no derived version stored in the last 24 hours, and not looked at before with the same
parameters and left as it was. With `webpLossless` only a grey image of 8 bits or fewer is taken. A refused image
(colour with transparency, a format that cannot be read) or one that would not be at least 2 % smaller is marked in
`reduction_skipped_*` with the parameters (`2|jpeg|85`) and is tried again only when the parameters change.

**What it does to each file.** The same path as the compaction (journal `retention_compactions`, hidden
`.compacting` and `.original` siblings, the reference changed only `WHERE checksum = <old>`), with a reduced image in place
of a recompressed one. The index row becomes `reception_status = 'reduced'` (the status that was there is kept in the
record), `format` `jpeg` or `webp`, the new `width` and `height`, `bit_depth` 8; `received_checksum` and `pixel_checksum`
are cleared; `stored_files.reduction` keeps a JSON record: the parameters (`scaleDivisor`, `encoding`, `quality`,
`toneMapped`), the new size, the time and `previous` (bytes, dimensions, checksum, status, format and bit depth of the
original). The renditions and thumbnails of the product are deleted and regenerated from the new file; the history gets a
`reduced` entry. A re-index keeps the status and the dimensions of a reduced image. The audit is the one of the compaction
(outcome `compacted` in the journal; the run counts files in `files_removed` and octets in `bytes_released`).

**A stop or a crash** is settled at the next start by the same recovery as the compaction. **Preview**: up to 5 files are
really reduced in memory to give the estimate; the run may still leave an image as it is when it turns out not to be smaller.

**What does not follow.** A reduced image is `reduced`, not `complete`: enhanced and automatic products that ask for a
complete image do not use it. The public gallery and the export treat it as complete.

## Backup

The history is in `retention_runs`, `retention_removals` (migration 7) and `retention_compactions` (migration 8). It
cannot be rebuilt from the files, so it is part of the database backup: the logical export covers every table (tested),
which is the backup set of task 030. The checksum of the bytes as received and the checksum of the pixels of a compacted
file are columns of `stored_files` (migration 8), also in the export; the reduction record and the marks of images left as
they were are columns of migration 21 (`reduction`, `reduction_skipped_at`, `reduction_skipped`, `reduction_skipped_key`).

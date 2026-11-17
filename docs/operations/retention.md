# Retention of received files

How the station deletes received files, and the guarantees around it (task 171). Requirement:
[../requirements/backup.md](../requirements/backup.md#retention); security rule OPS-6 of
[../security/baseline.md](../security/baseline.md). Implementation: [swr-storage](../modules/swr-storage.md#retention);
configuration schema: [swr-config](../modules/swr-config.md#storage-options-task-233); endpoints:
[swr-api](../modules/swr-api.md#retention). Operator guide: [../user-guide/retention.md](../user-guide/retention.md).

## Guarantees

- **Nothing is deleted without an explicit, configured and enabled policy.** The default configuration has no
  policy (`storage.retentionPolicies` is `{}`); a configuration without the key behaves the same. The disk-space
  guard never deletes ([storage.md](storage.md)): low space only raises its state.
- A policy is **created disabled** and is **enabled only by the enable command**, which needs the digest of the
  policy's preview: the interface shows the preview and asks for confirmation first. Saving the `storage` section with a
  new policy enabled, or with a disabled one switched on, is refused (`config.retention_enable_requires_preview`). A
  change of what a policy selects (area, selectors, action or criterion) disables it again; renaming it does not.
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
  "old-images": {
    "name": "Old images", "enabled": false, "action": "delete", "area": "products",
    "satellite": "goes-19", "productType": null, "maxAgeDays": 30
  }
}
```

| Option | Meaning |
|---|---|
| `name` | Shown to the operator, 1 to 64 bytes |
| `enabled` | Whether the policy runs; absent is `false` |
| `action` | `delete` (absent is `delete`). `compactLossless` (task 223) and `reduce` (task 224) are reserved and refused as not implemented |
| `area` | `products` (received originals), `derived` (derived versions) or `all` |
| `satellite`, `productType` | Optional selectors: only the files of that satellite profile or product type (`null` or absent: all) |
| one of `maxAgeDays` (1–36 500), `maxTotalMib` (1–2^30), `maxFiles` (1–10^9) | The criterion: files whose product time is older than the age; the oldest files beyond the total size of the target; the oldest files beyond the number of files of the target |

Two policies with the same action, area, selectors and kind of criterion contradict each other and are refused
(`config.retention_conflict`). `storage.retentionIntervalMinutes` (5 to 10 080, default 60) is the interval of the
scheduled evaluation. Both options apply without a restart.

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

On the `swr-retention` thread (low priority), at the interval for every enabled policy and on demand for one enabled
policy (the run command needs the digest of the preview). Between batches it waits while the product store has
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

## IQ recordings

The IQ recordings (task 064) are written by their own writer and have **no stored-file reference**: retention never
deletes them (it never deletes by path). Recordings get retention only if a later task registers them in the
references.

## Backup

The history is in `retention_runs` and `retention_removals` (migration 7). It cannot be rebuilt from the files, so it is
part of the database backup: the logical export covers every table (tested), which is the backup set of task 030.

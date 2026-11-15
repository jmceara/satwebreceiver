# ADR-025 — Product storage policy

- **Status:** Accepted
- **Date:** 2026-11-15 (task 087)

## Context

Task 168 gave the station a minimal product store; task 087 makes it the Storage Manager's file layer. Five
choices go beyond what [ADR-006](ADR-006-persistence.md) says (files for products, a database for their
references) and are recorded here so that the tasks that read the layout (088 image index, 170 reception history,
171 retention, 219 renditions) rely on them.

## Decision

1. **Names are sanitized, not refused.** Names come from the air. A name outside an allow-list (letters, digits,
   `.`, `_`, `-`) is mapped to one, never rejected: a refused product is lost, a renamed one is kept and
   found by its metadata. The result always stays inside its directory (proved by a property sweep).
2. **A name is never overwritten and a repeat is a no-op.** The same name with the same size and SHA-256 is the
   same product (idempotent); other content takes a numbered name and is logged.
3. **The file is the source of truth; the reference follows it.** A product is written to `tmp/`, synchronized,
   renamed, made read-only, and only then referenced in the database. A file without a row is repaired by
   re-indexing; a row never exists without its file. A database that does not serve never stops the store.
4. **The disk-space guard drops, it does not hold.** Below the configured minimum free space a new product is
   **not stored**: it is counted, reported once and the state is `Error`. Holding it would fill the queue and
   push backpressure to the processing queue, which drops sample blocks: it would trade a complete product for a
   gap in the reception. The guard never deletes anything; deletion belongs to retention (task 171).
5. **Paths in the database are relative to the area directory**, not to the data root: `storage.productsDir` (task
   233) may put `products/` on another disk, so the area directory is the base that can be relocated. The date
   directory is the UTC time of the product when it carries one, otherwise the reception time, and the reference
   records which.

## Consequences

- Originals are immutable: the store has no operation that changes or deletes a file (checked by checksum in the
  tests); retention is a separate, explicit task.
- Task 088 can rebuild the index from the files and their `.record` beside them, and subscribes to
  `ProductStore::stored_events()` for new files.
- The layout version (`LAYOUT_VERSION`) is stored with every reference; a different shape is a new version, never
  an edit.
- The layout of task 168 (`<plugin>/<satellite>/<date>/<type>`) is replaced; files written under it are not
  moved.
- A product lost to the guard is lost for good: the operator is told by the state, the log and the counter, and
  must free space or lower the minimum; this is the one deliberate loss of the storage path.

## Alternatives considered

- Refuse unsafe names (task 168): simpler, but loses products with odd names.
- Hold products while the disk is full: no loss in the store, loss in the reception instead.
- Delete the oldest files to make room: a decision the operator never took; retention policies are explicit
  (task 171).
- Paths relative to the data root: breaks when the products directory is outside it.

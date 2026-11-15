# swr-storage

Storage Manager (`crates/swr-storage`), layer 1 ([modules.md](../architecture/modules.md)).

## Purpose

See the conceptual contract of the module in [modules.md](../architecture/modules.md).

## Layer and allowed dependencies

Layer 1. May depend on: `swr-core`, `swr-config`. The rule is enforced by the manifest and by the test
`crates/app/tests/dependency_direction.rs`.

## Exclusive resource

The SQLite database and the file layout on disk.

## Current state

`Available`, with one part delivered: the **minimal product store** (task 168), which writes received
products and their metadata records to the data directory. The SQLite database, the product index, retention
and storage limits are not implemented (tasks 087, 171, 088): nothing here deletes or indexes.

## Product store

`src/products.rs`. `ProductStore::start_at(root, StoreOptions, &ThreadManager)` starts one writer thread
(`swr-products`, role `Storage`) behind a bounded queue (`Reject` policy; the composition root sizes it with
`productQueueCapacity`). `offer(StoredProduct)` never blocks and never touches the disk: it queues the
product or hands it back when the queue is full, over its byte budget, or the store is stopped. **Byte budget**
(`StoreOptions::max_queued_octets`, default `DEFAULT_MAX_QUEUED_OCTETS`, 64 MiB, two of the largest file units;
[ADR-022](../architecture/decisions/ADR-022-file-unit-bound.md), task 229): the octets of the products and records queued
or being written; a product that would pass it is refused (`refused`, and `over_budget`), unless nothing is queued, so a
product larger than the budget is still stored. `StoreStatus` gives `queued_octets` and `max_queued_octets`. The caller (the product sink of a
pipeline, [app.md](app.md#product-output)) turns a refusal into backpressure, so a slow or failing disk
never reaches acquisition ([data-flow.md](../architecture/data-flow.md)).

**Product** (`StoredProduct`): `plugin`, `satellite` (optional), `kind` (product type), `name`, `bytes`,
`record` (the text of its metadata record) and `received` (wall clock).

**Directory layout**, under the products directory (`<products>`; `<data>/products` unless
`storage.productsDir` says otherwise, task 233; `ProductStore::start(data_dir, ...)` is `start_at(data_dir/products, ...)`):

```
<products>/<plugin>/<satellite>/<YYYY-MM-DD>/<kind>/<name>
<products>/<plugin>/<satellite>/<YYYY-MM-DD>/<kind>/<name>.record
```

The root is chosen by the composition root and every path below it is built from safe components only, so the
confinement rules below hold for any root (tested with an absolute root outside the data directory).
`set_directory(dir)` changes the root for the products offered from then on and moves nothing; it is refused
while products are queued or being written, so a product is never written to a directory other than the one in
force when it was offered. `directory()` returns the root in force.

`<satellite>` is the satellite profile identifier, or `unknown-satellite` when the pipeline has none; the
date is the reception date in UTC; `<kind>` is the product type (`emwin-text`, `lrit-dcs`, …). The record is
written by whoever produced the product (its format belongs to the producer:
[swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#emwin-processing)); the store writes it unchanged beside the
product, so that the index of tasks 087 and 088 can take in what was received before it existed.

**Rules.**

| Rule | How |
|---|---|
| Path confinement | Every component (plugin, satellite, kind, name) must be a plain file name: letters, digits, `.`, `_`, `-`, starting with a letter or a digit, not ending with a dot, not a Windows device name (`CON`, `NUL`, `COM1`…), at most 64 bytes (240 for the name); a name ending in `.record` or `.part` is refused. Anything else is rejected (`storage.unsafe_product_name`), counted, and nothing is created |
| Atomic write | Product and record are written to `.<name>.<pid>-<n>.part` in the destination directory, synchronized, then published under their names; a `.part` file is never a product. A failed attempt removes only its own partial files |
| No overwrite | Publication is a hard link, which fails when the name exists (where the file system has no hard links: existence check, then rename). A name already taken, by a product or by a record, is numbered before its extension: `name~1.TXT`, `name~2.TXT`… up to 9 999, then `storage.too_many_duplicates` |
| Nothing deleted | No published file is ever removed or changed |
| Failure | A write that fails (disk full, permission, missing volume) is retried every second with the same product: the queue fills and the producer is refused. Nothing is lost while the store runs. `StoreEvent::Failing` (with the system's error kind, never a path) and `Recovered` are published on the transitions only |
| Shutdown | `shutdown(deadline)` closes the queue, writes what is queued and joins the writer; products that still cannot be written are counted as `abandoned` (`StoreEvent::Abandoned`) |

**Status** (`StoreStatus`, atomics): `written`, `bytes`, `rejected`, `failed_attempts`, `failing`, `abandoned`,
`refused` (offers handed back), `queued`, `capacity`, `last_written`. Helpers: `is_safe_component`,
`is_safe_product_name`, `relative_directory`, `utc_date`, `utc_timestamp`.

## Planned

SQLite store, product index and retention: Phase 3 and M3 tasks (087, 171, 088).

## Errors

Error type `StorageError` (`src/error.rs`), convertible into `swr_core::Error`.

| Code | Class | Meaning |
|---|---|---|
| `storage.not_implemented` | `not_implemented` | The feature does not exist yet in this version |
| `storage.invalid_capacity` | `invalid_input` | A product store was asked for with a queue of no capacity |
| `storage.thread_unavailable` | `internal` | The system refused the writer thread |
| `storage.unsafe_product_name` | `invalid_input` | A path component of a product is not a plain file name |
| `storage.too_many_duplicates` | `invalid_input` | Every numbered name of a product is taken |

## Tests

`cargo test -p swr-storage`: the descriptor; safe names, numbering and UTC dates (unit tests);
`tests/products.rs`: the layout and the record beside the product; hostile metadata (traversal, absolute and
drive paths, separators, hidden and device names, control characters, hostile plugin, satellite and kind)
creates nothing anywhere; an existing file, ours or foreign, and a lone record are never overwritten; an
interrupted write leaves only partial files and the product is written whole once the medium recovers, with
the `Failing` and `Recovered` events; a full queue refuses without waiting and a stop abandons what cannot be
written; a stop writes what is queued; a queue needs a capacity.

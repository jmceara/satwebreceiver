# app (`satwebreceiver`)

Binary crate `crates/app`: the composition root. The only crate that knows every module crate; it
creates, connects, starts and stops them ([modules.md](../architecture/modules.md)).

## Startup sequence

1. Parse arguments (`--version` and `--help` print and exit with code 0; a malformed command line
   prints the usage text to standard error and exits with code 2).
2. Locate and open the configuration (`swr_config::open`, task 029; see [configuration.md](../operations/configuration.md)): leftover temporary files are removed and an invalid file is preserved and replaced by the previous good copy or the defaults ([recovery.md](../operations/recovery.md#invalid-configuration)), with a warning on standard error. Then apply command line, environment, file, default. An unreadable file or an invalid override prints the message to standard error and exits with code 3.
   Then prepare the data directory (failures go to standard error, logging does not exist yet) and initialize logging (`swr_logging::init`) with the configured level: console plus files in `<data directory>/logs`.
3. Log the notes of the opening (with the recovery and the `Warning` state of the Configuration
   Manager while a recovery is not acknowledged), the configuration notes and every effective setting
   with its origin, create the `ConfigManager` with the store (`with_store`), then emit the startup
   banner as log events: name, version, operating system, architecture (compile-time values), process
   identifier, configuration path, data directory, and every module with layer and state. No secret
   appears in it.
4. Decide the listen plan from the network settings (`swr_api::plan`). A non-loopback address without `network.allowUnauthenticatedRemote` is refused: a `Security` log entry, a message on standard error and exit code 3 (NET-2).
5. Start the Tokio runtime ([threading.md](../architecture/threading.md)); the I/O and time drivers are enabled.
6. Register the termination signal handlers.
8. Start the services in order, then log `ready`.
9. Wait for a termination signal.

Ten services exist. The database (`DatabaseService`, task 154, `crates/app/src/database.rs`) is first, so it
stops last: the store is opened in `services()` from the `database` section with the profile's
`databaseReadConnections` and `databaseQueueCapacity`, before the services that may record in it; a store
that cannot be used (newer, refused engine, migration failure) is reported with its state and never stops
the application or reception. Its events are written to the Storage log (never a path, a host or a secret)
and its information is a monitoring source (`database.state`, `database.backend`, `database.engine_version`,
`database.schema_version`, `database.integrity`, `database.size`, `database.connection`,
`database.latency_ms`; Slow group, read from memory). At shutdown it serves the queued requests, marks the store
closed cleanly and joins the database threads ([swr-storage.md](swr-storage.md#database)). The product store (`ProductService`, task 168) is placed before the pipelines, so that it
stops after them; the pipelines (`PipelineService`) and the autostart of the instances (`AutostartService`, which
also applies each saved `pipelines.instances` without a restart, task 232) are described in [swr-pipeline.md](swr-pipeline.md). The other seven, in this start order: the storage log (`StorageLog`, task 033: writes the low-space
notifications of the monitoring to the log), the thread log (`ThreadLog`, tasks 056 and 059: writes the
events of the application's `ThreadManager` — a refused priority once, a panic, a failure, a restart — and
the changes of the degradation level to the `System` log), the monitoring (`MonitorService`, task 031; `build_monitor`
registers the general, CPU, memory, temperature and storage sources and is the place where later tasks
register their measurement sources and their data directories), the device discovery (`DiscoveryService`,
task 037: a `DeviceManager` over every registry driver with the startup `sdr` settings; its events are followed by the `sdr.devices` channel of
task 204 and the commands of task 159 act on its connections), the connection management (`ConnectionService`, task 038; created with the
application's `ThreadManager`, the acquisition sized by the profile, and bound to the monitor's processing
load input and degradation state, task 059), the IQ recording (`RecordingService`, task 064:
`crates/app/src/recording.rs` gives the recorder its directory `<data>/recordings`, a `recording`
subscription to the device with its stream started, the free space of the volume, starts the recordings
configured with `recordAtStartup` once their device is connected and stops every recording before the
devices are released) the spectrum service (`SpectrumService`, task 048: `crates/app/src/spectrum.rs` gives it a `spectrum` subscription to a connected device, with its stream started, bounded by the FFT limits of the profile; it stops the taps before the devices are released) and the Web API (`ApiServer`, task 024, with the recordings and the spectrum). Both are created in `services()` in
`crates/app/src/run.rs`. The Web API is built with the build identity, the platform identification (read once, before the
runtime), the system status (`Running`, or `Warning` with `network.unauthenticated_remote`), the
embedded web interface and the access rules. A port already in use fails its start with exit code 4.
Each later module task adds its service there; the Web API stays last so that it stops first, and the monitoring stops after it.

## Reception

Task 168. What the composition root injects into the pipeline instances
(`crates/app/src/instances.rs`, `Reception`; the manager is described in
[swr-pipeline.md](swr-pipeline.md#instances)):

- **Stage factories** (`crates/app/src/goes_hrit.rs`): the engine catalog plus the factories of the GOES HRIT
  plugin, publishing into one set of report cells created with the profile's monitoring interval
  ([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#plugin-and-pipeline)). The plugin value is registered in
  `crates/app/src/plugins.rs`.
- **Source preparation** (`crates/app/src/tuning.rs`), before each build of an instance:
  1. the satellite of the instance must be a loaded profile with a transmission whose `plugin` is the
     protocol of the instance's plugin (`pipeline.satellite_invalid` otherwise); its frequency is the one in
     effect (the verified value or the operator's override, [swr-satellite.md](swr-satellite.md));
  2. an IQ file source is not tuned (a recording has its own frequency) and nothing more is checked;
  3. a receiver whose configured analog bandwidth is narrower than the plugin's `min_bandwidth_hz`, or that
     cannot tune to the frequency, is refused with `pipeline.hardware_insufficient`: the instance is
     `Unsupported` (the sample rate is checked by the instance manager);
  4. the receiver is tuned (`ConnectionManager::set_frequency`) when its frequency differs, and the change is
     logged (`Pipeline` category); a failure is `pipeline.tuning_failed`. An instance with no satellite keeps
     the receiver's frequency, and says so in the log.

  Nothing in this module names a satellite or a frequency.
- **Source connection on demand** (`source_connector` in `crates/app/src/instances.rs`, task 234): before the rate of a
  source is read at a start, a device that discovery lists and that is `Detected` (not connected) is connected through
  `ConnectionManager::connect_if_detected`, which applies the settings stored for it with the Bias-T as the operator chose
  (off unless chosen). Any other life-cycle state is left alone and a failed open is logged, not retried. The autostart
  service calls it at each poll while an instance waits for its source, so a reception saved from the interface
  starts without a restart.

### Image index

`crates/app/src/images.rs` (task 088): `start` runs the `swr-image` index over the database and the product store, after the store and
before its service in the list, so it stops before the store and the database it reads. The products directory is read from the store each
time (it can change); the derived and cache areas are under the data root. Its events are logged in the `Image` category (failures,
dropped notices and the start and end of a re-indexing; one line per product is not written). The Web API gets the index and the database
(`with_images`). Without a product store there is no index and the product resources answer `not implemented`.

### Product output

`crates/app/src/products.rs`. The product sink of an instance (`StoreSink`, one per build, from
`sink_factory`) hands every product to the product store ([swr-storage.md](swr-storage.md#product-store)),
started with a queue of `productQueueCapacity` products and the default byte budget of 64 MiB ([swr-storage.md](swr-storage.md#product-store), task 229). A product unit waits for its record, the next unit
(type `product-record`, name `<product>.record`); a file delivered as received (type `lrit-<kind>`: a file of a kind with no handler, or the
original of an image file, which the image handler forwards beside the image, task 085) has none and gets
a record built by the sink (`format`, `product`, `type`, `status`, `size`). Every record gains `plugin`,
`satellite` (when the instance has one) and `received` (UTC, RFC 3339), which only the composition root knows.
`plugins.goesHritStoreLritFiles` off: the files delivered as received (`lrit-<kind>`, the original image files included; the images themselves are always stored) and the files delivered raw with their header metadata (`unhandled-<kind>`, task 169; the record that follows one is dropped with it) are counted (`skipped`) and not stored.

The sink runs on the last execution unit of the pipeline and never touches the disk. When the store refuses
(its queue is full because the disk is slow or failing), the sink keeps at most two products and then refuses
the engine, which holds the unit and shows `Warning` (`pipeline.sink_refused`,
[swr-pipeline.md](swr-pipeline.md#error-management)): backpressure reaches the processing queue, whose
blocks are dropped and counted, and acquisition is never blocked. When an instance is removed, what its sink
still holds is offered for two seconds, then counted as lost and logged.

**Storage Manager wiring** (task 087, [swr-storage.md](swr-storage.md#product-store)). `product_store` starts the store with the
data directory (writes in flight go to `<data>/tmp`), the database handle (every stored file gets a reference; the store
never depends on the database being up), the free-space measurement of the system's volume list (`recording::free_space`,
the same one the recordings use) and `storage.minFreeMib`. The sink adds what only the composition root knows: the
reception name (`InstanceSpec::name`) and the time the product carries, read from the record key `image.time_utc`
(`product_time`; absent or unreadable gives none and the reception time is used). `follow_products_directory` also hands
the current `storage.minFreeMib` to the store each time an instance is built. The store's `ProductStore::stored_events()`
bus is the `product stored` event of task 088 (the reception history of task 170 links products by the identifier the
sink writes, not through this event). `GET /api/v1/storage/status` is served from the same store
(`ApiContext::with_storage`). **Retention (task 171).** `retention.rs` starts `swr_storage::retention::Retention` over the
database and the store (directories from the store, policies read from the configuration snapshot at each use, `busy` while
the store has products queued) and gives it the `EventBus<ProductRemoved>` that `images::start` subscribes the image
index to; `RetentionService` writes every `RetentionEvent` to the `Storage` log (a failed verification of a compaction as an error)
and stops the retention before the index, the store and the database. The retention gets the lossless compactor of
`swr-image` (`ImageCompactor`, task 223) in its options: this is the one place the two crates meet. The Web API gets it through `ApiContext::with_retention`. **Reception history (task 170).** `ReceptionLinks` (`products.rs`) gives the identifier of the
reception in progress of each instance; the sink writes it into `stored_files.reception`, and `reception_history.rs` opens the
record with the same identifier. The recorder (`Recorder`, run by `ReceptionRecorderService` on the thread `swr-receptions`)
reads the instances through the `Observer` trait (`AppObserver` over the instance manager, the pipelines, the device manager, the
plugins, the satellite manager and the constellation); the rules are in
[threading.md](../architecture/threading.md#reception-history-recorder) and the tables in
[swr-storage.md](swr-storage.md#reception-history). The survey of what writes files in Phase 8 is in
[swr-storage.md](swr-storage.md#survey-of-phase-8-persistence-task-087): the sink is the only path from the pipelines to
the disk.

`ProductService` logs the store's events (`Storage` category, on transitions only, never a path or a product
name) and stops the store after the pipelines, within 5 s. Measurements (`ProductSource`):
`pipeline.products_stored`, `pipeline.storage_failures`, `pipeline.products_lost` (rejected, abandoned, **not stored for lack
of space** and lost by a sink) and `pipeline.last_reception`
(the time the last product was stored, UTC; unavailable until one was). The products directory is the
`products` storage category of the monitor.

**Products directory** (`storage.productsDir`, task 233). `Paths.products_dir` is the option resolved against the
data directory at startup (`Storage::resolved_products_dir`); the store starts there (`ProductStore::start_at`),
the `products` storage category measures it, and its volume is added to the volumes the monitor reports, so the free
space of a products folder on another volume is shown. The monitor's directory is the one in force at startup. A
folder saved afterwards applies through the sink factory (`follow_products_directory`): when a pipeline instance is
built and no sink is alive (`SinkCounters.active`, incremented by each `StoreSink`, decremented when it is dropped)
and the store's queue is empty, the store is pointed at the saved folder and the change is logged. While a reception
runs the old folder stays in force, so one reception never writes to two folders; the new one applies when the
receptions have all stopped and the next one starts. Products already written are not moved.

## Shutdown

On the first signal the shared `ShutdownSignal` (`swr-core`) is triggered and the services are stopped
in the reverse order of their start, within 15 s in total. A second signal, or the timeout, forces the
exit with code 5. A service that fails to start aborts the startup; the services already started are
stopped in reverse order first. Finally the runtime is wound down (1 s grace), the stop is logged and the log writer is flushed (5 s limit).

Signals: Linux, `SIGINT` and `SIGTERM`; Windows, Ctrl+C, Ctrl+Break, console close, logoff and system
shutdown.

## Arguments

| Argument | Meaning | Default |
|---|---|---|
| `--config <PATH>`, `--config=<PATH>` | Configuration file (or `SATWEBRECEIVER_CONFIG`) | `<data directory>/satwebreceiver.json` |
| `--data-dir <PATH>`, `--data-dir=<PATH>` | Data directory (or `SATWEBRECEIVER_DATA_DIR`, or `general.dataDir` in the file) | `data` under the working directory |
| `-V`, `--version` | Print name and version | |
| `-h`, `--help` | Print the usage text | |

Arguments are parsed by hand: with two options no argument-parsing dependency is justified
([standards.md](../development/standards.md), dependencies). Paths are operator input and are never
passed to a shell. Installed locations belong to task 140.

## Exit codes

Defined once in `crates/app/src/exit.rs`; a stable contract for service managers and tests.

| Code | Meaning |
|---|---|
| 0 | Clean stop, `--version`, `--help` |
| 1 | Unexpected fatal error |
| 2 | Usage error |
| 3 | Invalid or unreadable configuration file, invalid value, or a listen address that is not a loopback address without `network.allowUnauthenticatedRemote` |
| 4 | Startup failure: data directory, runtime, signal handlers or a service |
| 5 | Forced or timed-out shutdown |

## Data directory

Created with mode `0750` on Unix. On Windows it inherits the access list of its parent; restricting it
is part of [hardening.md](../security/hardening.md) and the packaging tasks. An existing directory is
not modified. Refusing to run as root/Administrator (OPS-1) is not implemented here.

## Runtime

Multi-threaded Tokio runtime, threads named `swr-tokio`. Worker threads `min(4, logical cores / 2)`,
at least 1; blocking pool limit 32. These are the initial values of
[threading.md](../architecture/threading.md) for computers; the Raspberry Pi values come with the
performance profiles of task 153.

## Panics

`panic_hook::install()` runs first in `main`. The hook records every panic as an error event (thread,
location, message) and then delegates to the previous hook; it does not try to continue. A panic that
reaches the top level of `main` is caught and returned as exit code 1 (fatal). Panics in other
threads follow the isolation rules of [data-flow.md](../architecture/data-flow.md).

## Tests

`cargo test -p satwebreceiver` also runs process-level tests of the real binary
(`tests/process.rs`: start and clean stop with the stop event in the log, defaults, environment
override, a malformed configuration preserved byte for byte with the station started on the defaults
and the recovery logged, `--version`, usage error,
the API served on the configured port and released on stop, a non-loopback address refused with exit
code 3, a busy port with exit code 4, the opt-in starting in `Warning`; each test gets a free port), and
`tests/version_sync.rs` checks that `frontend/package.json` carries the workspace version,
see [testing.md](../development/testing.md). Unit and integration tests: argument parsing, exit code uniqueness, data directory creation and
failure, lifecycle order, rollback and timeout, module list, dependency direction, and
`tests/database_boundary.rs` (task 154): only `swr-storage` links a database driver, and no crate but
`swr-storage` holds SQL or names a database engine (`swr-config` may name engines: the `database` section).
`tests/goes_hrit_plugin.rs` (task 168): the reception wiring end to end
([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#plugin-and-pipeline)).

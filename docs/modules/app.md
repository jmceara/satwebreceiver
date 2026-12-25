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
4. Open the credential store and start the authentication service ([Authentication](#authentication)), then build the listen plan from the network settings (`swr_api::plan`, `listen_plan` in `run.rs`). The configured address is always used (ADR-031); with `network.https` other than `off` the plan also prepares the certificate (the operator's files, or the generated one kept in `<dataDir>/tls`, task 124), and a certificate that cannot be prepared stops the start with the startup code (4) instead of serving plain HTTP.
5. Start the Tokio runtime ([threading.md](../architecture/threading.md)); the I/O and time drivers are enabled.
6. Register the termination signal handlers.
8. Start the services in order, then log `ready`.
9. Wait for a termination signal.

Eleven services exist. The database (`DatabaseService`, task 154, `crates/app/src/database.rs`) is first, so it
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
runtime), the system status (`Running`, or `Warning` with `network.remote_requires_authentication`), the
embedded web interface, the access rules and the authentication service. A port already in use fails its start with exit code 4.
Each later module task adds its service there; the Web API stays last so that it stops first, and the monitoring stops after it.

## Authentication

Task 116 (`crates/app/src/auth.rs`; contract in [swr-auth.md](swr-auth.md)). Before the services
start, the composition root opens the credential store (`auth.sqlite`,
[ADR-015](../architecture/decisions/ADR-015-credential-storage.md)) with one reader, starts the
`Authenticator` over it (2 hashing threads) and reads the authentication-active predicate (an enabled
administrator exists). A store that cannot be used never stops the
application, whose reception goes on, but the API then answers nobody
([accounts that cannot be read](../security/authentication.md#accounts-that-cannot-be-read)) and the reason is written to the `Security` log. The authentication service (`AuthService`) is started second, after the
database, so it stops after the Web API; it writes the store events to the `Security` log and, at
shutdown, stops the hashing threads and closes the store.

**First access** (task 173). When the predicate is false at start-up, `auth::start` asks the service for a
one-time setup code and prints it once in the `Security` log (`warn`, so it also reaches the console) with its
validity; the text exists only in that line, the service keeps a SHA-256 and the expiry in memory. The periodic
check of `AuthService` (every 15 minutes) issues and prints a new code only when the previous one expired, was
used up or was withdrawn, so a code is never logged twice. Rules and the form: [authentication.md](../security/authentication.md#first-access).

**Sessions** (task 118). The service starts with the expiry of the `security` section read at start-up
(`SessionPolicy::from_config`). `AuthService` subscribes to the session bus (queue 256) and logs every ended
session in the `Security` category — `session expired` or `session revoked`, with the session identifier, the
user identifier and the cause, never the token — and runs `Authenticator::purge` at start and every 15 minutes
(`PURGE_INTERVAL`).

**`create-admin`.** `satwebreceiver create-admin --user <NAME> [--config <PATH>] [--data-dir <PATH>]`
creates an enabled administrator in the credential store of the configured data directory, the password
read from the first line of standard input (at most 16 KiB read; never an argument, so it does not appear
in the process list or the shell history). It is the way to create the first administrator on the host;
the first-access flow of task 173 does it from the browser; there is no default account. Run it while the server is stopped; the
server reads the predicate at start-up. Success writes `administrator account created` to the `Security`
log and exits with 0; a refused name or password, or an unusable store, writes the reason (never the
password) to standard error and the log and exits with 2.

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
  5. a source another client controls (`DeviceStatus::read_only`, a `SpyServer`, task 284, ADR-034 decision 5 a)
     is never tuned: when its rate differs from the rate stored for the device (`sdr.devices.<id>.settings`, what
     the station would set) or its frequency differs from the satellite's by more than the step of its frequency
     range (1 Hz for a continuous one), the start is refused with `pipeline.source_read_only` (class temporarily
     unavailable, both values in the message; `read_only_mismatch`).

  Nothing in this module names a satellite or a frequency.
- **Source connection on demand** (`source_connector` in `crates/app/src/instances.rs`, task 234): before the rate of a
  source is read at a start, a device that discovery lists and that is `Detected` (not connected) is connected through
  `ConnectionManager::connect_if_detected`, which applies the settings stored for it with the Bias-T as the operator chose
  (off unless chosen). Any other life-cycle state is left alone and a failed open is logged, not retried. The autostart
  service calls it at each poll while an instance waits for its source, so a reception saved from the interface
  starts without a restart. A remote source (task 280) whose server does not answer is the exception: the device
  manager keeps it `Reconnecting` and retries it itself (`connect_automatic`), so the instance waits with the reason
  in the source's state and starts or resumes when the server answers.
- **Read-only sources** (`AutostartService::with_read_only_watch` in `crates/app/src/instances.rs`, task 284): an
  instance refused with `pipeline.source_read_only` waits without a deadline and is started again every 2 s
  (`READ_ONLY_RETRY`) while it stays in `Error` with that code. The service follows `ConnectionEvent::SettingsChanged`
  (a lost event: every connected device); for a read-only device it runs the preparer again on each instance of that
  source (`InstanceManager::revalidate_source`): a controller that retuned or changed the rate stops the instance with
  the same code, and it waits as above. A gain change passes. Several remote sources at once, a host off and on, and
  this behaviour are tested in `tests/remote_sources.rs`
  ([operator guide](../operations/remote-receivers.md#tests-and-figures)).
- **Remote SDR sources** (`crates/app/src/remote_sources.rs`, task 280): the device manager reads
  `sdr.remoteSources` from the configuration at each scan and connection (`ConfigDeviceStore` as its
  `RemoteSourceProvider`; a source whose protocol has no driver in the build is logged once at startup), and the
  configuration facade runs `RemoteSourcesCheck` before each save (`ConfigServices::with_save_check`): a change
  that reaches a connected remote source is refused with `device.remote_source_in_use`, and a save requests a rescan
  ([swr-device.md](swr-device.md#remote-sources)).

### Image index

`crates/app/src/images.rs` (task 088): `start` runs the `swr-image` index over the database and the product store, after the store and
before its service in the list, so it stops before the store and the database it reads. The products directory is read from the store each
time (it can change); the derived and cache areas are under the data root. Its events are logged in the `Image` category (failures,
dropped notices and the start and end of a re-indexing; one line per product is not written). The Web API gets the index and the database
(`with_images`). Without a product store there is no index and the product resources answer `not implemented`.

**Automatic enhanced products (task 249; task 252 started them as an easy mode).** `start` also starts the `swr_image::AutoProducts`
runner over the index ([swr-image.md](swr-image.md#automatic-enhanced-products-task-249)), with the master switch and the rules of
`images.enhancedProducts` and `images.enhancementRules` read from the configuration at each event (`product_settings`: each rule read with
`swr_image::rules::Rule::from_value`), so a change applies to the next image and needs no restart. Its counters keep the names of task
252, the monitor measurements `images.colour.waiting`, `.done`, `.skipped`, `.given_up`, `.failed` and `.dropped` (`ColourSource`,
registered in `run.rs` when the index started), and its events are logged in the `Image` category (`describe_colour`: a product made,
outputs replaced, a scan given up, a job dropped or failed, a rule that cannot run, the end of a back-fill; nothing for a product already
stored). The Web API gets the runner (`with_enhanced_products`) for the state, the counters and the back-fill. It stops before the index it
uses.

### Product output

`crates/app/src/products.rs`. The product sink of an instance (`StoreSink`, one per build, from
`sink_factory`) hands every product to the product store ([swr-storage.md](swr-storage.md#product-store)),
started with a queue of `productQueueCapacity` products and the default byte budget of 64 MiB ([swr-storage.md](swr-storage.md#product-store), task 229). A product unit waits for its record, the next unit
(type `product-record`, name `<product>.record`); a file delivered as received (type `lrit-<kind>`: a file of a kind with no handler, or the
original of an image file, which the image handler forwards beside the image, task 085) has none and gets
a record built by the sink (`format`, `product`, `type`, `status`, `size`). Every record gains `plugin`,
`satellite` (when the instance has one) and `received` (UTC, RFC 3339), which only the composition root knows.
The kinds stored (task 255): `sink_factory` reads `storage.kept_kinds()` when an instance of the GOES HRIT plugin is built, turns it into the plugin's `Selection` (`goes_hrit::selection_of`) and logs once what the reception stores (*images only* by default). The plugin's stages read the same selection when they are built (`goes_hrit::register_stages_with` with `goes_hrit::selection_source`, which reads the configuration) and drop the other kinds before decoding them ([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#images-only-reception)); the sink checks the product type once more (`Selection::keeps_type`): a product that reaches it with a kind not kept is counted (`skipped`) and not stored, with the record that follows it. Other plugins store everything. With `storage.textIndexEnabled` on, `selection_source` also marks the EMWIN text and the DCS as decoded without being stored (`goes_hrit::selection_with_text_index`, task 386), so they reach the search database although their raw files are dropped ([the plugin module](swr-plugin-goes-hrit.md#text-decoded-for-the-search-database)); the sink's selection (`selection_of`) is unchanged. Measurements of what was not stored (never errors, never in `pipeline.products_lost`): `pipeline.products_skipped.emwin`, `.text`, `.dcs`, `.unknown`, `.original_images` and `pipeline.vcdus_skipped` (`goes_hrit.rs`); the Dashboard shows their sum as *Not stored (images only)*. Incomplete images (task 256): `selection_source` also reads `images.incomplete_floor()` into the selection (`Selection::discarding_incomplete_below`); `pipeline.images_discarded_incomplete` (`goes_hrit.rs`, unit `images`) counts the images the plugin discarded for arriving below the floor (not an error, not a loss, never in `pipeline.images_received`), the Dashboard shows it as *Incomplete images discarded*, and `GoesHritSource::sample` drains the plugin's bounded notes into one `Pipeline` log line per discarded image (`log_discarded_images`).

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
record with the same identifier. Since task 262 the recorder also follows the device events and writes the gain, AGC and Bias-T changes of each open reception (`swr_storage::setting_changes`, values rendered by `swr_api::live_setting_values` in the form of the SDR status; [ADR-029](../architecture/decisions/ADR-029-live-gain-of-a-pipeline-owned-device.md)). The recorder (`Recorder`, run by `ReceptionRecorderService` on the thread `swr-receptions`)
reads the instances through the `Observer` trait (`AppObserver` over the instance manager, the pipelines, the device manager, the
plugins, the satellite manager and the constellation); the rules are in
[threading.md](../architecture/threading.md#reception-history-recorder) and the tables in
[swr-storage.md](swr-storage.md#reception-history). **Signal chain (task 413).** `chain.rs` holds the layouts of the three protocols (which stage of each pipeline is the receiver, demodulator, frame synchronization, error correction, packets, files, images and storage), `ChainService` (the `swr_api::ChainSource`: the latest metrics of each pipeline matched to the instance that owns it) and `ChainMeasurements` (the measurements `chain.<stage>_<in|out|lost>`, counters with history, `Fast` group); the derivation is in [swr-pipeline](swr-pipeline.md#signal-chain). **Constellation.** `constellation.rs` serves the feed of the running pipeline whose demodulator offers symbols: GOES HRIT (BPSK) and, since task 413, Meteor LRPT (QPSK, `Constellation::with_meteor`); only the running pipeline's stage is asked for a frame. The survey of what writes files in Phase 8 is in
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

### Weather bulletin retention

Task 212 ([ADR-019](../architecture/decisions/ADR-019-weather-bulletin-triage.md)); `bulletin_worker.rs` (the run-time
part) and `bulletins.rs` (the parser-to-store bridge). `reception` starts it with the plugin reports: the EMWIN stage
offers each complete text product to `Reports::bulletins` ([hand-off](swr-plugin-goes-hrit.md#emwin-processing)); the sink
(`bulletin_worker::sink`) parses it with `input_from` and calls `BulletinSender::try_submit`, which never waits: a full
queue (1 024 bulletins) drops the bulletin and counts it (`bulletins.queue_dropped`), so reception never waits for storage.
`BulletinService` (service `bulletins`, listed after the retention so it stops before the database) runs the thread
`swr-bulletins`: it opens the `BulletinStore`, applies `policy_from(storage)` again whenever the configuration revision
changes, drains the queue, sweeps expired tiers A and B and enforces the budget every 10 minutes, logs every removal
(`Storage` log, one line each; the routine tier C replacements at debug level) and publishes the statistics at most every
5 s. The monitor source `bulletins` (slow group) shows them as `bulletins.*` readings: received, stored, stored_bytes,
alerts_stored, followed_stored, latest_stored, counted_only, replaced, duplicates, older, removed, budget_removals,
queue_dropped, queued, failures and `classes` (`class=received/stored`); they are unavailable until the worker runs.
Bulletins are retained only while the station stores EMWIN text (`storage.keepEmwinText`, or `keepOnlyImages` off): the
selection decides before the handler. Tests: `bulletin_worker/tests.rs` (settings to policy and limits, a full queue never
blocks the stage and is counted, the worker over a real database applies a new settings revision).

**Search database of the received text (task 376).** `reception` opens it before the bulletin worker
(`crates/app/src/text_index.rs`, [text-index.md](text-index.md)) and passes it to `bulletin_worker::start`: the
`BulletinStore` of the worker offers each bulletin to the index without waiting, and `BulletinService` owns the index
runtime: `start` starts its writer thread (`swr-text-index`, which applies the `storage.textIndex*` settings when the
configuration revision changes), `stop` stops the worker first, then the writer (a last flush) and closes the
`text-index.sqlite` database. A store that does not open is logged and the received text is not searchable; reception
is not affected. The monitor source `text_index` (slow group) publishes the `text_index.*` readings (buffered, flushed,
`dropped_records`, flush failures, last flush, rows, size, last error).

## Alerts

Task 313 ([ADR-039](../architecture/decisions/ADR-039-alert-subsystem.md)); `crates/app/src/alerts/`. `AlertService`
(service `alerts`, started before the Web API and stopped after it) runs the evaluator of
[swr-alert](swr-alert.md) on a task of the runtime; nothing of it runs on an acquisition or signal thread. Alerts only
inform.

- **Sources** (`sources.rs`; [catalogue](swr-alert.md#source-catalogue)). `Feeds::subscribe` takes a queue of 256 events on each
  bus before any publisher starts: the connection events, the pipeline transitions, `ConfigurationChanged`,
  `StorageThresholdCrossed` and `ProductRemoved`. The state of the station is read at each step (1 s; every 5 or 15 steps under
  high or critical load, the treatment of the operational information). The states of the devices and pipelines are read again
  from their managers at the start, after a reload of the rules, within a second of a lost event and every 30 s; the last
  level of each volume is remembered and observed again with them.
- **Sampled sources** (`sampled.rs`, task 314). Every 5 s the numeric measurements of `Monitor::snapshot` become observations: the
  levels as they are (MER, channel error rate, temperature, CPU, memory, used share of each volume), the cumulative counters
  (sample loss, buffer overruns) as their increase over 60 s. A measurement with no value is `Unavailable`. The failed sign-ins of
  each client (`SecurityEvent` of `swr-auth`) are counted over 60 s and observed at each step, ending at zero; lockouts and
  `BackupEvent::CreateFailed` are events. The queues are 256 events; the clients are at most 64.
- **Arrivals.** A `ReceptionEvent` has only the identifier, so a second task reads the statistics from the database and reports an
  arrival when the files, the images or the stored products of the reception increased. The resolution is the checkpoint
  interval of the reception history. While no pipeline is `Running` or `Warning` nothing can arrive, and the time does not count.
- **Configuration.** The rules, the noise settings and the time zone apply at the change, without a restart.
- **Clock** (`zone.rs`). The quiet periods are read in `antenna.station.timeZone`, looked up in the IANA database compiled into the
  binary (`jiff-tzdb`), the same on every platform; daylight saving is included. Without a name, or with an unknown one, they are
  read in UTC, with a warning in the log when there are quiet periods.
- **Records.** Each one is published as an `AlertEvent` on a typed bus (`AlertService::events`, for the API and the channels) and
  logged (`System`: rule, source, severity and number of subjects). The thread `swr-alerts` (`history.rs`, lowered priority)
  takes them from its own queue of 256 and writes them in the [alert history](swr-storage.md#alert-history), so a slow
  database delays only itself. At its start it withdraws the alerts the previous run left active.
- **Counters.** Monitor source `alerts` (slow group): `alerts.active`, `alerts.raised`, `alerts.events_lost` (events lost to a full
  queue), `alerts.records_lost` (records lost before the history), `alerts.records_failed`, `alerts.subjects_dropped` and
  `alerts.suppressed`; `alerts.delivered`, `alerts.deliveries_failed` and `alerts.deliveries_dropped` of the channels.

### External delivery

Task 318; `alerts/delivery.rs` over the contract of [swr-alert](swr-alert.md#external-delivery). Each channel has a queue of 64
records and a thread of lowered priority (`swr-alerts-webhook`, `swr-alerts-telegram`, `swr-alerts-ntfy`, `swr-alerts-email`).

- **Queue.** A record enters when the channel is on and takes it. A full queue loses its oldest record, counted and shown. While the
  channel is off its queue is emptied: nothing is sent later. Records not delivered when the application stops are lost, with
  their number in the log; the alerts themselves are in the history.
- **Attempts.** The settings and the secret are read at each attempt. A failure that is not temporary, or the last attempt, is
  final: logged by code, counted, shown in the status of the channel and published as `alert.delivery_failed`.
- **No loop.** A channel never gets the alert about its own failure, and a failed delivery of such an alert publishes nothing.
- **Load.** Under high or critical load the channel waits 5 or 15 s between messages.
- **Telegram** (task 320). The request goes to `https://api.telegram.org/bot<token>/sendMessage`; the token is read from the store at each attempt and the address is a redacted value. `post_json_reading` reads at most 4 KiB of a refusal so that a 429 gives `retry_after`, which the next wait honours (at most 300 s). `Delivery::use_telegram_api` points the channel at a stand-in on this computer: the tests only, no setting reaches it.
- **ntfy** (task 321). `post_text` (`outbound.rs`, a `TextPost`) sends the plain text to `<server>/<topic>` with `X-Title`, `X-Priority`, `X-Tags` and, when a token is stored, `Authorization: Bearer <token>`; the address and the credential are redacted values and the answer is not read. The tests point the channel at a stand-in on the loopback through the configured server with `allowPrivate`, so no hook exists in the code.
- **E-mail** (task 319). `smtp.rs` is the project's own SMTP submission client over `rustls`: one connection per message, one 20 s deadline
  for the name, the connection and the exchange, `outbound::resolve` for the checked addresses, at most 8 KiB per reply. `STARTTLS` never
  falls back to the clear and refuses bytes that arrive before the TLS; `AUTH PLAIN`, else `LOGIN`, only over TLS. All recipients or none:
  one refused recipient ends the attempt before `DATA`. `Delivery::trust_smtp_certificate` accepts the certificate of a stand-in: the tests only, no setting reaches it.
- **Test.** One message marked as a test to the saved address, one attempt, one at a time, also while the channel is off.
- **Transport** (`outbound.rs`). `ureq` with a 20 s deadline and no proxy; redirects are not followed. The addresses the host
  name resolves to are filtered before the connection, which goes only to those that passed, so a name cannot lead inside.

Tests: `tests/alerts.rs`: a simulated receiver that feeds a pipeline lost and back, each other source raised, resolved and stored,
rules changed at run time, a full queue counted with the states read again, and the sampled, security and backup sources stored;
a webhook (a fake receiver on the loopback) that gets a test and a real alert with the secret in no log, answer or configuration;
a Telegram channel (a stand-in of the Bot API on the loopback) that delivers a test and an alert with the token in no log, answer or configuration, waits for a 429 `retry_after` and reports an invalid token; an ntfy channel (a stand-in server on the loopback) that gets the title, priority, tags and bearer token of a test and an alert with the token and topic in no log, answer or configuration, reports a refused token and refuses an inside server without `allowPrivate`; an e-mail channel (a stand-in SMTP server on the loopback, with its own certificate) that gets a test and an alert over implicit TLS and over `STARTTLS` with the password in no log, answer or configuration, stops when `STARTTLS` is missing or tampered with, reports a refused sign-in, recipient and certificate, bounds the attempts of a deferred message, times out on a silent server and goes without TLS only inside; a dead endpoint that ends in a bounded failure and one alert; an inside address refused; a full queue; unit tests of the
transport (redirect, timeout, refused addresses), of the sources and of the time zones, and of each sampled source on a synthetic sequence under a simulated clock.

## Orbital data refresh

Task 110 (`crates/app/src/orbital.rs`, [ADR-030](../architecture/decisions/ADR-030-orbital-data-sources-and-outbound-requests.md)). The outbound HTTP of the application is in one place, `outbound.rs`, shared with the [alert channels](#external-delivery). `HttpFetcher` is the `swr_satellite::Fetcher` the API uses: `ureq` 3.5.2 with
rustls, one blocking `GET` per call with a global deadline (20 s), a limit on the body (2 MiB), at most three redirects, no cookies, no credentials, no proxy read from the environment, the fixed
`User-Agent` `SatWebReceiver`, and the certificates checked against the compiled-in Mozilla roots. Its errors carry no address. `OrbitalRefreshService` (name `orbital-refresh`, started before the API server) is one
low-priority thread that every minute asks `ApiContext::orbital_refresh_due()` and, when it is due, calls `refresh_orbital_data("scheduled")` on the runtime; it never touches reception and a refresh that fails is logged
(category `Network`). The API is given the client with `with_orbital`; the client is used only while `antenna.orbitalData.enabled` is on (default off). The same client is given to `with_magnetic` (directory `<data>/magnetic`),
which uses `get_bytes` once per press of *Update the magnetic model now* to download the World Magnetic Model archive from its fixed address ([ADR-033](../architecture/decisions/ADR-033-world-magnetic-model.md)). Tests (`orbital::tests`): the client against local plain-HTTP servers (a success, the
request line, a 404 and a 503, a body over the limit, a body that is not text, a server that never answers, a redirect followed and a redirect loop, a closed port). One real HTTPS request to the default source (CelesTrak, GOES-19) was made once on 2026-11-19 with the owner's
go-ahead, by the ignored test `real_https_request_to_the_default_source_gives_elements_that_pass_the_checks`
(`cargo test -p satwebreceiver -- --ignored real_https`): the handshake, the certificate check against the compiled-in
roots and the parser all passed, the elements were about 12 hours old (Windows x86_64 only).

## Quality history

Tasks 226 and 423 (owner decisions of 2026-11-14, [dashboard.md](../requirements/dashboard.md#reception-quality-history), and of 2026-12-24: memory first).
The monitor keeps only a short in-memory ring per measurement ([swr-monitor.md](swr-monitor.md#history));
the quality history keeps **per-minute aggregates** of the numeric reception and pipeline measurements for
`monitoring.qualityHistory.keepDays` days in the data tree, so the charts of task 227 can cover minutes to weeks.
The recorder lives in the composition root (`crates/app/src/quality_history.rs`); the minutes live in the `QualityStore` of
[swr-monitor](swr-monitor.md#minutes-of-the-quality-history-task-423); the monitor is read only through `Monitor::snapshot()` and `Monitor::next_period()`.

- **Service** `QualityHistoryService` (name `quality-history`), started after the reception recorder in `services()` so it
  stops with the pipelines and before the database. Two threads of lowered priority (`ThreadRole::LowPriority`):
  `swr-quality` samples and `swr-quality-wr` writes. It never blocks sampling nor the reception path.
- **Folding.** Every fast monitoring period (`next_period(IntervalGroup::Fast)`, so it follows the degradation level) the
  recorder takes a snapshot and folds every measurement whose name starts with one of
  `monitoring.qualityHistory.prefixes` (default `pipeline.`, `reception.`) into the accumulator of the current UTC minute:
  minimum, maximum, sum, count and last value. A flag is published by the monitor as the integer 0 or 1 and is a number
  like any other; a value that is unavailable increments `unavailable` and is not folded; a text is ignored. A sample is
  folded once: a measurement of the slow group (the same sample at several fast periods) is recognised by its sampling
  time. Accumulators are allocated when a name first appears and reset, not freed, at each minute boundary. Settings are
  read at each period, so a saved change applies at once; turning the history off pushes the minute in progress and
  records nothing until it is turned on.
- **Memory first.** At each UTC minute boundary the finished minute (every name) goes to the store, in RAM; the push never
  waits for the disk. The resources read the minutes in RAM and those in the files, so the charts are never late.
- **Writer.** One thread writes what waits each `monitoring.metricsHistory.flushMinutes` (default 10; also when the metrics
  history is off) and at an orderly stop, which includes the minute in progress. A crash or a power cut loses at most one
  interval. **No row is written in the database.** A write that is refused leaves the minutes in RAM for the next interval, up to
  1 500 minutes; beyond them the oldest are dropped and counted (`quality_history.dropped_minutes`): storage yields first
  ([data-flow.md](../architecture/data-flow.md)). Each refusal is logged (`Storage` category).
- **Retention.** Once a day (the first run 2 minutes after the start) the writer deletes the files whose whole day is older
  than `keepDays` (default 30, allowed 1 to 365). This is operational history, **not received products**: the rule of
  [backup.md](../requirements/backup.md) on received files does not apply.
- **Rows of task 226.** The minutes that earlier versions wrote in the database are not migrated: they stay there, the
  resources join them to the new ones, and the same daily deletion removes them as they expire, so nothing the screen showed is lost.
- **Backup.** The files are **not in the backup set** (decision of task 226): the history of a restored station simply starts
  again.
- **Recorder measurements** (`QualityHistorySource`, Fast group): `quality_history.rows_written` (rows since the start),
  `quality_history.dropped_minutes` and `quality_history.write_ms` (duration of the last write to the disk, unavailable until the
  first write). They are measurements like any other: adding the prefix `quality_history.` to the configuration records
  them too.

### Coverage of the requirement

The requirement lists the series the Reception Quality screen charts. The table maps each item to the measurement the
monitor publishes after task 168; **nothing was added to the plugin or to the monitor in this task**. An item that is not
published is shown as unavailable by task 227. Provenance is the one of the monitor
([swr-monitor.md](swr-monitor.md#source-contract)); the GOES HRIT measurements are the table of
[swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#plugin-and-pipeline).

| Requirement item | Measurement | Provenance | Notes |
|---|---|---|---|
| Lock state | **not published** | | The plugin keeps `CorrectionStatus.locked` (the last frame passed Reed-Solomon) and the pipeline state carries the loss of lock, but no measurement exposes it. The counters `pipeline.frames_synchronized` and `pipeline.sync_losses` (sum of the pipelines that declare them) are the nearest published figures |
| Carrier frequency offset | `pipeline.carrier_offset_hz` | estimate | Carrier offset followed by the carrier loop |
| Viterbi corrections | `pipeline.channel_error_rate_percent` | estimate | Published only as the rate: Viterbi corrections per channel symbol of the last reporting interval. The count of corrected channel symbols (`IntervalStatistics.viterbi_symbols_corrected`) is **not published** |
| Reed-Solomon corrected | `pipeline.rs_octets_corrected` | measured | Cumulative since the stage started; the chart shows its rate of change |
| Reed-Solomon uncorrectable | **not published** | | The plugin counts `frames_uncorrectable` per interval but no measurement exposes it |
| Valid frames per second | `pipeline.frames_decoded` | measured | Cumulative count of valid frames (`frames_valid`); the rate is the difference between two points over the time between them, computed by the screen, never stored as a measurement |
| Packets lost per virtual channel | `pipeline.packets_lost` | measured | Sum over the pipelines that declare it: **not per virtual channel**. The per-channel counters (`StreamCounters`) are not published |
| MER | `pipeline.mer_db` | calculated | The modulation error ratio of the constellation, an approximation of the symbol SNR; published only while the demodulator is locked |
| SNR | `pipeline.snr_db` | estimate | Signal over noise in the band of the satellite, from the spectrum of the running reception ([below](#signal-to-noise-ratio)) |
| RSSI | **not published** | | No receiver driver gives a received power in absolute units; the level in dBFS is `pipeline.signal_level_dbfs` |
| Lock state | `pipeline.locked` | measured | 1 when the carrier and timing loops of the GOES HRIT demodulator are both locked, 0 when not; unavailable until both loops reported or without a GOES pipeline (task 299) |
| Sample loss | `reception.sample_loss` | measured | Samples lost before any consumer since the start; also `reception.buffer_overruns` and `reception.buffer_underruns` |

The default prefixes (`pipeline.`, `reception.`) cover every published item of the table.

### Signal-to-noise ratio

`crates/app/src/snr.rs` (task 424). Every 10 s the low-priority service takes under a second of samples of the receiver of the first running pipeline and measures the
band of its satellite with the method of [swr-dsp](swr-dsp.md#signal-quality) (`spectrum::measure_band`). It has its own subscription, held only while it measures and with a queue of 4
blocks: when it falls behind it loses its own blocks, never those of the reception. It does not touch the spectrum an operator watches, and never opens a stream. The value is
unavailable without a running reception, with a recorded file, with the band outside the span, and 30 s after the last good measurement.

Sources looked at: the demodulators give the MER and a level in dBFS (kept as they are); the receivers give no SNR and no RSSI; the signal quality of a band was computed on
request only, and is what this service repeats.

## Pass gate

Task 303 (`crates/app/src/pass_gate.rs`). A pipeline instance with `passGate`
([configuration.md](../operations/configuration.md#pipeline-instances)) is started before each predicted pass of its satellite
and stopped after it, without an operator: one instance, one satellite, no priorities (the scheduler of task 209 adds those
and reuses `PassGate`). `PassGateService` (name `pass-gate`) is one thread (`swr-pass-gate`, role `Service`) started after the
autostart service, so it stops before the pipelines and ends the reception it started.

- **Plan.** Every second (`TICK`) the gate reads the gated instances from the configuration. For each, at most every minute
  (`RECHECK`) it reads the stored elements of the satellite (`swr_storage::orbital::get_blocking`) and predicts with
  `swr_satellite::predict_passes` ([pass prediction](swr-satellite.md#pass-prediction)) the passes that rise from one hour before
  now (`LOOKBACK`, a pass in progress is found from its rise) to 24 hours after it (`PLAN_AHEAD`), with the station, the minimum
  elevation, the horizon mask and the refraction switch of `antenna.pointing`. It predicts again when the elements change (another
  epoch or another fetch time: a refresh of the orbital data), when the plan ends within six hours (`REPLAN_BEFORE_END`), or when
  the satellite or the margins of the instance change.
- **Start and stop.** The instance is started (`InstanceManager::start`, as from the Pipeline Manager) at the rise minus
  `startMarginSeconds` and stopped at the set plus `stopMarginSeconds`. A pass is handled once: a start that fails is logged with
  its code and not retried for that pass; an instance already running when its pass begins (started by hand) is left alone and
  not stopped by the gate; a pass in progress when the application starts is started at once. A gate removed from the
  configuration during a pass, and the stop of the application, stop the reception the gate started.
- **Refusals.** No pass is started, and the reason is logged once (`Pipeline` category, warning) with a stable code, while the
  prediction cannot be trusted: `passgate.no_satellite`, `passgate.unknown_satellite`, `passgate.geostationary`,
  `passgate.station_not_registered`, `passgate.no_elements` (none stored, or a profile without a NORAD number),
  `passgate.elements_stale` (older than `antenna.orbitalData.warnAfterDays`, the threshold that makes the Orbit page warn) and
  `passgate.prediction_failed`. A pass already started keeps its stop time; the gate accepts the data again (and logs it) as
  soon as fresh elements are stored.
- **History.** Before a start the gate writes the pass on its `PassBoard`; `AppObserver::with_passes` reads it when the recorder
  opens the reception, so the record keeps the predicted rise, set and maximum elevation (`NewReception::pass`,
  [swr-storage.md](swr-storage.md#reception-history)); the API and the reception detail show them as an estimate.
- **Tests.** `pass_gate::tests` on a simulated clock (the time is the argument of `PassGate::tick`) with a fake planner and fake
  instances: start and stop at the margins, a pass in progress, an instance started by hand, a failed start not retried, a refresh
  that plans again, stale and missing data refused and accepted again, a refusal during a pass, a removed gate, the plan extended,
  the stop of the application; the planner of the application against elements stored in a database (passes over Sao Paulo, the
  stale, geostationary, unknown, missing and unregistered refusals). `tests/goes_hrit_plugin.rs`
  (`a_predicted_pass_starts_and_stops_a_gated_playback_and_its_reception_keeps_the_pass`): the gate on a simulated clock over the
  real instance manager, an IQ file played through a pipeline and the reception recorder with its database: nothing at the rise
  minus the margin minus one second, the start at the margin, the stop at the set plus the margin, one record that keeps the pass.
- **IQ of the pass (task 310).** With `passGate.recordIq` the gate records the IQ of the instance's receiver: it opens the
  recording through the recorder of task 064 (`PassRecorder`, over `swr_dsp::recording::Recordings`) right **after** the
  instance started (the receiver is then streaming and its frequency and rate are known) and closes it right **before** the
  instance stops, so that it is finalized while samples still arrive; the stop of the application and the removal of the gate
  close it the same way. Limits are the recorder's (4 GiB, 1 h, 512 MiB free). A refusal (`recording.low_space`,
  `device.not_connected`, ...) or an instance that reads a file is logged and the reception goes on: reception first. No
  recording belongs to the reception by a column: the validation report finds the ones of the same receiver that overlap it.
  Tests: `pass_gate::tests` (start and stop order, off by default, a refused start records nothing, `finish`).
- **Link quality summary (task 310).** The Meteor LRPT stages publish into report cells nothing stored; `src/meteor_link.rs`
  reads them at each sample of the recorder (`Observer::sample_link`, every 2 s) and keeps, per Meteor reception, the lock
  fractions of the carrier and the symbol timing, the time of the first lock and of the first valid frame, the range of the
  carrier offset and of the lock metrics, the frame, packet and image counts and the Viterbi error rate (an estimate). The
  JSON (`version` 1) is written with each checkpoint and at the close (`receptions.link_summary`, migration 19) and kept when
  the pipeline stops reporting. A cell older than five of its intervals reads as nothing; a figure no stage published is
  `null`, never zero. The cells are shared by every Meteor instance: one pass at a time is followed. No signal-to-noise ratio:
  the stages do not measure one. Tests: `meteor_link::tests` (readings by hand), `reception_history::tests` (sampling and
  writes), and the reference recording (`meteor_lrpt_pass_products`, `--ignored`: 922 valid frames, three channels).
- **Validation report (task 310).** [swr-api.md](swr-api.md#reception-history) `GET /api/v1/receptions/{id}/validation-report`.
- **Level 2 (real hardware), pending.** A real pass received by a gated instance (a Meteor-M LRPT pass on a 137 MHz antenna, [meteor-lrpt.md](../user-guide/meteor-lrpt.md),
  [compatibility.md](../operations/compatibility.md)) needs an antenna, which the station does not have yet: not executed. Procedure
  when it is installed: register the station, store fresh elements, configure a gated Meteor instance on the receiver, leave the
  application running over a predicted pass, and record in the log of the task the start and stop times against the prediction,
  the reception record with its pass and the products. With `recordIq` and the validation report
  ([Meteor LRPT user guide](../user-guide/meteor-lrpt.md#checking-a-pass-afterwards)) the owner hands over the report and the IQ files
  of the pass, and the result is judged offline by replaying the recording through the same profile.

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
| `create-admin --user <NAME>` | Create an administrator, password on standard input ([Authentication](#authentication)) | |
| `-V`, `--version` | Print name and version | |
| `--check` | Verify the installation, print a report and exit ([below](#installed-station-task-140)) | |
| `-h`, `--help` | Print the usage text | |

Arguments are parsed by hand: with this few options no argument-parsing dependency is justified
([standards.md](../development/standards.md), dependencies). Paths are operator input and are never
passed to a shell. Installed locations: [installation.md](../operations/installation.md).

## Installed station (task 140)

- **`--check`** (`check.rs`): the account, the configuration, the data directory, the permissions, the port and the
  receivers, for the account that runs it ([what each line means](../operations/installation.md#verify-the-installation)).
  Read-only: an invalid file is reported and not recovered, a missing directory is not created. It asks who answers on the
  port before trying it, because Windows can let a second program listen on a port in use.
- **Root is refused** on Linux (`account.rs`) for a run and for `create-admin`; nothing is written before.
- **Windows service** (`service.rs`): `--service`, started by the service manager only. The run is the same as on a console; the
  stop and the shutdown of the manager reach the same sequence as a signal (`signals.rs`). The service is reported as running at once,
  and a start that fails ends with the exit code below as its service-specific code.

## Exit codes

Defined once in `crates/app/src/exit.rs`; a stable contract for service managers and tests.

| Code | Meaning |
|---|---|
| 0 | Clean stop, `--version`, `--help` |
| 1 | Unexpected fatal error |
| 2 | Usage error; `create-admin` refused (name, password or store) |
| 3 | Invalid or unreadable configuration file or invalid value |
| 4 | Startup failure: data directory, runtime, signal handlers or a service |
| 5 | Forced or timed-out shutdown |
| 6 | The settings or a database were written by a newer version ([update.md](../operations/update.md#data-of-a-newer-version)); nothing was written |

## Data directory

Created with mode `0750` on Unix. On Windows it inherits the access list of its parent; restricting it
is done by the installer ([hardening.md](../security/hardening.md#windows-access-list)). An existing
directory is not modified.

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
the API served on the configured port and released on stop, a busy port with exit code 4, `create-admin` activating authentication
with the password absent from the log and the store file; each test gets a free port), and
`tests/version_sync.rs` checks that `frontend/package.json` carries the workspace version,
see [testing.md](../development/testing.md). Unit and integration tests: argument parsing, exit code uniqueness, data directory creation and
failure, lifecycle order, rollback and timeout, module list, dependency direction, and
`tests/database_boundary.rs` (task 154): only `swr-storage` links a database driver, and no crate but
`swr-storage` holds SQL or names a database engine (`swr-config` may name engines: the `database` section).
`tests/goes_hrit_plugin.rs` (task 168): the reception wiring end to end
([swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md#plugin-and-pipeline)).
`tests/quality_history.rs` (tasks 226 and 423): the folding of synthetic snapshots over three minutes (exact minimum, maximum, mean,
last value, samples and unavailable samples; a flag as 0 or 1; the prefix filter; a sample folded once), the minute boundary,
nothing on the disk before the interval, the restart that reads the minutes back, a disk that refuses (kept, bounded and counted),
the daily deletion by `keepDays`, the service that writes the open minute when it stops and no row in the database, turning the history off and on, and
the counters as monitor measurements.

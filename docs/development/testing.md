# Testing policy

Principles, conventions and levels of the tests. Reference data format:
[reference-data.md](reference-data.md). CI: [ci.md](ci.md). Commands: [build.md](build.md).

## Principles

- Every feature is born with tests; tests are not left for the end.
- Every bug fix includes a regression test that reproduces the problem.
- Existing tests are not removed or disabled to make the build pass. Removal requires a
  justification recorded in the task.
- A feature is not done because it compiles.

## Test types (as applicable)

Unit, integration, end-to-end (E2E), regression, contract, property-based, fuzz, performance, stress
and security.

| Area | Emphasis |
|---|---|
| DSP blocks | Unit tests with synthetic signals; properties; performance |
| Decoders and packet parsers | Known vectors; fuzz (input comes from the air and is hostile by nature) |
| SDR-HAL | A single contract run against the simulated driver and the IQ file driver |
| Configuration | Validation, migration, atomic write, recovery from an invalid file |
| Web API | REST/WebSocket contract; authorization; limits |
| Frontend | Components; integration; E2E with Playwright; accessibility |

## Tools

- Rust: `cargo fmt`, `cargo clippy`, `cargo test`, `cargo audit`, `cargo deny`.
- Frontend: ESLint, TypeScript in strict mode, Vitest with Testing Library, Playwright (E2E).
- Versions: [dependencies.md](dependencies.md).

## Rust test conventions

- **Unit tests** live in the module (`#[cfg(test)] mod tests`) and test private behavior.
- **Integration tests** live in `<crate>/tests/` and use only the public surface of the crate.
- **Process-level tests** of the binary live in `crates/app/tests/process.rs`: they run the built
  `satwebreceiver` (`CARGO_BIN_EXE_satwebreceiver`) with a temporary data directory, detect readiness
  from its output (bounded wait, no fixed sleep), request termination as an operator would (Linux:
  `kill -TERM`; Windows: a Ctrl+Break event to the child's own process group) and check the exit code
  and the log. No test uses a shutdown path that operators do not have. Their helpers are in
  `crates/app/tests/common/mod.rs`.
- **Shared test helpers** (fixtures, synthetic signal generators, the SDR-HAL contract suite) live
  behind a `test-support` Cargo feature of the crate that owns them, enabled by consumers in
  `[dev-dependencies]`. They are never part of the default build.
- **Synthetic data** is generated in the test (tone, noise with fixed seed, known symbol sequence);
  randomness always has a fixed, printed seed.
- **`#[ignore]` is reserved** for two cases, with a fixed reason prefix and test name prefix:

| Case | Attribute | Name prefix | How to run |
|---|---|---|---|
| Real hardware (level 2) | `#[ignore = "hardware: <device>"]` | `hw_` | `cargo test -p <crate> --features <driver> -- --ignored hw_` |
| External reference data | `#[ignore = "external-data: <set-id>"]` | `ext_` | `cargo test -p <crate> -- --ignored ext_` |

  Hardware tests live in `tests/hw_<device>.rs` of the driver crate (platform detection, which needs
  no driver, has `crates/swr-core/tests/hw_platform.rs`, run on the machine itself with
  `SWR_HW_EXPECTED_PROFILE`); the device is chosen by the
  `SWR_HW_DEVICE` environment variable (serial number) when more than one is connected. CI never
  passes `--ignored`. Any other use of `#[ignore]` is a review failure.
- **Property tests** (parsers, DSP invariants, configuration round trips) use `proptest` (dev-dependency,
  added by task 047 for the FFT engine of `swr-dsp`); regression seeds are committed.
- **Fuzz targets** for every parser of over-the-air data (frames, packets, LRIT/HRIT headers) live in
  `fuzz/`, a `cargo-fuzz` project outside the workspace (nightly toolchain). They are not run in
  pull request CI; each parser task runs its target locally and records duration and result.
  Crashes found become regression tests in the crate. Current targets: `frame_sync` (the frame synchronizer of `swr-decoder` on hostile soft symbols with
  configurations chosen by the data, task 079; `crates/swr-decoder/tests/sync.rs` runs the same properties on
  the stable toolchain), `error_correction` (the concatenated decoder and Reed-Solomon codes of `swr-decoder` on hostile frames and codewords, task 080; `crates/swr-decoder/tests/correction.rs` runs the same properties on the stable toolchain; it compiles but was not run under libFuzzer, as below), `frame_decoding`, `packet_extraction` and `lrit_file` (the transfer-frame demultiplexer, the packet extractor, and the file assembler with the LRIT header parser of `swr-decoder` on hostile frames, zones, packets and files, tasks 081–083; `crates/swr-decoder/tests/frame.rs`, `packet.rs` and `transport.rs` run the same properties on the stable toolchain; they compile but were not run under libFuzzer, as below), `emwin` (the EMWIN handler and its ZIP reader on hostile files and archives, with small expansion limits, task 084; `crates/swr-plugin-goes-hrit/tests/emwin.rs` runs the same properties with `proptest` on the stable toolchain; it compiles but was not run under libFuzzer, as below), `text` (the text handler and the raw delivery of undocumented kinds on hostile data fields and files, task 169; `crates/swr-plugin-goes-hrit/tests/text.rs` runs the same properties with `proptest` on the stable toolchain; it compiles but was not run under libFuzzer, as below), `backup_archive` (the backup archive reader and its manifest on hostile files, task 030; seed corpus `tests/data/backup/`; `src/backup/tests.rs` runs mutated archives through the same reader on stable; it compiles but was not run under libFuzzer, as below), `config_document` (parse and validate a configuration document, task 028; seed corpus `tests/data/config/`, run command in the target's header; same status as below, with `crates/swr-config/tests/validation.rs` running the same code over generated hostile input on stable), `rice` (the
  Rice decoder of `swr-decoder` and the decompression of compressed image files of `swr-plugin-goes-hrit` on hostile
  coded data, parameters and holes, task 202; `crates/swr-decoder/tests/rice.rs` and
  `crates/swr-plugin-goes-hrit/tests/file_reconstruction.rs` run the same properties on stable; **run under
  libFuzzer** on 2026-11-14, Windows x86_64 with AddressSanitizer: 778 661 executions in 300 s, no crash, peak
  RSS 246 MB) and `ws_client_message` (the
  WebSocket incoming message parser of `swr-api`, task 025); it compiles (`cargo check --manifest-path
  fuzz/Cargo.toml`) but was not run under libFuzzer, which needs the nightly toolchain and
  `cargo-fuzz` not available when the task was executed. `crates/swr-api/tests/parser_fuzz.rs` runs the
  same parser over generated hostile input on the stable toolchain in every test run.
- **Running a target without `cargo-fuzz`** (Windows x86_64, MSVC; what task 202 used): from `fuzz/`, with the
  nightly toolchain,
  `RUSTFLAGS="-Cpasses=sancov-module -Cllvm-args=-sanitizer-coverage-level=4 -Cllvm-args=-sanitizer-coverage-inline-8bit-counters -Cllvm-args=-sanitizer-coverage-pc-table -Cllvm-args=-sanitizer-coverage-trace-compares --cfg fuzzing -Cdebug-assertions -Coverflow-checks -Clink-arg=/include:main -Zsanitizer=address" cargo +nightly build --release --bin <target> --target x86_64-pc-windows-msvc --target-dir target/libfuzzer-asan`
  (the explicit `--target` keeps build scripts uninstrumented; AddressSanitizer provides the coverage section
  symbols on MSVC), then run `target/libfuzzer-asan/x86_64-pc-windows-msvc/release/<target>.exe <corpus folder>
  -max_total_time=300` with the folder of the MSVC tools (`clang_rt.asan_dynamic-x86_64.dll`) on `PATH`.
- **Run of task 086** (2026-11-15, Windows x86_64, the procedure above, 300 s each, empty corpus): `frame_sync`,
  `error_correction`, `frame_decoding`, `packet_extraction`, `lrit_file`, `emwin`, `image` and `text` ran clean, so
  the targets above marked "not run under libFuzzer" have now been run; `frame_sync` first stopped on its frame
  bound, a defect fixed by that task (executions and memory per target in
  [goes-hrit-compatibility.md](../protocols/goes-hrit-compatibility.md#fuzzing)). `config_document` and
  `ws_client_message` were not run.
- **Performance tests** measure on the target platforms and are recorded, not asserted in CI
  (milestone M9).

## SDR-HAL contract suite

One suite, defined once in `swr-sdr-hal` (`testing` module, `test-support` feature), parameterized
by a driver factory and run by every driver: the simulated driver (task 046) and the IQ file driver
(task 065) in level 1, each native driver in level 2 (`hw_` tests). Checks, the target declaration
and how a driver joins:
[../modules/swr-sdr-hal.md](../modules/swr-sdr-hal.md#contract-suite). It checks, against the
reported capabilities:

1. Discovery returns stable identifiers; connecting to a busy device fails with a typed error.
2. Capabilities are consistent (ranges non-empty, sample formats listed, Bias-T flag present).
3. Every setter accepts values inside the reported range and rejects values outside it; an
   unsupported feature (Bias-T, AGC) returns `Unsupported` and changes nothing.
4. Stream lifecycle: start, read, stop, restart; stop is idempotent; disconnect while streaming
   ends the stream cleanly.
5. Sample blocks: native format as reported, count within capacity, sequence numbers strictly
   increasing, sample rate and center frequency matching the configuration.
6. Sample loss: a forced gap (simulated driver, truncated file) is reported, never hidden.
7. Status reports the real state after each operation.

The IQ file driver additionally replays a SigMF recording bit-exactly.

### Network test servers

Remote sources (rtl_tcp, SpyServer; [ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md))
are tested in level 1 against `swr_sdr_hal::testing::net_server::TestServer` (task 279), a scriptable TCP
server on the loopback: greeting, generated stream at a set rate, recorded commands, stall, close, refused
port and restart on the same port. No test depends on an external host or a real DNS: name lookups are
injected (`testing::net::Resolver::with_lookup`), and only `localhost` and literal loopback addresses reach
the system resolver. Every wait is bounded and waits for a condition; time limits under test are set short
(hundreds of milliseconds) with a margin of 1.5 s. Real servers and boards are level 2 (task 284).
Details: [swr-sdr-hal.md](../modules/swr-sdr-hal.md#test-server).

## Frontend strategy

| Level | Tool | Scope |
|---|---|---|
| Unit | Vitest | Pure functions: formatting, unit conversion, state reducers, API client parsing |
| Component | Vitest + Testing Library (jsdom) | One component: rendering of each standard state (loading, empty, error, `Not Implemented`, `Unsupported`), user interaction |
| Integration | Vitest + Testing Library | A screen with the API client replaced by a typed fake at the module boundary (no network) |
| E2E | Playwright | The built frontend served by the real backend binary (a temporary data directory, a free local port, no mocked API; the simulated driver once it exists); Chromium in CI ([how to run](../modules/frontend.md#end-to-end-tests)); the cross-style matrix of the collection screens is `frontend/e2e/layout-styles.spec.ts` ([layout-styles.md](../frontend/layout-styles.md#tests)) |
| Accessibility | Testing Library and Playwright | Queries by role and accessible name; keyboard navigation through menus and dialogs; contrast tokens checked in the design system task. `axe-core` runs in the component tests (jsdom, without the contrast rule) and, since task 023, in the E2E tests through `@axe-core/playwright` in a real browser (with the contrast rule), in both themes |

Components are queried by role and label, not by CSS class. Snapshot tests of whole screens are
not used.

## End-to-end tests

On a build server a failed end-to-end test is run once more (`retries` in `frontend/playwright.config.ts`); on a
developer's computer it is not. A test that passed only on the second run is listed as flaky in the run's log: it is a
timing defect and is fixed like any other.

## Hardware: two levels

**Level 1 — automated, no hardware (always runs in CI):** mocks, simulators, IQ files, reference
data, protocol tests and driver tests with a simulated interface.

**Level 2 — real hardware (manual, recorded execution):** Airspy, Airspy Mini and RTL-SDR Blog V3
(PlutoSDR was withdrawn on 2026-11-22). These tests are marked separately (see the table above) and never block CI.

Physical compatibility is declared only after the corresponding level 2 test, with a record of
equipment, platform, date and result in `docs/hardware/`.

### Hardware campaign

Task 045. One common campaign runs the same contract suite and measurements on every device, so results
compare across devices and platforms. The runner is `swr_sdr_hal::testing::campaign` (feature
`test-support`, `src/testing/campaign/`; no driver knowledge: it works from the capabilities the unit
declares) and is tested without hardware on simulated units (`tests/campaign_simulated.rs`, level 1).
The campaign on a real unit is `tests/hardware_campaign.rs`: one `#[ignore = "hardware: <device>"]` test
per driver (`hw_campaign_airspy`, `hw_campaign_rtlsdr`, `hw_campaign_soapysdr`), present only when the driver feature is compiled
in, never part of the default `cargo test`.

```text
cargo test --release -p swr-sdr-hal --features driver-airspy,test-support --test hardware_campaign -- --ignored hw_campaign_airspy --nocapture --test-threads 1
```

Run it **in the release profile** on the machine the unit is plugged into, with the unit free (stop a
SpyServer or station that owns it, and start it again afterwards). Environment, all optional:
`SWR_HW_DEVICE` (serial), `SWR_HW_HOST` (label of the machine in the result, default `unnamed`; no host
name or address is recorded), `SWR_HW_LIBRARY` and `SWR_HW_FIRMWARE` (read by the operator), `SWR_HW_RUN_SECONDS`
(each streaming run, default 10), `SWR_HW_RATES` (comma list), `SWR_HW_CENTER` (Hz), `SWR_HW_CYCLES`
(connect cycles, default 5), `SWR_HW_NOTES`, `SWR_HW_RESULTS_DIR` (default `docs/hardware/results/`),
`SWR_HW_BIAS_TEE=1` and `SWR_HW_UNPLUG_CMD` / `SWR_HW_REPLUG_CMD`.

| Step | What it does | Pass criterion |
|---|---|---|
| Contract suite | `run_contract_suite` on the unit (it switches the Bias-T when the unit has one) | no violation |
| Streaming, per rate and format | every listed rate, the ends of every range and the common rates (0.25 to 10 MS/s) the unit accepts, in every format it delivers, for `SWR_HW_RUN_SECONDS`: samples against the nominal count, samples lost by origin (reads, library counter, driver counter), reads with a discontinuity, timeouts, longest wait between reads, gaps of the RTL2832 test counter, CPU of the process and of the reading thread, temperature, last driver error | the stream does not end in error; loss is **measured, not a failure** |
| Setting round trips | frequency (both ends and the center), sample rates, every gain level and preset end, every AGC mode: the value the unit returns must be the one its status shows | consistent |
| Retune while streaming | when the unit allows it: samples keep flowing after each retune | samples after each |
| Bias-T | only with `SWR_HW_BIAS_TEE=1` (antenna port open or meant to be powered): on and off while streaming, status read back; a unit without Bias-T must refuse the command as unsupported | status follows; left off |
| Connect cycles | connect, stream 0.3 s, disconnect, `SWR_HW_CYCLES` times | all complete |
| Unplug and replug | only with both commands: the reader must end `Disconnected` and the status `Lost`; then the unit must be discovered again and stream | as described |

A run is **lossless** when it delivered at least 99 % of the nominal count with no loss in any counter
(one test-counter gap is tolerated: the first buffer after the start of an RTL2832U stream). CPU is the
share of one core: on Linux from `/proc/self/stat` and `/proc/thread-self/stat` (exact to 10 ms); on Windows
the process time asked of PowerShell around the run (an order of magnitude, with the 15.6 ms clock
and the call's own latency), the reading thread not available. The unit's own loss and bus errors the
library cannot report stay invisible (`NotObservable`): that is why the RTL-SDR runs in test mode.

The result goes to `docs/hardware/results/<date>-<time>-<driver>-<serial tail>-<host>.json` (schema
`swr-hardware-campaign/1`: `device`, `host`, `capabilities`, `contractSuite`, `streams`, `roundTrips`,
`steps`, `notes`; the serial is masked to its last four characters) and the Markdown record is printed for the
device document. The campaign fails only on a contract violation, an error, an inconsistent round
trip or a failed step.

**Unplug and replug hooks.** A hook must be a *soft* unplug that the unit survives. On the Raspberry Pi 4 writing `0` then
`1` to `/sys/bus/usb/devices/<port>/authorized` makes the reader end `Disconnected` within milliseconds, but the
**Airspy Mini then never re-enumerates** (`can't set config #1, error -71`, then `Device not responding to setup
address`); `usbreset`, a driver unbind and `uhubctl` (the Pi 4 does not switch the port's power) do not recover
it, only a physical unplug does. Do not use those on an Airspy: unplug by hand, or leave the step *not run*.

### Test devices

The owner keeps two Raspberry Pi boards for development and level 2 runs, reached by SSH with a key
(host aliases in the developer's SSH configuration):

| Host | Board | State |
|---|---|---|
| `pi-station` | Raspberry Pi 4 | NVMe disk; holds a copy of the project and the reference captures |
| `pi-station-2` | Raspberry Pi 3 | Mechanical (spinning) disk, no microSD; nothing installed; an RTL-SDR dongle is plugged in |

**Availability:** the boards are powered on only when the owner uses them, so they may be off. A
session checks with `ssh <host> true` first; if the host does not answer, it records the Linux ARM64
run as not executed and continues, never as a failure and never as compatibility declared without the test.
A session keeps remote work short (it costs tokens) and stops every process it starts on a board.


## Reference data

- IQ recordings make it possible to reproduce a reception for development, debugging, algorithm
  comparison, performance validation and regression. The system does not depend on real
  transmissions alone.
- Format: SigMF recordings and a per-set manifest with expected results
  ([reference-data.md](reference-data.md)).
- Small data sets (packets, frames, LRIT/HRIT files, expected images) stay in the repository under
  `tests/data/`. API response samples live in `tests/data/api/`: the backend contract tests verify
  them (`SWR_UPDATE_SAMPLES=1` rewrites them) and the frontend client tests read them, so both sides
  test the same contract. Large IQ recordings stay outside Git, identified by size and SHA-256.
- For GOES HRIT, compare against reference results using: IQ files, known packets, LRIT/HRIT files,
  reconstructed images, error cases and incomplete transmissions. Sets, expected results and their
  origin (Goestools): [catalogue](../../tests/data/goes-hrit/README.md) (task 077; reconstructed
  images Blocked, task 200).

## Tests under load

A test that fails on a saturated machine has a cause in the test or in the product; it is found and
fixed, never classified as intermittent. The check (task 199): start 16 busy-loop processes on an
8-core machine (twice the cores), run `cargo test --workspace --no-fail-fast` three times in a row, stop
the loops. Run it with nothing else running; three consecutive rounds without a failure are the goal,
and `cargo fmt --check` and `cargo clippy --workspace --all-targets` stay clean. On Windows the loops
are `powershell -NoProfile -Command "while($true){}"` processes.

What the rounds found, as rules for new tests:

- **Wait for a condition, never for a time, and for a count the machine can reach.** A test that sleeps
  600 ms and then expects 100 offers of a 1 ms feeder measures the scheduler. Wait until the count is
  reached (`Feeding::wait_offers` in `swr-pipeline/tests/errors.rs`).
- **"Nothing happened" is proved by the runner's settled signal, never by a sleep.** The auto-products runner counts
  the index notices it has taken (`AutoProducts::events_taken`); the test waits until that equals what the index published
  and every animation job ended (`Auto::settle` in `swr-image/src/tests/auto_products.rs`), then asserts the absence.
- **Shut a threaded component down with the test deadline.** A worker in the middle of a job at lowered priority ends
  when the job does, which took over a minute on a saturated machine: the tests use `shutdown_within(PATIENCE)` (a hang
  bound of 240 s, never what makes a test pass), not the product's 5 s join deadline.
- **The hang bound can be lowered for a mutation check.** In `swr-image` the waits and the shutdown of the tests use `hang_bound()`
  (`src/tests.rs`): `PATIENCE` (240 s) unless the environment variable `SWR_TEST_HANG_BOUND_SECS` holds a positive number of
  seconds. A check that breaks the code on purpose runs with, for example, `SWR_TEST_HANG_BOUND_SECS=10`, so a test that waits for
  what the broken code never makes fails in about 10 s; a normal run, loaded or not, keeps the 240 s bound (task 434).
- **A rate is a relation to the producer's counters.** The spectrum test compares frames published with samples delivered
  (never more than one frame per stride of samples, plus one frame for each block the tap lost, because the tap restarts its
  window at a lost block and the first frame after a restart needs only the FFT size; a lower bound that allows for the lost
  blocks) and the client's rate limit with the dispatcher's own frame instants and its
  rate-limited counter, never frames counted in a number of seconds.
- **Serialize tests that run threaded pipelines in one binary** (`support::serial()`). A pipeline hands
  each unit from thread to thread; on a saturated machine every handoff waits for the scheduler, and
  several pipelines at once, each with its feeder and supervisor, slow each other by far more than their
  share (conditions that took 4 s alone did not happen in 120 s).
- **A mock clock must not run faster than the product's real-time limits.** A mock clock that jumps ten
  seconds per window turned a descheduled stage into a "stalled" one; such a test sets the limit it does
  not measure out of the way.
- **Compare the measurement with what happened, not with the plan.** The rate, time and fill-level
  assertions of `swr-pipeline/tests/metrics.rs` compare with the injected real-time pattern, which a
  saturated machine cannot deliver; they run when a thread round trip is fast (`saturated()`), the feeder kept
  its schedule and the processing queue dropped nothing, and the
  invariants that hold at any speed (counts, consistency of ratio and rate) always run.
- **Do not let a warning condition of the product enter an order test.** The history of transitions in
  `states.rs` is checked with the no-input and drop thresholds out of reach; the lock condition is the
  only one wanted.
- **The frontend waits are hang bounds, not times.** `waitFor` and `findBy*` default to 1 s, which a saturated machine passes while a file read or a timer is still on its way (`tables2d.test.tsx` flaked on it twice); `src/test/setup.ts` sets 30 s and Vitest's test timeout is 60 s, so a test asserts a condition and never races the clock.
- **A limit that is wide enough on an idle machine is not a limit.** The scan time limit of the discovery
  test is three seconds, wide enough for the fast driver's thread to answer on a saturated machine.
- **A lowered-priority thread can wait very long.** The IQ writer runs at a lowered priority; `stop`
  waits at most `STOP_TIMEOUT` (10 s) and then answers `dsp.recording_stop_timeout`
  ([swr-dsp.md](../modules/swr-dsp.md#errors)) instead of a summary with no samples. The recording tests
  set the wait to their guard (`Recordings::set_stop_timeout`): they check what a stop produces, and one
  test checks the timeout.
- **Make the interval longer than the lateness.** The monitor service test samples every 200 ms (slow
  group 1.2 s), not every 20 ms: a late wake samples every group that is due at once.

- **A counter raised after the answer is a counter the test must wait for** (task 385). The WebSocket
  violation counter is raised after the error message is sent, the store releases the octets of a
  product after it counts it written, and the image runner counts a give-up before it clears the waiting
  scan: assert the pair after a deadline-bound wait for the final state, never right after the event
  that precedes it. A speed assertion (blocks in 4 s) is replaced by relations that hold at any speed
  (counts reached with a deadline, "published plus dropped never exceeds acquired").
- **Focus and effects in component tests are asynchronous**: `waitFor` the focus and the subscription,
  and give a test that needs two requests its own timeout.

### Weekly repetition under load

A manual check (task 435), run before a release and after a change that touches timing:

```
python scripts/load-repeat.py
```

It keeps one busy process per core while it runs `cargo test` of `swr-api` and `swr-image` 10 times each and the whole
vitest suite once, prints the failures by name, exits non-zero when a run fails and leaves no process behind. It takes
about half an hour on an 8-thread PC and runs on Windows and Linux. It is not a CI job: the hosted runners give no
stable load. A test that fails only here gets a task of its own.

### Alerts under load

`crates/app/tests/alerts_load.rs` (task 322, simulated driver, no hardware, run with `cargo test -p satwebreceiver --test alerts_load`)
runs the same simulated reception twice for eight seconds, with an induced loss of 4,000 samples: with the alerts off and with every
alert source enabled, a flood of 20,000 sign-in failure events and a webhook that answers 503. The Sample Loss and Buffer Overruns
readings must be equal in both runs (the loss is the induced one, no overrun) and the sample rate within 15%. The alert queues stay
bounded: the events that did not fit are counted (`alerts.events_lost`), the queue of the channel holds at most 64 messages. A second
test checks that delivery follows the degradation level of operational information: five alerts are sent at once at the normal level
and at most one in three seconds at the critical level. A run on a Raspberry Pi is not part of this test; it stays pending until the
owner asks for it.

## Security tests

The security suite (`crates/swr-api/tests/security/` and the security tests of tasks 119–122) runs with the
workspace tests and as the `security` CI job, which adds a 20 s libFuzzer run of every target. A new route is
covered by the endpoint matrix without a test of its own; a new parser of external input gets a fuzz target
(or a deterministic twin) and a line in [../security/security-tests.md](../security/security-tests.md). Results:
[../security/test-results.md](../security/test-results.md). A long run behind an environment variable
(`SWR_SECURITY_LONG`) is not `#[ignore]` and prints that it was skipped.

## Continuous integration

Platform: GitHub Actions. Checks: formatting, lint, build, unit tests, applicable integration tests,
dependency verification, security audit and documentation verification (links, anchors and index
coverage). Matrix: Linux x86_64, Linux ARM64 and Windows x86_64. Support for a platform is not
declared because the code compiles on another one. Jobs and branch protection: [ci.md](ci.md).

## Test report

Every test report (in CI and in the "Execution log" of the tasks) distinguishes:

| Category | Meaning |
|---|---|
| Executed | It ran; report passed or failed |
| Not executed | It did not run; report the reason |
| Blocked | Depends on something unavailable |
| Requires real hardware | Level 2 test pending |

Template for the "Execution log" of a task:

```markdown
**Tests**
- Executed: <command or suite> — <platform> — passed | failed (<detail>)
- Not executed: <test> — <reason>
- Blocked: <test> — <missing dependency>
- Requires real hardware: <test> — <device>
```

No change is approved with an unjustified failure in the mandatory tests.

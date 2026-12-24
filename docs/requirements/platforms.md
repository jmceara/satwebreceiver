# Requirements — platforms and hardware

## Required platforms

Raspberry Pi 3, Raspberry Pi 4, Raspberry Pi 5, Linux ARM64, Linux x86_64, and Windows x86_64. All
with a 64-bit operating system. There is no 32-bit support. No Raspberry Pi 5 is available for tests (owner,
2026-12-24): it is expected to run the same 64-bit ARM build, its profile values are estimates, and it is not tested.

## Performance profiles

The system identifies the platform it runs on and adapts the performance settings. Specific
profiles for: Raspberry Pi 3, Raspberry Pi 4, Raspberry Pi 5, Linux computers, and Windows
computers.

Differences to consider: processing capacity, number of cores, available memory, SIMD instructions,
memory bandwidth, storage performance, and resources for parallel processing.

- Do not assume that Raspberry Pi 5 resources exist on the Raspberry Pi 3.
- The application works properly on limited hardware, prioritizing continuity of reception.

Implementation: `swr-core` (task 153, [../modules/swr-core.md](../modules/swr-core.md#platform-and-performance-profile)).

### Platform description

Detected once at startup from local sources only (no external command, no network access); a value
that cannot be read is reported as unknown (`null` in the API), never guessed, and detection never
fails the startup.

| Value | Linux | Windows |
|---|---|---|
| Operating system, architecture, hardware model | Task 024 identification (`os-release` through `sysinfo`; device tree `model`, then DMI product name) | `sysinfo` |
| Board | Device tree `model`, then the board entries of `compatible` (`raspberrypi,4-model-b`…). The SoC alone does not identify a board | Not applicable (`other` when a product name exists, else `unknown`) |
| Logical and physical cores | `/proc/cpuinfo` (`processor` entries; distinct `physical id`/`core id` pairs; on ARM64, where the kernel publishes neither, physical = logical because the supported cores have no SMT), operating system calls when unreadable | `available_parallelism`, `sysinfo` |
| Installed memory | `/proc/meminfo` `MemTotal` | `sysinfo` |
| SIMD sets | Detected at run time: NEON on ARM64; SSE4.2, AVX2, AVX-512F on `x86_64` | Same |
| Storage class of the data directory | Mount from `/proc/self/mountinfo`, block device from `/sys/dev/block/<major>:<minor>`: `usb` (USB bus), `sd_card` (MMC bus: SD card or eMMC), `ssd` (NVMe, or `queue/rotational` = 0), `hdd` (`rotational` = 1), `unknown` (virtual or network file systems, device mapper, unreadable) | `unknown` (not determined in this version) |

Board families: `raspberry_pi_3` (3 B, 3 B+, 3 A+, CM3, CM3+), `raspberry_pi_4` (4 B, 400, CM4, CM4S),
`raspberry_pi_5` (5, 500, CM5), `other` (identified but none of these, including the Zero 2 W and PCs),
`unknown`.

### Selection

| Platform | Profile | Reason |
|---|---|---|
| Linux ARM64, Raspberry Pi 3 / 4 / 5 identified | `raspberry_pi_3` / `raspberry_pi_4` / `raspberry_pi_5` | `board` |
| Linux ARM64, any other board or no identification | `raspberry_pi_3` values, flagged as fallback | `unknown_arm64_board` |
| Linux `x86_64` | `linux_computer` | `operating_system` |
| Windows `x86_64` | `windows_computer` | `operating_system` |
| Anything else (another system, Windows on ARM64) | `raspberry_pi_3` values, flagged as fallback | `unsupported_platform` |

The fallback is the smallest profile: an unknown board never receives the values of a larger one. The
log records the fallback as a warning, the API reports `fallback: true`.

### Profile catalog

**Every value below is an estimate** until the platform validation and performance tasks (126–134,
Phase 13) measure it on the target; the API reports `estimate: true` for each one. Values are sized for
the worst sample format of the pipeline (complex `f32`, 8 bytes per sample). *L* is the logical core
count (2 when unknown).

| Parameter | Unit | Hard limits | Pi 3 | Pi 4 | Pi 5 | Linux / Windows computer | Justification |
|---|---|---|---|---|---|---|---|
| `blockSizeSamples` | samples (power of two) | 1024–1 048 576 | 16 384 | 32 768 | 65 536 | 65 536 | About 2–30 ms of samples at 2.4–10 MS/s: large enough to amortize per-block overhead, small enough for the L2 cache of each SoC (512 KiB on the Pi 3) |
| `poolBlockCount` | blocks | 8–1024 | 32 | 64 | 96 | 128 | Pool memory: 4 MiB (Pi 3, 1 GB RAM), 16 MiB (Pi 4), 48 MiB (Pi 5), 64 MiB (computers) at 8 bytes per sample |
| `processingQueueCapacity` | blocks | 2–1024 | 16 | 32 | 48 | 64 | Half the pool: the rest stays free for taps, the recorder and the blocks being processed |
| `tapQueueCapacity` | blocks | 1–256 | 2 | 4 | 4 | 8 | Lossy subscribers (spectrum, recorder) must not hold pool blocks the processing queue needs |
| `decodeQueueCapacity` | blocks | 1–1024 | 8 | 16 | 16 | 32 | Backpressure buffer between the signal and decode segments |
| `productQueueCapacity` | products | 1–1024 | 16 | 32 | 32 | 64 | Absorbs storage stalls (SD card write latency) before the decode segment waits |
| `mergePipelineSegments` | flag | — | `true` | `false` | `false` | `false` | The Pi 3 has four slow cores shared with acquisition, the runtime and the system: one DSP thread per pipeline |
| `dspWorkerCount` | threads | 1–64 | 1 | 2 | 3 | *L*/2, 1–8 | Cores left after acquisition, the runtime and the system |
| `fftMaxSize` | bins (power of two) | 256–65 536 | 4096 | 8192 | 16 384 | 65 536 | FFT cost per frame grows with *N log N*; the Pi 3 keeps one core below half load at the frame rate below |
| `fftMaxFramesPerSecond` | frames per second | 1–60 | 10 | 20 | 25 | 30 | Secondary visual (priority 6): enough for a fluid waterfall, never more than the display needs |
| `imageWorkerCount` | threads | 1–16 | 1 | 2 | 2 | *L*/4, 1–4 | Image jobs are background work at lowered priority |
| `runtimeWorkerThreads` | threads | 1–64 | 1 | 2 | 2 | *L*/2, 1–4 | Asynchronous runtime (HTTP, WebSocket, timers); I/O bound |
| `runtimeBlockingThreads` | threads | 4–512 | 8 | 16 | 16 | 32 | Short blocking calls (file and SQLite reads, OS queries); bounded so a burst cannot exhaust memory |
| `wsClientQueueCapacity` | messages | 8–1024 | 32 | 64 | 64 | 64 | Outgoing queue of one WebSocket client (16 clients at most) |
| `monitoringIntervalMs` | ms | 500–60 000 | 5000 | 2000 | 1000 | 1000 | Sampling CPU, memory and temperature costs CPU time; the Pi 3 samples least often |
| `interfaceUpdateIntervalMs` | ms | 250–10 000 | 500 | 250 | 250 | 250 | Shortest interval between two updates of a state channel; 250 ms keeps the 4-per-second channel contract |
| `cpuWarningPercent` | percent | 50–99 | 80 | 80 | 80 | 85 | CPU usage from which the dashboard marks a warning (task 032) |
| `cpuErrorPercent` | percent | 60–100 | 95 | 95 | 95 | 95 | CPU usage from which it marks an error |
| `memoryWarningPercent` | percent | 50–99 | 80 | 80 | 80 | 85 | Memory in use (without reclaimable cache) from which it marks a warning |
| `memoryErrorPercent` | percent | 60–100 | 92 | 92 | 92 | 95 | Memory in use from which it marks an error; leaves headroom on the 1 GB Pi 3 |
| `temperatureWarningCelsius` | °C | 40–100 | 70 | 70 | 70 | 75 | CPU temperature from which it marks a warning; the Raspberry Pi firmware starts to throttle at 80 °C |
| `temperatureErrorCelsius` | °C | 50–110 | 80 | 80 | 80 | 90 | CPU temperature from which it marks an error |
| `storageWarningPercent` | percent | 50–99 | 80 | 85 | 85 | 85 | Used space of a volume from which the dashboard marks a warning and a notification is published (task 033); the SD card of a Pi 3 fills faster in relative terms |
| `storageErrorPercent` | percent | 60–100 | 92 | 95 | 95 | 95 | Used space from which it marks an error |
| `degradationElevatedPercent` | percent | 40–74 | 60 | 65 | 70 | 70 | Load from which secondary visuals are reduced; smaller boards react earlier |
| `degradationHighPercent` | percent | 75–89 | 75 | 80 | 80 | 80 | Load from which operational information is reduced |
| `degradationCriticalPercent` | percent | 90–99 | 90 | 92 | 95 | 95 | Load from which storage and processing defer optional work |
| `databaseReadConnections` | connections | 1–16 | 1 | 2 | 2 | *L*/2, 1–4 | Read connections of the database, one thread each, beside the single writer ([../modules/swr-storage.md](../modules/swr-storage.md#database)); readers wait on the disk, not the CPU, so a few are enough |
| `databaseQueueCapacity` | requests | 1–1024 | 16 | 32 | 32 | 64 | Each request queue of the database (reads, writes); a full queue refuses with the busy error, never grows (task 154) |

The hard limits of the three degradation thresholds are disjoint, so any combination of overrides
keeps them ordered. The warning and error thresholds of the dashboard (tasks 032 and 033) overlap in their hard
limits: when an override puts an error value below its warning value, the monitoring raises the error
value to the warning value (`Thresholds::new`), so an error never shows before a warning. The
`monitoring` section of the configuration stays reserved: these thresholds are profile parameters, set
through `processing.profileOverrides` like every other sizing value.

Consumers read their sizing from the profile (`PerformanceProfile::value`), never from their own
constants: today the asynchronous runtime (`runtimeWorkerThreads`, `runtimeBlockingThreads`), the
WebSocket client queue (`wsClientQueueCapacity`) and the `system.status` channel
(`interfaceUpdateIntervalMs`); the block pool (057), queues (058), threads (060), FFT (047), pipeline
(069) and monitoring (031) read theirs in their own tasks.

### Overrides

Each parameter may be overridden in `processing.profileOverrides`
([configuration](../operations/configuration.md#options)). An override is validated against the hard
limits above (unknown parameter, out of range, not a power of two and wrong type are refused), takes
effect only after a restart (the profile is immutable once selected) and is reported by
`GET /api/v1/system/platform` (`overridden`, `value` and `profileValue` of the parameter, and the
`overrides` list) and in the startup log.

## Controlled degradation

Under high load, prioritize: (1) SDR sample acquisition; (2) preservation of the reception
buffers; (3) processing and decoding; (4) storage of the received data; (5) updating of the
operational information; (6) secondary visual updates.

Non-essential features may reduce their update rate. The interface never compromises reception.
Implementation and level contract:
[../architecture/data-flow.md](../architecture/data-flow.md#controlled-degradation).

## Support declaration

Support for a platform is declared only after validation on that platform itself (Phase 13);
compiling on another platform does not count. Platform detection has its own real-hardware test
(`hw_` test of `swr-core`, [../development/testing.md](../development/testing.md)); its runs are
recorded in [../hardware/platform-detection.md](../hardware/platform-detection.md). A detection run is
not a support declaration.

The downloadable ARM64 archive (one for Raspberry Pi 3 and 4) is smoke-tested on a Raspberry Pi 3
([release-artifacts.md](../development/release-artifacts.md#linux-arm64), task 138).
Linux ARM64 is validated natively for the software (builds, level 1 suite, driver features) on a
Raspberry Pi 4 ([../hardware/platform-linux-arm64.md](../hardware/platform-linux-arm64.md), task 126);
that is not a declaration of reception on any board, which tasks 127 and 128 make (Raspberry Pi 5: not tested).

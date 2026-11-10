# Architecture — modules

The 17 modules, their responsibilities and what they may depend on. Initial version: the contract
signatures (traits, types, events) are defined in task 002 and then maintained in `docs/modules/`.

The crate names are the initial proposal (`swr-` from SatWebReceiver); task 002 confirms them.

| # | Module | Crate | Layer | Responsibility | May depend on |
|---|---|---|---|---|---|
| 1 | Application Core | `swr-core` | 0 | Shared types, errors, standard states, event bus, platform identification | — |
| 2 | SDR Hardware Abstraction Layer | `swr-sdr-hal` | 2 | Single SDR device contract, per-device drivers and IQ file source (playback) | core |
| 3 | Device Manager | `swr-device` | 2 | Discovery, exclusive device ownership, reconnection, state | core, sdr-hal, config |
| 4 | Signal Processing Engine | `swr-dsp` | 2 | Independent, testable DSP blocks; FFT; IQ recording | core |
| 5 | Satellite Manager | `swr-satellite` | 3 | Versioned satellite profiles and their selection | core, config |
| 6 | Plugin Manager | `swr-plugin` | 3 | Registry of internal plugins and their metadata | core |
| 7 | Pipeline Engine | `swr-pipeline` | 3 | Assembly, execution, states and metrics of pipelines, independent of protocol | core, dsp, plugin |
| 8 | Decoder Engine | `swr-decoder` | 3 | Frame synchronization, error correction, packets, LRIT/HRIT reconstruction | core, dsp |
| 9 | Image Processing Engine | `swr-image-proc` | 3 | Enhancement and composition operations; always produces derived versions | core |
| 10 | Image Manager | `swr-image` | 3 | Index, organization and querying of images and products | core, storage, image-proc |
| 11 | Storage Manager | `swr-storage` | 1 | File layout, SQLite, retention, safe writing | core, config |
| 12 | Configuration Manager | `swr-config` | 1 | `satwebreceiver.json`: schema, validation, migration, atomic write, backup | core |
| 13 | Web API | `swr-api` | 4 | REST and WebSocket; serves the frontend | layers 0–3, auth |
| 14 | Monitoring | `swr-monitor` | 1 | CPU, memory, temperature, disk, processing metrics | core |
| 15 | Logging | `swr-logging` | 1 | Centralized logs by category, rotation, querying | core |
| 16 | Authentication and Authorization | `swr-auth` | 4 | Users, sessions, permissions, credentials | core, config, storage |
| 17 | Frontend | `frontend/` | — | Web interface; consumes only the Web API | — |

Composition root: binary crate `satwebreceiver` (`crates/app`), the only place that knows all the
modules and connects them at startup.

## Dependency rules

- Only downward or within the same layer, and only according to the "May depend on" column.
  A new dependency requires updating this table in the same change.
- Communication between modules of the same layer that cannot reference each other happens through
  `swr-core` events or through injection done in the composition root.
- Only `swr-sdr-hal` contains SDR driver FFI. Only `swr-device` opens devices.
- Only `swr-storage` opens the SQLite database. Only `swr-config` reads and writes the configuration
  JSON.
- Only `swr-api` knows HTTP and WebSocket.
- Protocol plugins (GOES HRIT and the following ones) live in their own crates
  (`swr-plugin-<protocol>`), depend on `core`, `dsp`, `decoder` and `plugin`, and are registered in
  the composition root.

## Stable contracts

The following are contracts and follow versioning and consumer assessment before changing: public
traits of the crates, REST/WebSocket API, `satwebreceiver.json` schema, SQLite schema, plugin
metadata and the format of the reference data sets.

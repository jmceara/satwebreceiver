# Modules — index

Documentation specific to each implemented module: what it does, public contract, configuration,
errors, metrics and tests. One file per module, named after the crate (e.g., `swr-config.md`).

The document of a module is created by the task that implements it and listed here.

| Document | Purpose | Consult when |
|---|---|---|
| [app.md](app.md) | Composition root: startup and shutdown sequence, arguments, signals, exit codes | Changing how the process starts or stops |
| [swr-alert.md](swr-alert.md) | Alert Engine: the rule model, its evaluation with noise control and the catalogue of alert sources with the publisher of each (sampled and security sources pending, task 314) | Working on alerts (epic 186) |
| [swr-core.md](swr-core.md) | Layer 0 crate: shared types, errors, event bus, platform and profile, sample blocks and block pool | Adding anything shared by several crates |
| [swr-config.md](swr-config.md) | Configuration Manager: schema of the 15 sections, loading, precedence, migration, snapshots and change event, field descriptors, errors | Reading or extending the configuration |
| [text-index.md](text-index.md) | Search database of the received text (EMWIN bulletins, DCS messages): own SQLite file behind a trait, FTS5, memory buffer written at an interval and at shutdown, queries over buffer and database, retention, configuration and monitoring | Working on the text search (tasks 376–379) |
| [swr-storage.md](swr-storage.md) | Storage Manager: the minimal product store (directory layout, atomic writes, no overwrite, failure and shutdown rules); database store; the product index repository; retention not implemented | Storing products or working on this crate |
| [swr-image.md](swr-image.md) | Image Manager: the product index (schema, extraction, indexing on arrival and removal, re-indexing, query contract, events, source headers and history; the enhancement worker, the preview and the derived versions, editing a version from its recipe) | Working on the image index or anything that lists products |
| [swr-image-proc.md](swr-image-proc.md) | Image Processing Engine: the enhancement operation contract (pure, parameterized, deterministic), the operation chain, the registry and the first operations (invert, crop, rotate, flip, levels) | Adding or changing an enhancement operation, or anything that applies a chain |
| [swr-logging.md](swr-logging.md) | Logging: categories, levels, outputs, rotation, recent-entries buffer, what may be logged | Logging from any module; working on the Logs module |
| [swr-monitor.md](swr-monitor.md) | Monitoring: source contract and provenance, sampling service, history, registration point, general information source | Working on or depending on this crate |
| [swr-satellite.md](swr-satellite.md) | Satellite Manager: profile contract and its data files, built-in loading, overrides, selection rules, first use; orbital data, pointing geometry and pass prediction | Working on satellite profiles or their selection |
| [swr-sdr-hal.md](swr-sdr-hal.md) | SDR Hardware Abstraction Layer: layout, build features, driver registry, FFI isolation rules, binding approach, linking policy | Working on the device contract or any SDR driver |
| [swr-device.md](swr-device.md) | Device Manager: device discovery and identity, the device list and its events, driver states, connection management, the acquisition stage and its subscribers, the capability cache and probe | Working on SDR devices, their list or their events |
| [swr-dsp.md](swr-dsp.md) | Signal Processing Engine: format conversion, FFT, spectrum service (tap, quantized frames, resolution reduction), frequency correction, filtering, resampling, DC offset removal, demodulation blocks (gain control, carrier and timing recovery, soft symbols), DVB-S2 receiver, SIMD kernels (NEON, SSE2), IQ recording | Converting samples, DC offset removal, demodulating or adding a DSP block |
| [swr-plugin.md](swr-plugin.md) | Plugin Manager: pipeline definition types, stage contract, stage factories, the plugin contract (13 fields) and the registry of internal plugins; how to add a plugin | Declaring a pipeline, writing a stage or adding a plugin |
| [swr-plugin-himawaricast.md](swr-plugin-himawaricast.md) | HimawariCast plugin: files from the Fazzt datagrams, bzip2 decompression, images and catalog, stages, plugin metadata and pipeline; never tested on a real signal | Working on or depending on this crate |
| [swr-plugin-meteor-lrpt.md](swr-plugin-meteor-lrpt.md) | Meteor-M LRPT plugin: protocol parameter set, demodulator (QPSK/OQPSK, Doppler tracking), link decoder (four phases, Viterbi, Reed-Solomon), quality metrics, packets, MSU-MR images, stage adapters, plugin metadata and pipeline, results on the reference recording | Working on Meteor LRPT reception (tasks 289–291, 302–305) |
| [swr-plugin-goes-hrit.md](swr-plugin-goes-hrit.md) | GOES-R HRIT plugin: protocol parameter set, demodulator stages, soft-symbol units, estimates, frame synchronization stage and frame units, error correction stage, corrected VCDUs and statistics, frames, packets, files, EMWIN products, the plugin metadata and its reception pipeline, images-only reception (the kinds stored and where the others are dropped), discarding incomplete images, validation on the reference recordings | Working on GOES-R HRIT reception (tasks 078–085, 168, 255, 256) |
| [swr-decoder.md](swr-decoder.md) | Decoder Engine: frame synchronization (marker detection, ambiguity, lock state machine), NRZ-M and convolutional encoders, error correction (Viterbi, de-randomization, interleaved Reed-Solomon with dual basis, the concatenated decoder), frames and packets, MPEG transport stream to UDP datagrams, DVB-S2 codes and base-band frames | Synchronizing or decoding frames of any protocol |
| [swr-pipeline.md](swr-pipeline.md) | Pipeline Engine: the pipeline graph model and the definition validator; later stage management and execution | Working on the Pipeline Engine |
| [swr-auth.md](swr-auth.md) | Authentication and Authorization: current state and allowed dependencies (`Not Implemented`) | Working on or depending on this crate |
| [swr-api.md](swr-api.md) | Web API: current state and allowed dependencies (`Not Implemented`) | Working on or depending on this crate |
| [frontend.md](frontend.md) | Frontend: tool chain, scripts, deviations from defaults, source layout, tests | Working on the web interface or its tooling |

Related: list and dependencies of the modules in
[../architecture/modules.md](../architecture/modules.md); requirements in
[../requirements/](../requirements/INDEX.md).

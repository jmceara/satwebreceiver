# Roadmap — phases, batches and versions

Mandatory implementation sequence. The batches (`L001`–`L142`) are work groups; each one becomes one
or more files in `tasks/` when its phase approaches (numbering rule:
[ADR-008](../architecture/decisions/ADR-008-documentation-and-task-governance.md)). The tasks of a
phase are created only after the previous phase has been validated.

Model categories: **E** economy, **I** intermediate, **A** advanced.

## Versions

| Version | Goal | Phases |
|---|---|---|
| 0.1 | Foundation, server and interface | 0, 1, 2 |
| 0.2 | Dashboard and monitoring | 3 (L021–L023) |
| 0.3 | JSON configuration | 3 (L017–L020, L024) |
| 0.4 | SDR management | 4 |
| 0.5 | Spectrum and Waterfall | 5 |
| 0.6 | IQ acquisition | 6 |
| 0.7 | GOES HRIT pipeline | 7, 8 (L065–L070) |
| 0.8 | Decoding and reconstruction | 8 (L071–L076) |
| 0.9 | Image manager | 9 |
| 0.10 | Advanced tools | 10, 11 |
| 1.0 | First complete stable version | 12–15 |

Each version has: implemented features, tests, documentation, release notes, known compatibility
and known limitations. A version is not done because it compiles.

## Phases and batches

### Phase 0 — Foundation and governance · A · high difficulty

Tasks 001–010 in ../../tasks/INDEX.md. Outcome: structure ready to receive
new development sessions. No meteorological functionality.

### Phase 1 — Backend structure · I · medium

L001 Initial Rust project structure · L002 Module organization · L003 Build configuration · L004
Application initialization · L005 Logging system · L006 Centralized error handling · L007 Initial
configuration · L008 Basic automated tests.
**Outcome:** application compiling and starting correctly.

### Phase 2 — Initial web interface · I · medium

L009 Frontend initialization · L010 Design System · L011 Main layout · L012 Menus and navigation ·
L013 Initial Dashboard · L014 REST communication · L015 WebSocket communication · L016 State and
error handling.
**Outcome:** functional web interface, accessible from the browser.

### Phase 3 — Configuration and monitoring · I/A · medium/high

L017 JSON manager · L018 Configuration validation · L019 Atomic persistence · L020 Backup and
restore · L021 System monitoring · L022 CPU and memory information · L023 Storage monitoring · L024
Configuration through the interface.
**Outcome:** system configurable and monitorable through the web interface.

### Phase 4 — SDR Hardware Abstraction Layer · A · high/very high

L025 SDR-HAL architecture · L026 Device contracts · L027 Discovery · L028 Connection management ·
L029 Capability detection · L030 RTL-SDR driver · L031 Airspy driver · L032 Airspy Mini driver ·
L033 PlutoSDR driver · L034 Bias-T management · L035 Hardware tests · L036 Simulated tests.
**Outcome:** SDR management available in the interface.

### Phase 5 — Spectrum and Waterfall · A · high

L037 FFT engine · L038 Spectrum API · L039 Spectrum Analyzer · L040 Waterfall · L041 Peak Hold ·
L042 Average · L043 Markers · L044 Gain adjustment through the interface · L045 Quality indicators.
**Outcome:** real visualization of the SDR signal in real time.

### Phase 6 — IQ acquisition and processing · A · very high

L046 IQ acquisition · L047 Buffers · L048 Queues · L049 Backpressure · L050 Thread management ·
L051 Frequency Correction · L052 Filtering · L053 Resampling · L054 IQ recording · L055 IQ
playback · L056 Processing metrics.
**Outcome:** sample acquisition and processing working in a controlled manner.

### Phase 7 — Pipeline Engine · A · very high

L057 Pipeline architecture · L058 Processing contracts · L059 Stage management · L060 Execution
control · L061 Pipeline states · L062 Error management · L063 Metrics · L064 Management interface.
**Outcome:** protocol-independent pipeline engine.

### Phase 8 — GOES-R HRIT · A · very high

L065 Goestools study · L066 Protocol documentation · L067 Reference data preparation · L068
Demodulation · L069 Synchronization · L070 Error correction · L071 Decoding · L072 Packet
reconstruction · L073 LRIT/HRIT reconstruction · L074 EMWIN processing · L075 Image processing ·
L076 Compatibility tests.
**Outcome:** first functional reception and reconstruction of GOES-R HRIT products.

### Phase 9 — Image Manager · I · medium

L077 Storage Manager · L078 Image index · L079 Image Gallery · L080 Image Viewer · L081 Zoom and
navigation · L082 Filters and organization · L083 Metadata · L084 Display of incomplete images ·
L085 Export.
**Outcome:** functional gallery of meteorological images.

### Phase 10 — Image Enhancement · I/A · medium/high

L086 Basic adjustments · L087 Brightness and contrast · L088 Gamma · L089 Histogram Equalization ·
L090 CLAHE · L091 Sharpen · L092 Noise Reduction · L093 LUT · L094 RGB Composition · L095 False
Color · L096 Processing history.
**Outcome:** image processing and enhancement tools.

### Phase 11 — Antenna Alignment · A · high

L097 Station registration · L098 Antenna registration · L099 Satellite registration · L100 Orbital
data · L101 Azimuth calculation · L102 Elevation calculation · L103 Pointing indicators · L104
Signal monitoring · L105 Alignment assistant.
**Outcome:** pointing and calibration tools available.

### Phase 12 — Security and hardening · A · high

L106 Authentication · L107 Authorization · L108 Session management · L109 REST security · L110
WebSocket security · L111 Rate Limiting · L112 File protection · L113 Dependency audit · L114
Network hardening · L115 Security tests.
**Important:** basic controls do not wait for this phase; they exist since the foundation
([../security/baseline.md](../security/baseline.md)) and are deepened here.

### Phase 13 — Cross-platform and optimization · A · very high

L116 Linux ARM64 · L117 Raspberry Pi 3 · L118 Raspberry Pi 4 · L119 Raspberry Pi 5 · L120 Linux
x86_64 · L121 Windows x86_64 · L122 CPU optimization · L123 Memory optimization · L124 Performance
tests · L125 Compatibility adjustments.
**Outcome:** application validated on the supported platforms.

### Phase 14 — Packaging and distribution · A · high

L126 Linux build · L127 Windows build · L128 ARM64 build · L129 Packaging · L130 Installation ·
L131 Update · L132 Uninstallation · L133 Installation documentation.
**Outcome:** simplified distribution for the end user.

### Phase 15 — Stabilization and release · A · high

L134 Full tests · L135 Regression tests · L136 Long-duration tests · L137 Stress tests · L138
Security audit · L139 Documentation audit · L140 Compatibility review · L141 Final fixes · L142
Release 1.0.
**Outcome:** first stable, documented version.

## Planning rules

- Small batches, preferably executable in a single session; a large batch is subdivided.
- The interface evolves together with the backend: each module appears as soon as it has a
  functional implementation.
- Quality is not sacrificed to reduce context; the savings come from modular documentation, short
  indexes, independent tasks, stable contracts, targeted lookups and automated tests.
- Future features ([../requirements/future.md](../requirements/future.md)) are not implemented
  ahead of time.

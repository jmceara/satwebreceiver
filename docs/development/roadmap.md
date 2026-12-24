# Roadmap — phases, batches and versions

Phases, batches, milestones and versions. Every batch has its own task file in `tasks/`
(task number = batch number + 10; rule in
[ADR-008](../architecture/decisions/ADR-008-documentation-and-task-governance.md)). **Phases** group
the batches by subject and describe what each part of the system is for. **Milestones** set the
execution order so the software becomes usable as early as possible
([ADR-010](../architecture/decisions/ADR-010-milestone-ordered-execution.md)); the ordered tasks,
dependencies, recommended model and status of each milestone are in the milestone indexes linked
from ../../tasks/INDEX.md.

Batches `L001`–`L142` are the original sequence. Batches `L143`–`L165` were added for features that
had no batch of their own; they are listed under "Additional batches" in their phase. Batches
`L166`–`L185` are the post-1.0 epics of Phase 16. Batches `L186`–`L192` were added by decision of the
project owner (friendly configuration without JSON input, SDR device detection screen, pass
prediction and pass scheduling); their tasks are numbered 203–209, outside the "batch + 10" rule
because tasks 196–202 already used those numbers. Batches `L193`–`L197` (tasks 216 and 212–215, weather
bulletin triage; the first is 216 because 211 was already used, [ADR-019](../architecture/decisions/ADR-019-weather-bulletin-triage.md)) were added
by decision of the project owner.
Batches `L198`–`L209` were added by the image management plan revision (task 217, owner decision of
2026-11-14) and are listed under "Additional batches". Batch `L210` (task 229) records a limit found by task 085.
Batches `L212`–`L214` (tasks 232–234, simple reception setup,
[ADR-023](../architecture/decisions/ADR-023-simple-and-advanced-configuration.md)) were added by decision of the
project owner and run first in M2.

Model categories: **E** economy, **I** intermediate, **A** advanced; each task names the Claude model
and effort ([ADR-011](../architecture/decisions/ADR-011-claude-model-recommendation.md)).

## Milestones and versions

| Milestone | Version | Usable result | Main content |
|---|---|---|---|
| M0 | — | Repository ready for independent sessions | Phase 0 |
| M1 | 0.1 | GOES-R HRIT received unattended with the Airspy Mini; products on disk; status on the dashboard | Phase 1; Phase 2 status views; configuration validation; platform profiles; SDR-HAL, Airspy family driver, Bias-T; IQ acquisition, recording, playback; pipeline engine; GOES HRIT decoder |
| M2 | 0.2 | Signal visible and tunable in the browser | Phase 5; SDR control API |
| M3 | 0.3 | Products browsed, searched, viewed, animated and exported from the browser, on desktop and phone; reception quality history | Phase 9; SQLite metadata |
| M4 | 0.4 | Remote, secure operation: configuration, monitoring, logs, backup, administration | Phase 3 remainder; authentication, authorization, sessions, REST security, network hardening, administration |
| M5 | 0.5 | Every priority SDR managed from the interface | RTL-SDR, SoapySDR drivers (PlutoSDR removed 2026-11-22); hardware campaign; SDR Manager; dashboard SDR block |
| M6 | 0.6 | Image enhancement | Phase 10 |
| M7 | 0.7 | Antenna alignment tools | Phase 11 |
| M8 | 0.8 | Security hardening complete | Phase 12 remainder |
| M9 | 0.9 | Validated on every platform with hardware available (Raspberry Pi 5 not tested) | Phase 13 |
| M10 | 0.9 | Packages for end users | Phase 14 |
| M11 | 1.0 | First complete stable version | Phase 15 |
| M12 | after 1.0 | Future features, by owner decision | Phase 16 |

Each version has: implemented features, tests, documentation, release notes, known compatibility
and known limitations. A version is not done because it compiles.

**Milestone-boundary review.** Before a milestone starts, its task files are reviewed against what
the previous milestones actually produced (document names, crate names, contracts), and corrected
where they diverge; corrections are noted in each task's Execution log ("Plan review: …"). M1 is
reviewed in groups (backend, interface, SDR, IQ, pipeline, GOES HRIT) before each group starts. The first group (tasks 011–026 and 155) was reviewed in task 010 and matches tasks 002, 003, 006 and 007. Release process: [release.md](release.md).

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
**Additional batches:** L145 Internationalization infrastructure (English default, Brazilian Portuguese option).
**Outcome:** functional web interface, accessible from the browser.

### Phase 3 — Configuration and monitoring · I/A · medium/high

L017 JSON manager · L018 Configuration validation · L019 Atomic persistence · L020 Backup and
restore · L021 System monitoring · L022 CPU and memory information · L023 Storage monitoring · L024
Configuration through the interface.
**Additional batches:** L143 Platform detection and performance profiles · L144 SQLite metadata store and migrations ·
L146 Logs module · L147 System Monitor screen · L148 Recovery after unexpected shutdown · L186
Structured configuration editors (M1) · L215 PostgreSQL storage backend · L216 MariaDB storage backend ·
L217 Database selection and data transfer (M3; L144 is now the backend-neutral metadata store with SQLite
as the default engine; added 2026-11-15 by decision of the project owner).
**Outcome:** system configurable and monitorable through the web interface.

### Phase 4 — SDR Hardware Abstraction Layer · A · high/very high

L025 SDR-HAL architecture · L026 Device contracts · L027 Discovery · L028 Connection management ·
L029 Capability detection · L030 RTL-SDR driver · L031 Airspy driver · L032 Airspy Mini driver ·
L033 PlutoSDR driver (withdrawn 2026-11-22) · L034 Bias-T management · L035 Hardware tests · L036 Simulated tests.
**Additional batches:** L149 SDR control API · L150 SDR Manager screen · L151 SoapySDR optional driver · L152
Dashboard SDR block · L187 Device discovery and capability API (M1) · L188 SDR device configuration
screen (M1) · L230–L238 Remote receivers: decision, network transport, configuration and unattended
reconnection, rtl_tcp, SpyServer, API and interface, several sources at once, SoapyRemote, SDR++ Server
(optional) (M5, added 2026-11-21).
**Outcome:** SDR management available in the interface.

### Phase 5 — Spectrum and Waterfall · A · high

L037 FFT engine · L038 Spectrum API · L039 Spectrum Analyzer · L040 Waterfall · L041 Peak Hold ·
L042 Average · L043 Markers · L044 Gain adjustment through the interface · L045 Quality indicators.
**Additional batches:** L209 Constellation view.
**Outcome:** real visualization of the SDR signal in real time.

### Phase 6 — IQ acquisition and processing · A · very high

L046 IQ acquisition · L047 Buffers · L048 Queues · L049 Backpressure · L050 Thread management ·
L051 Frequency Correction · L052 Filtering · L053 Resampling · L054 IQ recording · L055 IQ
playback · L056 Processing metrics.
**Additional batches:** L153 DC offset removal · L189 Playback files editor (M1).
**Outcome:** sample acquisition and processing working in a controlled manner.

### Phase 7 — Pipeline Engine · A · very high

L057 Pipeline architecture · L058 Processing contracts · L059 Stage management · L060 Execution
control · L061 Pipeline states · L062 Error management · L063 Metrics · L064 Management interface.
**Additional batches:** L154 Plugin Manager · L155 Satellite Manager and profiles · L156 Dashboard processing
block · L190 Pipeline instance editor (M1) · L212 Pipeline instances applied without restart · L213 Products
directory option · L214 Simple reception setup (M2, ADR-023).
**Outcome:** protocol-independent pipeline engine.

### Phase 8 — GOES-R HRIT · A · very high

L065 Goestools study · L066 Protocol documentation · L067 Reference data preparation · L068
Demodulation · L069 Synchronization · L070 Error correction · L071 Decoding · L072 Packet
reconstruction · L073 LRIT/HRIT reconstruction · L074 EMWIN processing · L075 Image processing ·
L076 Compatibility tests.
**Additional batches:** L157 GOES-16, GOES-18 and GOES-19 satellite profiles · L158 GOES HRIT plugin end-to-end
integration · L159 Message and text product processing · L210 Large image products and the unit bound (task 229,
found by task 085).
**Outcome:** first functional reception and reconstruction of GOES-R HRIT products.

### Phase 9 — Image Manager · I · medium

L077 Storage Manager · L078 Image index · L079 Image Gallery · L080 Image Viewer · L081 Zoom and
navigation · L082 Filters and organization · L083 Metadata · L084 Display of incomplete images ·
L085 Export.
**Additional batches:** L160 Reception History · L161 Retention policies · L162 Image comparison ·
L198 Image management plan revision · L199 Product catalog and channel descriptions · L200 Image
renditions and zoom tiles · L201 Latest images overview · L202 Image animation playback · L204
Lossless storage compaction · L206 Touch interaction and installable web app · L207 Reception
quality history store · L208 Reception quality screen.
**Outcome:** functional gallery of meteorological images, searchable and animated, on desktop and
phone; reception quality over time.

### Phase 10 — Image Enhancement · I/A · medium/high

L086 Basic adjustments · L087 Brightness and contrast · L088 Gamma · L089 Histogram Equalization ·
L090 CLAHE · L091 Sharpen · L092 Noise Reduction · L093 LUT · L094 RGB Composition · L095 False
Color · L096 Processing history.
**Additional batches:** L203 Animation export · L205 Reduced-fidelity archival · L221 Physical values
of image pixels · L222 Geostationary navigation of HRIT images · L223 Map overlays in the native
projection · L224 Blended and layered composites · L225 Colour legend and caption band · L226
Automatic enhanced products · L227 Comparison animations and contact sheets · L228 Colour derived versions · L229 Automatic colour product, easy mode (L221–L229 added
2026-11-18 by the project owner: coloured products like Goestools).
**Outcome:** image processing and enhancement tools; coloured and composite products made
automatically next to the untouched originals.

### Phase 11 — Antenna Alignment · A · high

L097 Station registration · L098 Antenna registration · L099 Satellite registration · L100 Orbital
data · L101 Azimuth calculation · L102 Elevation calculation · L103 Pointing indicators · L104
Signal monitoring · L105 Alignment assistant.
**Additional batches:** L191 Pass prediction for non-geostationary satellites.
**Outcome:** pointing and calibration tools available.

### Phase 12 — Security and hardening · A · high

L106 Authentication · L107 Authorization · L108 Session management · L109 REST security · L110
WebSocket security · L111 Rate Limiting · L112 File protection · L113 Dependency audit · L114
Network hardening · L115 Security tests.
**Additional batches:** L163 Administration screen and first access.
**Important:** basic controls do not wait for this phase; they exist since the foundation
([../security/baseline.md](../security/baseline.md)) and are deepened here.

### Phase 13 — Cross-platform and optimization · A · very high

L116 Linux ARM64 · L117 Raspberry Pi 3 · L118 Raspberry Pi 4 · L119 Raspberry Pi 5 (closed as not done 2026-12-24: no board, not tested) · L120 Linux
x86_64 · L121 Windows x86_64 · L122 CPU optimization · L123 Memory optimization · L124 Performance
tests · L125 Compatibility adjustments.
**Additional batches:** L218 Raspberry Pi 4 live reception sample loss (M2) · L219 GOES HRIT demodulator
CPU parity with Goestools (M3, priority of the project owner; added 2026-11-15) · L220 GOES HRIT remaining
CPU leads (M9, optional; added 2026-11-15).
**Outcome:** application validated on the supported platforms.

### Phase 14 — Packaging and distribution · A · high

L126 Linux build · L127 Windows build · L128 ARM64 build · L129 Packaging · L130 Installation ·
L131 Update · L132 Uninstallation · L133 Installation documentation.
**Additional batches:** L164 Release automation.
**Outcome:** simplified distribution for the end user.

### Phase 15 — Stabilization and release · A · high

L134 Full tests · L135 Regression tests · L136 Long-duration tests · L137 Stress tests · L138
Security audit · L139 Documentation audit · L140 Compatibility review · L141 Final fixes · L142
Release 1.0.
**Additional batches:** L165 User guide consolidation.
**Outcome:** first stable, documented version.

### Phase 16 — Future features (post-1.0) · A · high/very high

L166 GOES GRB · L167 GOES GVAR · L168 HimawariCast · L169 GK-2A LRIT/HRIT · L170 NOAA APT · L171
NOAA HRPT · L172 Meteor LRPT · L173 Other LRIT/HRIT systems · L174 Antenna rotator integration ·
L175 Automatic satellite tracking · L176 Configurable alerts · L177 Georeferencing and cartographic
reprojection · L178 Map overlays · L179 Advanced temporal animations · L180 Temporal comparison · L181
Derived meteorological products · L182 Data export and external tool integration · L183 Public API
for third-party applications · L184 Multi-station management · L185 External plugin loading · L192
Pass scheduler and automatic reception · L193 Weather bulletin classification · L194 Bulletin
retention policy and storage · L195 Geographic reference data for bulletins · L196 Watch areas and
bulletin rules · L197 Bulletin alerts · L239 Temporal comparison subtasks · L240 Data export and hooks
subtasks · L241 Public API subtasks · L242 Relayed satellites on the GOES HRIT broadcast · L243 HimawariCast
subtasks · L244 Weather text database, DCS, decoding of the text classes and text search · L245 USRadioguy false colours, GeoColor and
multi-satellite map · L246 Dashboard trends and test fixes · L247 HimawariCast 1 km band and calibration, and Raspberry Pi validation of the text search · L248 **owner priority batch (2026-12-23, runs before L245 and L247)**: configuration single save, public gallery chips, animations and search, watermark (ADR-043), missing built-in rules, animations on by default (400), test fixes (385), deterministic timing-sensitive tests (402), real-browser verification of the delivered screens (401), update of the `pi-station` (399); order 395, 396, 397, 398, 400, 385, 402, 401, 399, then the performance validation on the four machines (389) and 381 to 384. L249 **dashboard and menu styles (owner, 2026-12-24, after 401 and 389)**: build commit id without `.git` (403) and database backup before a migration (404) run first, then ADR-044 and the style engine (405), the metrics time series (406, absorbs 383), per-user preferences (407), widget engine and catalogue (408, 409), styles D, B, A and C (410, 411, 412, 414, with the signal chain feeds 413), the restructured menu for PC, tablet and phone (415, 416) and the real-browser and Raspberry Pi verification (417). L250 **replace the term plugin by support (owner, 2026-12-24)**: text only (418, after 407 and 413), ADR-045 with the consumer assessment (419), the crate, Rust and contract rename (421) and the frontend rename (422); the compatibility layer (420) was closed as not needed on 2026-12-24 (nothing is in production: direct rename, REST noun `/api/satellite-support`, no data migration); 418, 419, 421 and 422 run alone, one agent at a time, after 407 to 417 and 427. L251 **owner answers of 2026-12-24**: the quality history on the memory-first store (423), SNR and RSSI series (424), the series cap log and the administrator choice of kept series (425), menu labels in Portuguese (426, after 415 and 416; ADR-001 amended), and the update of the pi-station right after the last visual task (427); ADR-026 amended for the two-state switch in the menu. L252 **GOES DCS values (owner, 2026-12-24)**: pseudo-binary messages decoded into raw numbers (428) and the station registry from the NOAA PDT and HADS lists, without contact data (429). L253 **owner answers of 2026-12-24 and the pending of 402**: short retention for the USRG GeoColor and GeoFusion composites on the existing age and space retention (431), the waiting table of ADR-027 measured on the Pi 3 and Pi 4 with full disks before any new limit (432), the dashboard follow-ups of 409 and 410 (433), the GIF palette test of the watermarked animation and short mutation checks (434) and the full-suite repetition under load (435). Task 436 (owner, repeated request): the build number as one persistent per-user counter outside the working tree, seeded past 1000, allocated for archive and cross builds by `scripts/next-build-number.py` (ADR-012 amended). L254 **Simple mode as its own application (owner, 2026-12-24, ADR-046)**: GeoColor by day and night (438), the frame and Settings (439), the first run (440), the alignment with the phone (441), the images (442), the password screen once the owner approves it (443), the phone by HTTPS (444) and the final check (445).
**Outcome:** none before version 1.0. These are epics: each one is scheduled only by decision of the
project owner and is split into session-sized tasks first. They are planned so that contracts are
checked against them, not so that they are built early. Exceptions by decision of the project owner: Meteor LRPT
(L172) was built before 1.0 (completed 2026-11-25), and on 2026-11-25 the other epics stopped depending on
Release 1.0 where the software already offers what they need; their remaining prerequisites (hardware,
reference data, owner choices) are in each task.

## Planning rules

- Small batches, preferably executable in a single session; a large batch is subdivided.
- The interface evolves together with the backend: each module appears as soon as it has a
  functional implementation.
- Quality is not sacrificed to reduce context; the savings come from modular documentation, short
  indexes, independent tasks, stable contracts, targeted lookups and automated tests.
- Future features ([../requirements/future.md](../requirements/future.md)) are not implemented
  ahead of time.

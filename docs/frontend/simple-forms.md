# Simple and Advanced modes

The interface has one mode for all screens: **Simple** (the default) and **Advanced**
([ADR-026](../architecture/decisions/ADR-026-global-interface-mode.md), extending
[ADR-023](../architecture/decisions/ADR-023-simple-and-advanced-configuration.md)). This document holds the
rule every screen task follows, and the classification of what exists. The code is in
`frontend/src/shared/interfaceMode/` ([components](components.md#interface-mode)).

## Rule for every new screen

A screen task decides the mode of what it adds and records it in the mode registry
(`shared/interfaceMode/registry.ts`) in the same change. A module, a Configuration section, a panel or
an option of a simple section without a mode does not compile or fails `registry.test.ts`.

Something is **simple** when a person who wants to receive and look at satellite images needs it, and
it can be done with the controls below. Anything else is **advanced**.

Checklist for a simple screen or option:

- [ ] Each setting is a switch, a drop-down, a group of checkboxes or a short list to pick from.
- [ ] No raw JSON, no code, no identifier typed by hand (names are generated or chosen from a list).
- [ ] No unit conversion asked of the user, and no field whose purpose needs radio or software knowledge
      (sample rates, gains per stage, decimation, FFT sizes, queue sizes, tile sizes, compression levels).
- [ ] Each field has one sentence of help in the user's language, in both catalogs.
- [ ] Nothing is hidden that the user needs to know: a `Not Implemented`, `Unsupported`, `Warning` or
      `Error` state is shown in both modes ([standard states](navigation.md#standard-states)).
- [ ] A panel inside a simple screen has its mode in `PANEL_MODES` and is wrapped in `AdvancedOnly`, with
      a `hint` that says where it is when the user may look for it.
- [ ] An advanced option of a simple Configuration section is kept and saved unchanged; the section
      says how many options the Advanced mode adds.

Every advanced screen keeps its route: its address opens it in the Simple mode under the *Advanced
screen* banner. Never redirect it, and never remove it from the routes.

## Classification

### Modules

| Mode | Modules |
|---|---|
| Simple | Dashboard, Antenna Alignment, Latest Images, Image Gallery, Image Viewer, Image Comparison, Image Animation, Product Catalog, Enhanced Product Rules (each rule switched on or off; its editor and other actions are advanced, task 340), Configuration, Alerts (read and acknowledge, task 316), Administration |
| Advanced | SDR Manager, Spectrum Analyzer, Waterfall, Reception History, Reception Quality, Satellite Manager, Plugin Manager, Pipeline Manager, Image Enhancement, System Monitor, Logs |

Antenna Alignment is simple, with every page of the module (Station, Signal with its field mode, gain, AGC and
Bias-T, and the tabs not delivered yet), by order of the owner (task 263): registering the station and pointing
the dish are essential, and the alignment tools exist for users without radio knowledge. It is therefore the
only simple module of the *Reception* group; its links to the SDR Manager and Reception Quality open them under
the *Advanced screen* banner, and the Configuration section *Antenna* stays advanced.

Reception History is advanced: the Dashboard and the simple *Reception* setup show whether the station
receives, and the history is a record of runs and their statistics. Administration is simple (task 173): securing the station by
creating its first administrator, and managing its users, is not an advanced task; only administrators see it
in the menu.

### Configuration sections

The Simple mode lists a section when it has a simple option or a simple panel (and the *Reception* setup); the
Advanced mode lists every section, in the same order (owner correction 2026-12-24,
[ADR-026](../architecture/decisions/ADR-026-global-interface-mode.md), revising task 269). The rule is derived:
`SECTION_MODES` comes from `FIELD_MODES`, `PANEL_SECTIONS` and `PANEL_MODES`, so a new panel inside a section is
added to `PANEL_SECTIONS`. Today the Simple mode does not list *Processing*, *Database*, *Monitoring* and *Satellite
support*; *General* stays for the mode switch. Inside a listed section, the Simple mode shows the essential options
and says how many more the Advanced mode has.

The address of a section the Simple mode does not list (`/configuration?section=database`) opens it under the
*Advanced screen* banner with all its options and panels, and it is listed while it is open; the same happens when the
mode changes to Simple with such a section open, so a problem reported by the server stays on screen.

The Simple mode opens the Configuration page on its first section, General.

### Options and panels of the sections

| Section | Simple | Advanced |
|---|---|---|
| General | the *Advanced mode* switch | `dataDir`, `logLevel`, `resumeAfterUnexpectedShutdown`, `crashLoopLimit`, `crashLoopWindowMinutes` (task 158) |
| Network (task 269) | `listenAddress`, `port`, `allowedHosts`, `trustedProxies` (a station behind a reverse proxy needs its host names and trusted proxies, [network security](../security/network-security.md#reverse-proxy)) | `https`, `certificateFile`, `privateKeyFile`, `httpRedirectPort` |
| Interface | `language` | — |
| Security (task 269) | `sessionIdleMinutes`, `sessionLifetimeDays` | — |
| Reception | the simple setup of task 234 (a section of its own, not a schema section) | — |
| SDR (task 269) | `remoteSources` (task 283, Simple since task 287; since task 328 it, `devices` and `playbackFiles` have no editor in the section: one sentence with a link to Receivers stands in the place of the first of them the mode shows, in both modes, and the section's Save keeps them as stored) | `scanIntervalSeconds`, `simulatedDevicesEnabled`, `maxConnectedDevices`; `devices` and `playbackFiles` (kept as stored, edited in Receivers) |
| Satellites (task 269) | `selection` | `frequencyOverrides` |
| Antenna (task 269) | `station` | `antenna`, `pointing`, `orbitalData` |
| Pipelines (task 269) | not listed since the owner correction of 2026-12-24 (`UNLISTED_SECTIONS`): the simple *Reception* setup declares the receptions, the Pipeline Manager edits them | `instances` (kept in the registry, which describes the schema) |
| Processing (task 269) | — | `profileOverrides` |
| Database (task 269) | — (SQLite is the only implemented backend) | every option |
| Monitoring (task 269) | — | `qualityHistory`; `metricsHistory` (task 406: the *Metrics history* panel, `PANEL_MODES.metricsHistory`: switch, minutes between two writes to the disk, days kept, the calculated write rate, what a crash loses and, task 425, the choice of the measurements) |
| Alerts (task 311) | not listed since the owner correction of 2026-12-24 (`UNLISTED_SECTIONS`): the rules, noise and channels are edited in Alerts | `rules`, `noise`, `channels` (kept in the registry) |
| Satellite support (task 269; the schema section `plugins`, named *Satellite support* since 2026-12-24: the built-in modules are not plugins) | — | `goesHritStoreLritFiles` |
| Storage | `productsDir`, `minFreeMib`, `keepOnlyImages` (the *Keep only images* switch, task 255); the *Cleaning up stored files* panel (`retentionSimple`, task 257: four ready choices, each a switch, an ordinary policy confirmed through its preview) | `retentionIntervalMinutes`; where the retention policy editor was (`retention`, task 171, with the lists and the schedule of task 257), a link to the *Retention Policies* screen, an advanced module since task 339; the list of kinds to store, `keepOriginalImageFiles`, `keepEmwinText`, `keepEmwinGraphics`, `keepTextMessages`, `keepDcsFiles`, `keepOtherFiles` (one group of checkboxes, `KeptKindsField`, locked while *Keep only images* is on; task 255) |
| Images | `enhancedProducts` (the *Colour images like Goestools* master switch, task 249); the *Enhanced products* panel (state, counters, back-fill progress, and since task 340 a link to the *Enhanced Product Rules* screen, where each rule is switched on or off in both modes and edited, previewed, back-filled and reset in the Advanced mode); `discardIncomplete` (the *Keep only complete images* switch, task 256); the *Missing built-in rules* notice (owner correction 2026-12-24, `MissingBuiltInRules`: how many built-in automatic rules this station lacks, from `GET /api/v1/images/enhanced-products` `missingBuiltIn`, and the *Add missing built-in rules* action of task 398 with its confirmation, in both modes; nothing is shown when none is missing); the *Public gallery* panel (`publicGallery`, task 274: on or off, the page address, the title, the days shown, the approximate location and the products published, in both modes) | `thumbnailSize`, `previewMaxSide`, `tileSize`, `jpegQuality`, `tilesKeepDays`, `animationMaxFrames`, `animationFfmpegPath` (the *ffmpeg program* of the MP4 export, task 222), `animationMaxExportMib`, `enhancementRules` (edited by the *Enhanced Product Rules* screen since task 340), `minimumCompletePercent` (*Least share of segments received*, task 256). The switches of task 252 (`colourFalseColour`, `colourInfrared`, `colourRegion*`, `colourWaitMinutes`) are compatibility aliases since task 249: the form keeps them and shows them in no mode |

**Pipeline instance settings (task 330).** The Settings section of an instance in the Pipeline Manager takes the mode of each
reception field from `PIPELINE_SETTING_MODES` of the registry: the group *Reception* (plugin, pipeline, receiver, satellite, start
and the pass margins) is simple, *Record the IQ of each pass* is advanced. The stage parameters are advanced except those
`PIPELINE_PRODUCT_PARAMETERS` lists (`fill_missing`, *Fill missing lines*, simple), which are drawn in the group *Products*. The
Pipeline Manager itself stays an Advanced module.

**Receiver settings (task 327).** The Settings section of a receiver in the SDR Manager (Receivers) takes the
mode of each field from `RECEIVER_SETTING_MODES` of the registry: starting, reconnecting, *Apply these settings*,
the frequency, the gain mode, the overall and preset gains, the AGC, the Bias-T and the connection of a remote
source are simple; the sample rate, the bandwidth, the stream format, the per-stage gains, the reconnection
intervals and the settings particular to a model are advanced. The SDR Manager itself stays an Advanced module. The Settings of a raw IQ file (task 328) are advanced as the
`playbackFiles` option was: its fields use the `sdr.receiver.file.*` keys with the mode set on the field.

**Panels of the viewer (task 246).** The *Map layers* card of the Image Viewer (`mapLayers`: the switches for the borders and coastlines, the states and provinces and the graticule) is a **Simple** panel: it is off by default and is the only way to see the map over a colour image. The step of the graticule (`mapGridStep`, 5, 10, 15 or 30 degrees) is **Advanced** and a hint says so in Simple mode.

**Processing history (task 106).** The *Processing history* card of the Image Viewer (`processingHistory`: the chain of each version with its operation versions, the re-application of a chain to another image and the deletion of derived versions) is an **Advanced** panel; the enhancement screen, which is Advanced, always shows it.

The switch of task 256 is in the Images section, where the other options about what is made of an image are, and not in Storage
beside *Keep only images*: its option is `images.discardIncomplete` and the section form is generated from the option's section. The
simple form of task 257 is the *Cleaning up stored files* panel of Storage (`PANEL_MODES.retentionSimple`): *Delete files that are not images*, *Delete incomplete images*, *Delete received images older than N days or weeks* and *Keep at most N GiB*, each switch an ordinary retention policy under a fixed identifier (`simple-*`), visible in the Advanced editor, saved disabled and enabled only after the preview (*This would delete N files (X)*, then *Delete now* or *Keep deleting automatically*). Only whole numbers are typed; the age unit is a drop-down of days and weeks.

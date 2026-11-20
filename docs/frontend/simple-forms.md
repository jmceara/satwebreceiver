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
| Simple | Dashboard, Antenna Alignment, Latest Images, Image Gallery, Image Viewer, Image Comparison, Image Animation, Product Catalog, Configuration, Administration |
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

| Mode | Sections |
|---|---|
| Simple | General (the *Advanced mode* switch; its options are advanced), Interface (language), Reception (the simple setup of task 234), Storage, Images |
| Advanced | Network, Security, SDR, Satellites, Antenna, Pipelines, Processing, Database, Monitoring, Plugins |

The Simple mode opens the Configuration page on its first section, General.

### Options and panels of the simple sections

| Section | Simple | Advanced |
|---|---|---|
| General | the *Advanced mode* switch | `dataDir`, `logLevel` |
| Interface | `language` | — |
| Storage | `productsDir`, `minFreeMib`, `keepOnlyImages` (the *Keep only images* switch, task 255); the *Cleaning up stored files* panel (`retentionSimple`, task 257: four ready choices, each a switch, an ordinary policy confirmed through its preview) | `retentionIntervalMinutes`; the retention policy editor (`retention`, task 171, with the lists and the schedule of task 257); the list of kinds to store, `keepOriginalImageFiles`, `keepEmwinText`, `keepEmwinGraphics`, `keepTextMessages`, `keepDcsFiles`, `keepOtherFiles` (one group of checkboxes, `KeptKindsField`, locked while *Keep only images* is on; task 255) |
| Images | `enhancedProducts` (the *Colour images like Goestools* master switch, task 249); the *Enhanced products* panel (state, counters, each rule switched on or off; its editor, preview, back-fill and reset in the Advanced mode); `discardIncomplete` (the *Keep only complete images* switch, task 256) | `thumbnailSize`, `previewMaxSide`, `tileSize`, `jpegQuality`, `tilesKeepDays`, `animationMaxFrames`, `animationFfmpegPath` (the *ffmpeg program* of the MP4 export, task 222), `animationMaxExportMib`, `enhancementRules` (edited by the panel), `minimumCompletePercent` (*Least share of segments received*, task 256). The switches of task 252 (`colourFalseColour`, `colourInfrared`, `colourRegion*`, `colourWaitMinutes`) are compatibility aliases since task 249: the form keeps them and shows them in no mode |

**Panels of the viewer (task 246).** The *Map layers* card of the Image Viewer (`mapLayers`: the switches for the borders and coastlines, the states and provinces and the graticule) is a **Simple** panel: it is off by default and is the only way to see the map over a colour image. The step of the graticule (`mapGridStep`, 5, 10, 15 or 30 degrees) is **Advanced** and a hint says so in Simple mode.

**Processing history (task 106).** The *Processing history* card of the Image Viewer (`processingHistory`: the chain of each version with its operation versions, the re-application of a chain to another image and the deletion of derived versions) is an **Advanced** panel; the enhancement screen, which is Advanced, always shows it.

The switch of task 256 is in the Images section, where the other options about what is made of an image are, and not in Storage
beside *Keep only images*: its option is `images.discardIncomplete` and the section form is generated from the option's section. The
simple form of task 257 is the *Cleaning up stored files* panel of Storage (`PANEL_MODES.retentionSimple`): *Delete files that are not images*, *Delete incomplete images*, *Delete received images older than N days or weeks* and *Keep at most N GiB*, each switch an ordinary retention policy under a fixed identifier (`simple-*`), visible in the Advanced editor, saved disabled and enabled only after the preview (*This would delete N files (X)*, then *Delete now* or *Keep deleting automatically*). Only whole numbers are typed; the age unit is a drop-down of days and weeks.

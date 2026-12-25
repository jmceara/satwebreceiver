# Dashboard styles and menu variants

What each dashboard style and each menu variant contains, and how they behave on a computer, a tablet and a phone. The
decisions, the data model and the API are in
[ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md); the visual reference is in
mockups/ (invented data).

**State: specified; the preferences (task 407), the metrics history (task 406), the widget engine with edit mode (task 408), the base widgets of the catalogue (task 409) and the default style D, *Widgets and story* (task 410), style B, *Clean analytics* (task 411) and the menus (tasks 415, 416 and 426) are implemented; the styles A and C are not.** The dashboard is drawn by the engine, with the blocks of before as its first widgets. Each task updates this page when it delivers.

| Part | State | Task |
|---|---|---|
| Per-user preferences: store (`user_ui_preferences`), `GET`/`PUT /api/v1/preferences/ui` with revisions, the five administrator defaults (*Configuration → Interface*), the person's own choices (*Configuration → General → My interface*), the browser copy `swr.uiPreferences`, the first paint of the theme, the service and the hook `useUiPreferences` | Delivered; the choices are stored and applied for the theme only | 407 |
| Widget engine: registry of the widget types, grids of the three device classes, edit mode with drag, resize, keyboard, touch, picker, presets, undo, reset and saving per user ([below](#widget-engine-and-edit-mode-task-408)) | Delivered; the styles draw the blocks of the dashboard of before as `metric-table` and `computer-health`, every other type is `Not Implemented` | 408 |
| Base widgets of the catalogue on real data: `number-card` with sparkline, `time-series` with the chart controls, `gauge`, `all-metrics`, `image-strip`, `event-log`, `health-summary` (estimate), `spectrum` (read-only), and the series choosers of the options panel ([below](#base-widgets-task-409)) | Delivered | 409 |
| Style D, *Widgets and story* (default): header chrome (station name, state of the pipelines, page range, *Edit*), the default layouts of the three presets, `station-story`, `reception-timeline` and `notices`, the page range that every chart follows, and widgets that save their own options ([below](#style-d-widgets-and-story-task-410)) | Delivered | 410 |
| Menu variants on the three device classes, command palette, pins, recent pages, menu labels in both languages ([below](#menu-variants)) | Delivered | 415, 416, 426 |
| Style B, *Clean analytics*: four pages as tabs, the health header, *Compare* and *Live* for the page, the packet loss, the reception path and the lists of facts ([below](#style-b-clean-analytics-task-411)) | Delivered | 411 |
| Style C, *Signal chain*: the ribbon of the stages and its detail, the log of what left, the constellation, the dials and one history with its measurement chosen above it ([below](#style-c-signal-chain-task-414)) | Delivered | 414 |

The theme is applied now: `light`, `dark`, or `system` (the colour scheme of the device), from the person's choice, else the station default, else `light`.

Not to be confused with the *layout style* of the collection screens (`swr.layoutStyle`, [layout-styles.md](layout-styles.md)),
which is another preference, kept in each browser.

## Styles

| Style | Identifier | For | Pages | Own look | Density | Task |
|---|---|---|---|---|---|---|
| D — Widgets and story (default) | `widgets-story` | Anyone: what is happening now, what arrived, is the station well | `main` | Station name, range and *Edit dashboard* in the header; a large story card with the latest image | `comfortable` | 410 |
| B — Clean analytics | `clean-analytics` | Who wants few cards for each subject | `overview`, `sdr`, `processing`, `system` as tabs | Health header with the score and its reasons; calm spacing | `comfortable` | 411 |
| A — Mission control | `mission-control` | Who watches everything at once | `main` | Status strip on top, dense cards, zoom shared by every chart, an overview line; drawn first for the dark theme, complete in the light one | `compact` | 412 |
| C — Signal chain | `signal-chain` | Who wants to know where the signal is lost | `main` | The ribbon of the stages; a sentence that says the largest loss | `comfortable` | 414 |

Choosing a style does not change the theme. The theme (`light`, `dark`, `system`), the density and the menu variant are separate choices. The chooser is in the
dashboard header and in *Configuration → General*; the station defaults are in *Configuration → Interface*.

## Widget catalogue

*Today* says whether the data exist in the station now. *Series* means the history of task 406, delivered: the 96 series of a real station are listed in [swr-monitor](../modules/swr-monitor.md#metrics-history-task-406) (about 67 other measurements are not kept, so a widget needs one of the kept names). A type is not registered, or is registered with the state
`Not Implemented`; it never shows sample values. Sizes are columns × rows on the PC grid of 12.

| Type | Shows | Options | Default (minimum) | Mode | Data | Today | Task |
|---|---|---|---|---|---|---|---|
| `station-story` | Newest image as the picture (with `images.view`), state of the reception in a heading, satellite, last image, images of this run, SNR (estimate), running time, *View image* and *Open gallery* | — | 8×7 (4×5) | Simple | `products.indexed`, `pipelines.state`, `system.status`, snapshot | Yes (410) | 410 |
| `number-card` | One value with unit, sparkline and delta | `series` | 3×3 (2×2) | Simple | Snapshot; series | Yes | 409 |
| `time-series` | Large chart with the [controls](#chart-controls) | `chart` (a set below), `kind`, `hiddenSeries`, `series` for `custom` | 8×6 (4×4) | Simple | Series | Yes | 409 |
| `reception-timeline` | The last 24 hours (UTC), one button per hour with the images counted; choosing an hour zooms the charts of the page to it; totals and text summary | — | 8×7 (4×3) | Simple | Series of `pipeline.images_received` (`monitor.view`) | Yes (410) | 410 |
| `gauge` | One dial with its thresholds | `series` | 3×4 (2×3) | Simple | Snapshot; series | Yes | 409 |
| `computer-health` | Dials of processor, memory, temperature and storage | — | 4×6 (3×4) | Simple | Snapshot | Yes | 409 |
| `health-summary` | State of each part and the [score](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md#7-health-score), marked *estimate* | — | 12×5 (4×4) | Simple | Series, thresholds | Yes, an estimate | 409 |
| `pipeline-steps` | Receiver, demodulator, frame sync, Reed-Solomon, packets, files and images in a row, each with its state and one figure | — | 12×3 (6×3) | Advanced | `pipelines.state`, `sdr.status`, well-known counters | Yes (412) | 412 |
| `status-strip` | Station with its running time, satellite with the frequency, carrier lock with the MER, reception with the last image, alerts | — | 12×2 (6×2) | Simple | `system.status`, `pipelines.state`, `products.indexed`, `alerts.events` | Yes (412) | 412 |
| `key-figures` | A strip of figures, each with its change against an hour before and a line of the range | `series` (up to 10) | 12×2 (6×2) | Simple | Snapshot; series | Yes (412) | 412 |
| `metric-table` | One group of values as a table | `group`: `general`, `resources`, `receiver`, `processing`, `losses`, `disk`, `path` (from the samples to the stored images) | 6×6 (3×4) | Simple | Snapshot, `sdr.status` | Yes | 409 |
| `all-metrics` | Every measurement: search, sort, trend, minimum and maximum, *Pin* as a card | — | 12×8 (6×5) | Advanced | Snapshot; series | Yes | 409 |
| `image-strip` | A row of the latest images, each opens the viewer | — | 12×5 (4×4) | Simple | Image index | Yes | 409 |
| `notices` | Active alerts with a link to where each is handled and a button to acknowledge it | — | 4×7 (3×3) | Simple | Alerts | Yes (410) | 410 |
| `event-log` | Alerts, receptions and images in order of time, filter by level | `level` | 6×6 (3×4) | Simple | Alerts, receptions | Yes | 409 |
| `quick-actions` | Links to the gallery, the receivers, the pipelines and the antenna, each with its real state in words; the person's own pins are in the menu | — | 4×6 (2×2) | Simple | Products, `sdr.devices`, `pipelines.state` | Yes, fixed links (410) | 410, 415 |
| `spectrum` | Trace, trace and waterfall, peak hold of a receiver that is open | `view` | 8×8 (4×6) | Advanced | `spectrum.frames` | Yes, read-only: it never opens or tunes a receiver | 409 (presentation 414) |
| `constellation` | Points; eye diagram | `view` | 4×8 (3×5) | Advanced | `pipelines.constellation` | Points for GOES HRIT and Meteor LRPT (413), read only while they are on the screen; HimawariCast has no feed yet; the eye diagram is `Unsupported` (no channel, 413) | 414 |
| `signal-chain` | Ribbon of the stages: passed, lost, dropped on purpose, with the detail of the chosen stage | — | 12×12 (6×8) | Simple | `pipelines.chain`; snapshot; series; `sdr.status` | Yes (414) | 414 |
| `stage-detail` | The detail of one stage alone: text, facts and two charts | — | 12×5 (4×4) | Advanced | As `signal-chain` | Yes (414) | 414 |
| `signal-gauges` | SNR, MER and carrier offset on dials with fixed scales, each with its line and range | — | 4×8 (3×5) | Simple | Snapshot; series | Yes (414) | 414 |
| `loss-log` | *What left the chain, and why*; All, Lost, On purpose; a row opens its stage | `filter` | 6×6 (4×4) | Simple | `pipelines.chain`; snapshot | Yes (414); what the settings leave out is read from the measurements ([below](#style-c-signal-chain-task-414)) | 414 |

Permissions: `images.view` for `image-strip` and `station-story` (without it the story has no image); `alerts.view` for `notices`; `spectrum.view` for `spectrum`; `pipelines.view` for `constellation`,
`signal-chain`, `stage-detail`, `loss-log` and `pipeline-steps`; `monitor.view` for the others that show measurements. `status-strip` and `event-log` leave out the parts that the user may not see.

**Chart sets** (`chart`): `signal` (`pipeline.snr_db` and `pipeline.mer_db`), `packets` (received and lost), `images`, `host` (processor, memory), `temperature`, `storage`, `level` (`pipeline.signal_level_dbfs`),
`carrier` (`pipeline.carrier_offset_hz`), `channel-errors`, `corrections` (Reed-Solomon octets), `frames`, `reassembly` (frames not reassembled), `ratio` (processing ratio), and `custom` with up to 8 chosen series of at most two units.
*SNR (estimated)* is measured every 10 s in the spectrum of the running reception (task 424, [app.md](../modules/app.md#signal-to-noise-ratio)). The *RSSI* line of the mockups is not drawn: no receiver gives one, and no line is made up. A counter is drawn per minute at every range, so the numbers keep their meaning when the range changes.

### The blocks of the dashboard of today

| Block | Becomes |
|---|---|
| General information | `metric-table` `general`; state also in `station-story` and `status-strip` |
| System resources | `computer-health`; *Space used by* in `metric-table` `disk` |
| SDR, with its selector and the band SNR | `metric-table` `receiver` |
| Processing, with its instance selector | `metric-table` `processing` |
| Recovery notice | Not a widget: above the grid in every style, cannot be hidden |

### Chart controls

- Range: 15 min, 1 h, 6 h (default), 24 h, 7 d. A style with the range chrome (`widgets-story`, task 410) has one control in its toolbar that stores `settings.range`; the charts, number cards, gauges and tables follow it. Each chart also keeps its own range buttons: a choice made there holds until the range of the page changes. The other styles have no page control yet and their charts start from `settings.range` or 6 h.
- Type: line, area, bars, table of the values (saved in the options of the widget through the page actions, so it follows the person). Series switched on and off in the legend (saved as `hiddenSeries`).
- Zoom by dragging on the plot with a mouse, by the *Zoom* panel (buttons and a two-handle brush made of two sliders, which work by touch and keyboard) and with `+` and `−` on the focused plot; *Reset zoom*. Two fingers on the plot (task 433, `shared/charts/usePlotPinch.ts`) zoom and move the same window, inside the same limits; one finger scrolls the page. The zoom is applied to the loaded points: it does not ask the station for a finer step. In `mission-control` the zoom is shared by all charts by default (`syncZoom`).
- *Compare* draws the previous period dashed. *Pause* and *Resume* for the page.
- A gap is a gap. Times are UTC.

## Default layouts

PC grid, in reading order, `type(option) columns×rows`. The tablet and phone grids are
[derived](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md#2-layout-model). The tasks may adjust a height to its content, not the content.

**`widgets-story`**

| Preset | Widgets |
|---|---|
| `owner` | The rows of the mockup: `station-story` 8×7, `computer-health` 4×7; `number-card` 3×3 of SNR, images received, processing ratio, packets lost; `reception-timeline` 8×7, `notices` 4×7; `time-series(signal)` 8×6, `quick-actions` 4×6; `image-strip` 12×5; `time-series(packets)` 6×6, `event-log` 6×6; `all-metrics` 12×2 (closed) |
| `operator` | `number-card` 3×3 of SNR, MER, channel error rate, carrier offset; `time-series(signal)` 8×8, `event-log` 4×8; `time-series(packets)` 6×6, `time-series(level)` 6×6; `reception-timeline` 8×7, `notices` 4×7; `number-card` 3×3 of processing rate, decoding errors, Reed-Solomon octets, frames decoded; `metric-table(receiver)` 6×6, `computer-health` 6×6; `all-metrics` 12×2 |
| `minimal` | `station-story` 8×7, `notices` 4×7; `reception-timeline` 12×6 |

**`clean-analytics`** (`owner` and `operator`; the health of the station is a header above the tabs, not a widget; every page ends with `all-metrics` 12×2, closed)

| Page | Widgets |
|---|---|
| `overview` | `number-card` 2×3 of SNR, packet loss, images received, processing ratio, processor, temperature; `time-series(packets)` 8×6, `metric-table(path)` 4×6; `time-series(signal)` 6×6, `time-series(images)` 6×6; `time-series(host)` 12×6 |
| `sdr` | `number-card` 3×3 of SNR, signal level, sample loss, processing ratio; `time-series(level)` 8×6, `metric-table(receiver)` 4×6; `time-series(ratio)` 6×6, `time-series(carrier)` 6×6 |
| `processing` | `number-card` 3×3 of packet loss, frames decoded, files reconstructed, images received; `time-series(packets)` 8×6, `metric-table(losses)` 4×6; `time-series(signal)`, `(channel-errors)`, `(corrections)`, `(reassembly)` 6×6 each; `metric-table(processing)` 4×6, `time-series(images)` 8×6 |
| `system` | `number-card` 3×3 of processor, memory, temperature, storage; `time-series(host)` 8×6, `metric-table(general)` 4×6; `metric-table(disk)` 5×6, `time-series(temperature)` 7×6; `time-series(storage)` 12×6 |

`minimal` replaces the overview by four cards (SNR, packet loss, images, temperature), the packets chart and the path, and keeps the other pages.

**`mission-control`**

| Preset | Widgets |
|---|---|
| `owner` | The rows of the mockup: `status-strip` 12×2, `key-figures` 12×2 (SNR, MER, signal level, packet loss, images received, processor, memory, temperature); `pipeline-steps` 12×3; `time-series(signal)` 8×6, `event-log` 4×6; `time-series(packets)`, `(images)`, `(host)`, `(frames)` 6×6 each; `all-metrics` 12×2 (closed) |
| `operator` | The same with the figures of the signal (channel error rate, carrier offset, synchronization losses, frames decoded) and the charts `(channel-errors)` and `(carrier)` in place of `(images)` and `(host)` |
| `minimal` | `status-strip`, `key-figures` with four figures, `time-series(signal)` 8×6, `event-log` 4×6 |

A layout never has a widget lower than two rows: the station refuses it ([ui-preferences.schema.json](schemas/ui-preferences.schema.json)).

**`signal-chain`**

| Preset | Widgets |
|---|---|
| `owner` | The rows of the mockup: `signal-chain` 12×12; `key-figures` 12×2 (SNR, packet loss, images received, processor, temperature, storage used); `spectrum` 8×7, `constellation` 4×7; `time-series(signal)` 8×8, `signal-gauges` 4×8; `loss-log` 6×8, `computer-health` 6×8; `image-strip` 12×6; `all-metrics` 12×2 (closed) |
| `operator` | The same with the figures of the signal, `event-log` in place of `computer-health`, and no `image-strip` |
| `minimal` | `signal-chain`, `key-figures` with three figures, `loss-log` 12×7 |

The dashboard belongs to the Advanced mode ([ADR-046](../architecture/decisions/ADR-046-simple-mode-as-its-own-application.md)):
no widget is left out for the mode.

## Widget engine and edit mode (task 408)

The dashboard is drawn by `frontend/src/shared/widgets/`; a style is data (`DashboardStyleDefinition`: pages, presets, default density) and a widget type is a
`WidgetDefinition` in a registry (`modules/dashboard/catalogue.ts` lists the twenty-two types of the catalogue above with their sizes, options, permission and mode).
`modules/dashboard/styles.ts` holds the four style definitions and `DashboardPage` hosts the engine, under the recovery notice, which is not a widget and cannot be hidden.

| Part | Where | What it does |
|---|---|---|
| Device class | `deviceClass.ts` | One function: phone below 768 px (or a coarse pointer under 500 px high), tablet 768 to 1099 px, computer from 1100 px; the hook follows resize and rotation |
| Grid | `grid.ts` | Pure: move, resize, add, remove, reading-order move, packing, vertical compaction (a moved widget pushes the ones below it down, then every widget moves up to the first free row), the tablet and phone grids derived from the computer grid |
| Layout | `layout.ts` | Pure: reads a stored page and repairs it (unknown types kept, ids checked, grids normalised, no overlap), resolves the page to draw (the stored one, or the default of the preset, with the options of each instance migrated), the edit operations, and what is stored (only the pages that differ from the default of the preset) |
| Registry | `registry.ts` | Typed registry, sizes of each class from the computer size, the visibility of an instance (`ok`, `notImplemented`, `unsupported`, or kept but not drawn: `unknown`, `forbidden`, `advanced`), option validation and migration |
| Session | `session.ts` | The working copy, 50 steps of undo and redo, the dirty state |
| Engine | `DashboardEngine.tsx` | The grid, the page tabs of a style with several pages, edit mode, saving through `useDashboardStore` (the preference service of task 407) |
| Widget box | `WidgetFrame.tsx`, `WidgetBody.tsx` | The title, the handle, the buttons and the resize corner; the lazy code of the widget, its own error boundary and the standard states |
| Picker, options | `Picker.tsx`, `OptionsDialog.tsx` | Hidden widgets first, the presets, the catalogue by category with a search; the options panel built from the option schema |

**Edit mode** (button *Edit dashboard*): each widget gets a handle, buttons *Move earlier*, *Move later*, *Options*, *Hide on this screen size* and *Remove*, and a resize corner; the content is inert. The
toolbar has *Add widget*, *Undo*, *Redo*, *Reset layout*, *Follow the computer layout* (tablet and phone, when the class has its own grid), *Cancel* and *Done*.

- **Pointer and touch.** Dragging the handle moves, dragging the corner resizes, in whole cells, with the result shown while dragging (the others are pushed, never overlapped). The handle and the corner have
  `touch-action: none` and are 44 px on a touch screen; the page scrolls by itself near the top and bottom edge during a drag.
- **Keyboard.** On the handle an arrow key moves by one cell, on the corner it resizes by one cell; *Enter* confirms, *Escape* cancels, leaving the control keeps the change (undo is there). Every change is announced in a polite live region
  (*column and row*, *columns wide and rows high*, *position n of m*, added, hidden, removed, saved) and the handle describes the keys. The buttons *Move earlier* and *Move later* do the same without dragging.
- **Phone.** One column: the order and the height change, a widget can be hidden and added; the width is fixed (a note says so).
- **Minimum size** is the `minW` and `minH` of the widget on that class; the height is 2 to 12 rows.
- **Hide and Remove.** *Hide* takes the place away on the current class only; the picker lists it first (*Hidden*) with *Show*. *Remove* deletes the instance on every class. A widget the person may not see, or whose type this version does not know, is kept in the layout and not drawn; the picker lists an unknown one as *Not available in this version* with *Delete*.
- **Presets** are the *Presets* tab of the picker: *Apply* asks first, replaces every page of the style and can be undone; *Reset layout* returns to the default of the preset in use (the one the person applied, else the station default).
- **Saving.** *Done* stores `dashboards.<style>` of the preferences with the `If-Match` revision rule of task 407 and sends it at once; *Cancel* with changes asks first (*Discard the changes?*); leaving the page by a link or closing the tab with unsaved changes asks too. The status is shown after saving: *Saving…*, *Saved*,
  *Kept in this browser only* (nobody signed in), *Not sent yet* (offline, tried again) or *The station did not accept the layout*. Two devices that changed the same style are joined by the service of task 407; on the second refusal the dashboard shows *Changed on another device* with *Keep mine* and *Use the other*.
- **Options.** The panel has one control for each field of the schema: a choice (select), a flag (switch), a number, a measurement (a select of the real series list of the station, grouped by the first part of the name, that keeps a saved name the station no longer lists and says so) or a list of up to *max* measurements (a checklist with a search and a counter). While the series list is not available (loading, no store, history switched off) the old text field stays, checked against the name pattern. The values are validated again when the layout is read.
- **Groups of `metric-table`.** `resources`, `losses` and `disk` are read from the live snapshot (a table of the measurements of the group that the station provides, with the threshold state written; `disk` takes every
  `storage.*` measurement and `database.size`), so every group is available. A type that is not available yet shows the standard state if it is drawn; the picker lists it as *Not Implemented* and does not add it.
- **Budget (task 409).** With the base widgets: entry 651.5 kB compressed (no growth), engine 8.2 kB, base widgets 17.6 kB, chart chunk 24.2 kB; the measurements are in [ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md).
- **Budget.** The engine, edit mode and picker are one chunk (7.2 kB compressed) loaded by the dashboard route; the widgets are loaded when first drawn. The entry script grew by about 15 kB compressed from tasks 407 and 408 together (budget 40 kB).
- **Tests.** `shared/widgets/*.test.ts(x)` (grid, layout, session, device class; the engine with a test registry: keyboard move, pointer drag, touch resize, phone single column, hide, undo, add, remove, options, preset, reset, dirty guard, save conflict, error boundary, unknown and advanced widgets, axe in both themes) and
  `frontend/e2e/dashboard-widgets.spec.ts` (the real binary in Edge at 1440, 820 and 390 px, with the mouse, touch through the browser protocol and the keyboard).

## Base widgets (task 409)

The widgets live in `modules/dashboard/widgets/`; the charts they share are in `shared/charts/`; the data of the page is in `modules/dashboard/data/`.

- **One history for the page.** `PageDataProvider` (in `DashboardPage`) reads the series list once (`GET /api/v1/metrics/series`) and keeps one `HistoryStore`. A widget asks for the names it draws and a range; the store gathers what the widgets ask for within 20 ms into **one request per range** (`GET /api/v1/metrics/history`, at most 24 names, 360 points, the previous period asked for all ranges but 7 d). The page reads again every 60 s. A failed read keeps what is shown. `501 api.not_implemented` is the standard *Not Implemented* state; a station with the history switched off says so; a name the station does not keep says *The station keeps no history of this measurement*.
- **Live value.** The live value comes from the monitor snapshot (one subscription for the page) and is added to the open step of a chart; the history gives the past. A gauge measurement without a value shows no value, never zero; a gap in the history is a gap in the line.
- **`metric-table`.** The groups `general`, `receiver` and `processing` are the blocks of before; `resources`, `losses` and `disk` are `SnapshotGroupTable`: one row for each measurement of the group that the snapshot has, the value with its unit, and *Warning* or *Error* only where the monitor defines thresholds. A measurement without a value shows —.
- **`number-card`.** Value with unit, the sparkline of the range (SVG, no library), the delta (the increase of a counter in the range; for a measurement, the mean against the previous period, else the change). It is coloured only when the monitor defines thresholds for the series, and the state is also written (*Warning*, *Error*).
- **`time-series`.** Built on `components/TimeSeriesChart` (`uplot`) through `shared/charts/HistoryChart`: range buttons, view (line, area, bars, table), compare, pause, zoom panel, reset, legend that switches series, text summary and a table for assistive technology, and the keyboard on the plot (arrows move the cursor, Home and End go to the ends, `+` and `−` zoom). A counter is drawn as the increase in each step; a restart of the counter is a gap. At most two units are drawn (a second axis on the right); a third is left out and the chart says so.
- **`gauge`.** A half-dial with `role="meter"`; the scale is 0 to 100 for a percentage, a little above the highest threshold, or the largest value of the range, and says which in text.
- **`all-metrics`.** Every series of the station, one request of 12 points per row for the page, search, sort (`aria-sort`), trend, minimum and maximum, and *Pin*: it adds a `number-card` of that series to the dashboard and saves the layout at once (and *Remove* takes it away). On a phone the rows stack.
- **`image-strip`.** The latest 12 images (the image index, `media=image`) as thumbnails in a focusable row, each a link to the Image Viewer; it reads again when `products.indexed` reports a new image.
- **`event-log`.** Alerts (`alerts.view`) and receptions (`receptions.view`) in order of time with the level written in words; a person sees only the sources they may read. Images are not listed here (the strip has them).
- **`health-summary`.** The [health score](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md#7-health-score) of the last hour with each part and the points it takes; it says **Estimate** and explains the formula; a part without data is *not counted*, and with no running pipeline or no loss or lock data there is no score and the reason is written. It raises no alert and controls nothing.
- **`spectrum`.** Reads the spectrum of a receiver that is **already open** (the stream has one subscriber for each connection); it never opens, tunes or starts a receiver. With none open it says so and links to the Spectrum Analyzer. The frames are followed only while the widget is on the screen, the page is visible and not paused, and nobody edits it: the station computes the spectrum only while somebody follows it. The waterfall has no rows for the time it was not followed.
- **Tests.** `shared/charts/*.test.ts` (series maths, chart model, gaps, constant, one point, negative and huge values), `modules/dashboard/data/*.test.ts` (the store's batching and the score), `modules/dashboard/widgets/*.test.tsx` (every widget with the history API mocked at the transport only, the absent and Not Implemented states, the estimate label, the pins through the preference service, axe in both themes) and `shared/widgets/optionsSeries.test.tsx`; `e2e/dashboard-catalogue.spec.ts` runs the layout of every base widget on the real binary at 1440, 820 and 390 px.

## Style D, Widgets and story (task 410)

`widgets-story` is the style of a person who chose nothing. Its definition (`modules/dashboard/styles.ts`) is data: one page `main`, density `comfortable`, `chrome: { story: true, range: true }` and the three presets above.

- **Chrome.** `DashboardPage` draws, for a style with `chrome.story`: the station name under the title (`GET /api/v1/system/info`), in one bar with the style (on a phone in a row of its own; every style keeps the choice at every width, by order of the owner of 2026-12-25, unlike the mockups), the range, *Pause* and *Edit*. As in the mockup there is no *Appearance* button: the theme is in the top bar and in the account, the density in *My interface*. The state of the reception is in the station story: *Locked to* a satellite only while the pipeline reports the lock, *Waiting for the signal* while it runs without one. With `chrome.range` the engine toolbar has the **page range**, five buttons with `aria-pressed`, hidden while editing; a change is saved at once (`settings.range`). There is no next-pass line: it would need a registered station, and nothing is shown without real data.
- **Engine additions.** `PageActions` gained `saveOptions(id, patch)` and `setRange(range)`, both saving the layout of the person at once (not offered in edit mode, which has its own draft). Two saves in the same turn each start from what the one before saved. A widget that is saved this way makes its page an edited page (it stops following later changes of the shipped default, like any edit).
- **Widgets.** `station-story` reads the newest image (`products.indexed` refreshes it after 2 s), the pipelines and the uptime of the station and the page's monitor subscription; the image block is left out and no image is requested without `images.view`. `reception-timeline` sums the increases of the counter `pipeline.images_received` in the 24 h history for each UTC hour (a reset or a gap adds nothing; an hour with no step that has a value is unknown). `notices` lists `state=active` alerts (6) and counts the rest.
- **Charts.** A `time-series` follows the range of the page, keeps its own choice until the page range changes, and saves its type (`kind`) and its switched-off series (`hiddenSeries`).
- **Like the mockup** (owner correction of 2026-12-24). The page follows `mockups/dashboard-mockup-d.html` in its rows, proportions, type sizes, colours, card style and charts, in both themes and at the three sizes. The rows are minimums: a card grows with its content and has no scrollbar of its own, except the event log and the table of measurements. Small cards stand two by two on a phone.
- **Style in view.** The bar of the page always shows a **drop-down with the four styles**, so the style is changed without opening the settings. A style that is not drawn yet is listed as *(coming soon)* and is disabled, here and in *Configuration → General → My interface* (`DRAWN_STYLES` of `shared/preferences/model.ts`; a stored choice of such a style is kept and the default one is drawn). The choice is saved for the person by the preference service of task 407.
- **Pause** freezes every figure and chart of the page and says since when; it replaces the pause of each chart. The range, the comparison and the zoom of one chart are behind *More chart controls*, a button that comes with the pointer or the keyboard focus, as the mockup shows the four types only; on a touch screen a second tap on the type shown opens them.
- **Icons and axes.** The icons are the drawings of the mockup (`components/stationIcons.ts`, `shared/charts/chartIcons.ts`). The axis has about four lines at 1, 2, 2.5 or 5 times a power of ten and 8 % of room; areas and bars stand on zero.
- **All metrics** is a closed row that says how many figures there are in how many groups. Open, it has the search, the four groups of the mockup (signal, reception, computer, station) and a button that adds a card of a figure to the dashboard or takes it away.
- **Differences kept.** The style drop-down is an addition (four styles exist). No invented figure: a value without a source is **—**, and there is no *Demo data* mark. Warning limits are the real ones of the station. Touch targets are 44 px where the mockup has 34 to 40. The badges of the light theme are darker for contrast.
- **Checks.** `frontend/e2e/dashboard-story.spec.ts` compares the rows, widths, gaps, corners and heights with the mockup within a tolerance, and that no card has a scrollbar.
- **Pinch zoom** is not implemented.
- **Tests.** `modules/dashboard/storyStyle.test.tsx` (the layouts per preset and device class, absent permission, the page in English and pt-BR at 1440, 820 and 390 px, the range), `widgets/story.test.tsx`, `shared/widgets/pageControls.test.tsx`, and `frontend/e2e/dashboard-story.spec.ts` (the real binary in Edge at the three sizes in both themes, range, chart type, preset, reset).

## Style A, Mission control (task 412)

Drawn as its approved mockup (dashboard-mockup-a.html); `e2e/dashboard-mission.spec.ts` holds its rows and proportions at the three sizes.

- **Order.** Title, time (UTC), style and *Edit dashboard*; then the widgets of the types in `chrome.top` (`status-strip`, `key-figures`) while they are the first of the page; then the bar (range, *Pause*, zoom), which
  stays in view on a computer and a tablet; then the overview line and the grid. In edit mode every widget is in one grid.
- **One window.** The zoom belongs to the page: the buttons, a drag on the overview or on any chart, the arrows on the window of the overview, and an event of the log all set it. It is at least two minutes long, and a
  new range forgets it. A zoomed line has at most 240 steps in the window, bars at most 36. The crosshair of the mouse stands at the same time in every chart; the one of the keyboard stays in its chart.
- **Boxes.** Series that share an axis share a plot; a box has up to two plots over one axis of times (`shared/charts/missionPanes.ts`). A level (SNR, MER, signal level, temperature) has an axis that follows its values and is
  drawn from its minimum to its maximum in bars and areas, which the subtitle says; anything else starts at zero.
- **Figures.** A counter is its increase in the last hour, the packet loss is the one of the last five minutes, and anything else is the value now. Each is compared with an hour before; a colour appears only for a change
  that matters (`data/keyFigures.ts`). Without two values it says *Nothing to compare yet*.
- **Events.** The lock lost is read from the increases of `pipeline.sync_losses`; the others are those of `event-log`.
- **Colours.** `--mission-1` to `--mission-3`, in both themes. **Phone:** one column with whole charts, as in the mockup.

## Style C, Signal chain (task 414)

Drawn as its approved mockup (dashboard-mockup-c-signal-chain.html); `e2e/dashboard-chain.spec.ts` holds its rows and proportions at the three sizes.

- **The sentence.** Under the title: what is received, whether the link is locked, and the largest real loss when it is 1 % or more; smaller ones are said to be small. It says when other drops come from the settings.
- **The ribbon** (`data/chain.ts`, `data/ribbon.ts`). Seven stages: `packets` and `files` of the station are one, *File reassembly*. Each counts in its own unit, so the ribbon starts full at every stage and narrows by the share that left there. Red
  is damage; grey is what a setting left out. An exit without a share is dashed and says *not to scale*. The figure of a stage is a rate over the last minute, or the total before ten seconds of messages. Below 940 px it stands on its end.
- **Where the numbers come from.** What passed and what was lost: `pipelines.chain`. What a setting left out has no reason there, so it is read from `pipeline.vcdus_skipped`, `pipeline.images_discarded_incomplete` and
  `pipeline.products_skipped.*`; storage from `pipeline.products_stored` and `pipeline.storage_failures`. Those belong to the whole station, so they are used only while one reception has a chain. A stage without a counter says *Not Implemented*.
- **The chosen stage** belongs to the page (`PageData`): the ribbon and the log both set it. Its charts are a small SVG chart (`shared/charts/PanelChart.tsx`) that takes the colours of the panel.
- **History.** One `time-series` whose measurement is chosen above it and kept in the layout; a key figure asks for its own. The strip under it is the `RangeBrush` of style A. The zoom belongs to the page.
- **Subscriptions.** The chain, the symbols and the spectrum are followed only while the page is visible and not paused, the symbols and the spectrum only while they are on the screen.
- **Colours.** `--chain-*` for the dark panel, the same in both themes, and `--signal-1` to `--signal-3` for the charts. The spectrum uses the colours of the theme and the `station` map until the person picks others in the Spectrum Analyzer.

## Style B, Clean analytics (task 411)

`clean-analytics` is data in `modules/dashboard/styles.ts`: four pages, density `comfortable` and `chrome: { analytics: true, range: true }`. The visual reference is `mockups/dashboard-mockup-b.html`; colours, sizes and gaps follow it (`styles/components/dashboard-analytics.css`, tokens `--analytics-1` to `--analytics-3`).

- **Health header** (`HealthHeader.tsx`), above the tabs of every page: the [score](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md#7-health-score) of the last hour, always called *proposed*, and a button for each reason that took points, the largest first, which opens the page and the widget that explain it. Without a running pipeline or without data there is no score, and the reason is written.
- **Bar.** The pages are tabs (arrows, Home and End; on a phone a row that scrolls sideways). The range, *Compare* and *Live* belong to all the pages: `setRange` and `setCompare` of `PageActions` save to every page of the style. *Compare* draws the period before in every chart and is off for 7 days, which the history does not hold twice. The line below says the window drawn, how to zoom, and has the choice of style, on a phone in a row of its own.
- **Packet loss** (`derived.packet_loss_percent`, `data/packetLoss.ts`) is calculated by the interface from the two counters of the station: lost ÷ (received + lost), for each step, for a period and since the start. A counter that went back leaves a gap; without one of the counters the series is not offered.
- **Look of the shared widgets** (`shared/widgets/look.ts`). The widgets are the same as in style D and ask for the look: a number card has a note and the comparison with the period before; a chart has patterns as well as colours (full, dashed, dotted), stacked areas for the packets, wider steps for bars, and an axis that ends on a line of its grid (`cleanRange`); `metric-table` is a list of names and values (`widgets/FactsTable.tsx`), and its group `path` shows the share that passed each step only where the station counts both sides.
- **Tablet.** Six cards stand three by three and four cards two by two; the other widgets take the full width.
- **Differences kept.** The choice of style is an addition. There is no *RSSI* (no receiver gives one): the signal level takes its place. The score is of the last hour, not since the start. The mockup leaves a hole beside the fourth card on a tablet; the product does not. A name longer in Portuguese makes the row of cards taller.
- **Tests.** `modules/dashboard/analyticsStyle.test.tsx`, `data/packetLoss.test.ts`, `shared/charts/chartModel.test.ts`, `components/TimeSeriesChart.test.tsx`, and `frontend/e2e/dashboard-analytics.spec.ts` (the real binary at the three sizes: rows and proportions of the mockup, both themes with axe, keyboard, range, and each style keeping its own layout).

## Menu variants

All variants draw the same registry, with the same routes and permissions. Labels are the *menu labels* (`menu.labels.*`, translated); the title of the page keeps its module name.

Code: `frontend/src/layout/menu/`. `variants.ts` is the data (groups, `placement` typed over every module, so a new module without a place does not compile; default pins, open groups, bar and sections) and the pure functions over it; `useMenuState.ts` the choices of the person and the one overlay at a time; `useMenuFrame.tsx` what is put around the page for the device; the pieces are `SideMenu`, `IconRail`, `PhoneBar` with `MoreSheet`, and `CommandPalette` (loaded when first opened). `Shell` keeps the page in the same place whatever the menu is, so changing the menu or the width never starts the page again.

- **Kept for the person** (`menu` of the preferences): `pins` (absent: the ones of the variant; an empty list: none), `openGroups`, `collapsed`. The last pages opened are in the browser (`swr.recentPages`, 8 kept, 4 shown).
- **Search everything** (Ctrl+K or Cmd+K, and the search button): pages by their menu label and their module name, without regard to accents; sections of Configuration; the measurements of the station, which open *All metrics* at that figure; and actions: edit the dashboard, open the widget picker, pause, theme, mode, range, menu, sign out. Nothing in it changes the reception. A dialog of the page is never covered by it. The dashboard takes a request through `shared/pageCommands.ts`.
- **Overlays.** The menu over the page, the sheet and the search add one step to the browser history, so *Back* closes them; a page opened from them takes the place of that step. Escape and a click outside close them; the focus returns to the button, and the page behind is inert.
- **Notices** (bell) opens the active alerts in place; the counter is the one of the *Alerts* item. The connection shows in the top bar only when it is not good (always read by screen readers).
- **Trail.** *Home / group / page* with the menu labels; on a phone, *Home / page*.
- **Not listed.** Compare images and Enhance images are items in the mockup; they have no item here because each works on images chosen before (ADR-044 decision 6).

| Setting | From | Default pins | Phone bar | Side menu |
|---|---|---|---|---|
| `story` (default) | Mockup D | Latest Images, Image Gallery | Dashboard, Latest, Gallery, Antenna | Search, Dashboard, Pinned, groups, Recent, mode, account |
| `analytics` | Mockup B | Latest Images, Reception Quality | Dashboard, Latest, Antenna, Alerts | Search, Dashboard, Latest, Alerts, Pinned, groups, account |
| `mission` | Mockup A | Latest Images, Spectrum Analyzer | Dashboard, Latest, Antenna, Alerts | Dashboard, Alerts, Pinned, groups; search and mode in the top bar |
| `signal` | Mockup C | Latest Images, Spectrum Analyzer, Antenna Alignment | Dashboard, Latest, Quality, Alerts | Dashboard, Pinned, groups (closed at first), Recent, mode, account |
| `classic` | The menu of today | — (pins and recent pages are in the palette only) | None: the drawer | As in [navigation.md](navigation.md#side-menu) |

A bar item that the mode or the permissions hide is replaced by the next item of the variant (in `signal`, Quality becomes Antenna in the Simple mode).

| Variant | Groups, in order (module identifiers) |
|---|---|
| `story` | **Images**: `latest-images`, `image-gallery`, `image-animation`, `product-catalog` · **Reception**: `antenna-alignment`, `sdr-manager`, `spectrum-analyzer`, `satellite-manager`, `pipeline-manager` · **History**: `reception-quality`, `reception-history`, `text-search` · **Station**: `alerts`, `system-monitor`, `logs` · **Setup**: `configuration`, `administration`, `enhanced-product-rules`, `retention-policies`, `plugin-manager` |
| `analytics` | (top) `latest-images`, `alerts` · **Receive**: `pipeline-manager`, `sdr-manager`, `spectrum-analyzer`, `antenna-alignment`, `satellite-manager` · **Products**: `image-gallery`, `image-animation`, `product-catalog`, `enhanced-product-rules`, `text-search` · **Analyse**: `reception-quality`, `reception-history`, `system-monitor`, `logs` · **Station setup**: `configuration`, `administration`, `retention-policies`, `plugin-manager` |
| `mission` | (top) `alerts` · **Images**: `latest-images`, `image-gallery`, `image-animation`, `product-catalog`, `enhanced-product-rules` · **Receive**: `antenna-alignment`, `spectrum-analyzer`, `sdr-manager`, `satellite-manager`, `pipeline-manager` · **Analyse**: `reception-history`, `reception-quality`, `text-search`, `system-monitor`, `logs` · **Station**: `configuration`, `retention-policies`, `plugin-manager`, `administration` |
| `signal` | **Signal**: `spectrum-analyzer`, `antenna-alignment`, `reception-quality`, `reception-history` · **Images and text**: `latest-images`, `image-gallery`, `image-animation`, `text-search`, `product-catalog` · **Reception setup**: `sdr-manager`, `satellite-manager`, `pipeline-manager`, `plugin-manager`, `enhanced-product-rules`, `retention-policies` · **Station**: `alerts`, `system-monitor`, `logs`, `configuration`, `administration` |

`dashboard` is first in every variant.

## Devices

| | PC (from 1100 px) | Tablet (768 to 1099 px) | Phone (below 768 px) |
|---|---|---|---|
| Grid | 12 columns | 6 columns | 2 columns, taken whole except by pairs of small cards; 1 while editing |
| Menu (new variants) | Side menu, collapsible to icons | Icon rail, menu over the page | Bar at the bottom, *More* sheet, slide-over menu |
| Editing | Drag, resize, keyboard | Drag by the handle, resize, buttons | Order, height, hide and add; the width is fixed |
| Range and *Compare* | In the header | In the header | One row that scrolls inside itself |
| Tabs of B | Tabs | Tabs | Segmented control that scrolls |
| Cards of A | Card with chart | Card with chart | Compact cards; a chart starts as its sparkline and expands |
| Ribbon of C | Across the page | Across the page | Top to bottom |

A phone on its side counts as a phone. Checked sizes: 1440, 820 and 390 px, both themes, both languages, mouse, touch and keyboard.

**Verified** (task 417, 2026-12-25): every style with every menu in Edge at three sizes and two themes (`e2e/dashboard-matrix.spec.ts`); the cost on the Raspberry Pi 3 and 4 is in the log of the task.

The chooser of the style stands above the whole dashboard, in the same place in every style, and the picture of the story card is the newest full-disk image when the station has one (task 453).

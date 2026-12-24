# Dashboard styles and menu variants

What each dashboard style and each menu variant contains, and how they behave on a computer, a tablet and a phone. The
decisions, the data model and the API are in
[ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md); the visual reference is in
mockups/ (invented data).

**State: specified; the preferences (task 407) and the metrics history (task 406) are implemented, the styles and menus are not.** The interface still has one dashboard and one menu. Each task updates this page when it delivers.

| Part | State | Task |
|---|---|---|
| Per-user preferences: store (`user_ui_preferences`), `GET`/`PUT /api/v1/preferences/ui` with revisions, the five administrator defaults (*Configuration → Interface*), the person's own choices (*Configuration → General → My interface*), the browser copy `swr.uiPreferences`, the first paint of the theme, the service and the hook `useUiPreferences` | Delivered; the choices are stored and applied for the theme only | 407 |
| Dashboard styles, widget engine, charts, menu variants | Not Implemented: the choices of style, density and menu are kept and returned, and nothing draws them yet | 408 to 417 |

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
| `station-story` | Latest image, reception state, satellite, time running, images of this run, MER | — | 8×6 (4×5) | Simple | `products.indexed`, `pipelines.state`, snapshot | Yes | 410 |
| `number-card` | One value with unit, sparkline and delta | `series` | 3×3 (2×2) | Simple | Snapshot; series | Value yes, sparkline needs 406 | 409 |
| `time-series` | Large chart with the [controls](#chart-controls) | `chart` (a set below), `kind`, `hiddenSeries` | 8×6 (4×4) | Simple | Series | Needs 406 | 409 |
| `reception-timeline` | Images for each hour of the last 24; an hour zooms the charts | — | 8×4 (4×3) | Simple | Series of `pipeline.images_received` | Needs 406 | 410 |
| `gauge` | One dial with its thresholds | `series` | 3×4 (2×3) | Simple | Snapshot | Yes | 409 |
| `computer-health` | Dials of processor, memory, temperature and storage | — | 4×6 (3×4) | Simple | Snapshot | Yes | 409 |
| `health-summary` | State of each part and the [score](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md#7-health-score), marked *estimate* | — | 12×5 (4×4) | Simple | Series, thresholds | Needs 406 | 409 |
| `pipeline-steps` | The stages in a row, each with state and one figure | — | 12×4 (6×3) | Advanced | `pipelines.state`, well-known counters | Yes | 412 |
| `status-strip` | System, satellite, lock, reception, alerts | — | 12×2 (6×2) | Simple | `system.status`, `pipelines.state`, `alerts.events` | Yes | 412 |
| `metric-table` | One group of values as a table | `group`: `general`, `resources`, `receiver`, `processing`, `losses`, `disk` | 6×6 (3×4) | Simple | Snapshot, `sdr.status` | Yes | 409 |
| `all-metrics` | Every measurement: search, sort, trend, minimum and maximum, *Pin* as a card | — | 12×8 (6×5) | Advanced | Snapshot; series | Values yes, trend needs 406 | 409 |
| `image-strip` | A row of the latest images, each opens the viewer | — | 12×4 (4×3) | Simple | Image index | Yes | 409 |
| `notices` | Active alerts, with where to go | — | 4×6 (3×3) | Simple | Alerts | Yes | 410 |
| `event-log` | Alerts, receptions and images in order of time, filter by level | `level` | 6×6 (3×4) | Simple | Alerts, `receptions.history`, `products.indexed` | Yes | 409 |
| `quick-actions` | Links to the pages used most (the pins) | — | 4×4 (2×2) | Simple | Preferences | Yes | 410 |
| `spectrum` | Trace, trace and waterfall, peak hold of a receiver that is open | `view` | 8×8 (4×6) | Advanced | `spectrum.frames` | Yes | 409 (presentation 414) |
| `constellation` | Points; eye diagram | `view` | 4×8 (3×5) | Advanced | `pipelines.constellation`; `pipelines.eye` | Points for GOES HRIT and Meteor LRPT (413); HimawariCast has no feed yet; the eye diagram is `unsupported` (no channel, 413) | 414 |
| `signal-chain` | Ribbon of the stages: passed, lost, dropped on purpose | — | 12×10 (6×8) | Simple | `pipelines.chain` | Yes (413) | 414 |
| `stage-detail` | Table of the chosen stage | — | 12×5 (4×4) | Advanced | `pipelines.chain` | Yes (413) | 414 |
| `loss-log` | *What left the chain, and why*; All, Lost, On purpose | `filter` | 6×6 (4×4) | Simple | `pipelines.chain` | Yes (413); no stage counts what the settings drop on purpose yet, so *On purpose* stays empty (`dropped: null`) | 414 |

Permissions: `images.view` for `image-strip` and `station-story` (without it the story has no image); `alerts.view` for `notices`; `spectrum.view` for `spectrum`; `pipelines.view` for `constellation`,
`signal-chain`, `stage-detail`, `loss-log` and `pipeline-steps`; `monitor.view` for the others that show measurements. `status-strip` and `event-log` leave out the parts that the user may not see.

**Chart sets** (`chart`): `signal` (`pipeline.mer_db`), `packets` (received and lost), `images`, `host` (processor, memory), `temperature`, `storage`, `level` (`pipeline.signal_level_dbfs`),
`carrier` (`pipeline.carrier_offset_hz`), `channel-errors`, `corrections` (Reed-Solomon octets), `frames`, `ratio` (processing ratio), and `custom` with up to 8 chosen series of at most two units.
The mockups draw an *SNR (estimated)* and an *RSSI* line. The station has no series for either (the SNR of a band is read on request, the RSSI has no source), so the MER takes their place and no line is made up.

### The blocks of the dashboard of today

| Block | Becomes |
|---|---|
| General information | `metric-table` `general`; state also in `station-story` and `status-strip` |
| System resources | `computer-health`; *Space used by* in `metric-table` `disk` |
| SDR, with its selector and the band SNR | `metric-table` `receiver` |
| Processing, with its instance selector | `metric-table` `processing` |
| Recovery notice | Not a widget: above the grid in every style, cannot be hidden |

### Chart controls

- Range for the page: 15 min, 1 h, 6 h (default), 24 h, 7 d. A chart does not have a range of its own.
- Type: line, area, bars, table of the values. Series switched on and off in the legend.
- Zoom by dragging, by the brush below the chart (two handles on touch) and with `+`, `−` and `0`; *Reset zoom*. In `mission-control` the zoom is shared by all charts by default (`syncZoom`).
- *Compare* draws the previous period dashed. *Pause* and *Resume* for the page.
- A gap is a gap. Times are UTC.

## Default layouts

PC grid, in reading order, `type(option) columns×rows`. The tablet and phone grids are
[derived](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md#2-layout-model). The tasks may adjust a height to its content, not the content.

**`widgets-story`**

| Preset | Widgets |
|---|---|
| `owner` | `station-story` 8×6, `computer-health` 4×6; `number-card` 3×3 of MER, images received, processing ratio, packets lost; `reception-timeline` 8×4, `notices` 4×4; `time-series(signal)` 8×6, `quick-actions` 4×6; `image-strip` 12×4; `time-series(packets)` 6×6, `event-log` 6×6 |
| `operator` | `number-card` 3×3 of MER, signal level, channel error rate, carrier offset; `time-series(signal)` 8×6, `event-log` 4×6; `time-series(packets)` 6×6, `time-series(level)` 6×6; `reception-timeline` 8×4, `notices` 4×4; `number-card` 3×3 of processing rate, decoding errors, Reed-Solomon octets, frames decoded; `metric-table(receiver)` 6×6, `computer-health` 6×6 |
| `minimal` | `station-story` 8×6, `notices` 4×6; `reception-timeline` 12×4 |

**`clean-analytics`** (`owner`; the health header is `health-summary`, always first on `overview`)

| Page | Widgets |
|---|---|
| `overview` | `health-summary` 12×5; `number-card` 4×3 of MER, packets lost, images received, processing ratio, processor, temperature; `time-series(packets)` 8×6, `metric-table(processing)` 4×6; `time-series(signal)` 6×6, `time-series(images)` 6×6; `time-series(host)` 12×6 |
| `sdr` | `number-card` 4×3 of signal level, sample loss, processing ratio; `time-series(level)` 8×6, `metric-table(receiver)` 4×6; `time-series(ratio)` 6×6, `time-series(carrier)` 6×6 |
| `processing` | `number-card` 3×3 of packets lost, frames decoded, files reconstructed, images received; `time-series(packets)` 8×6, `metric-table(losses)` 4×6; `time-series(signal)`, `(channel-errors)`, `(corrections)`, `(frames)` 6×6 each; `metric-table(processing)` 4×6, `time-series(images)` 8×6 |
| `system` | `number-card` 3×3 of processor, memory, temperature, storage; `time-series(host)` 8×6, `metric-table(general)` 4×6; `metric-table(disk)` 5×6, `time-series(temperature)` 7×6; `time-series(storage)` 12×6 |

**`mission-control`** (`owner`): `status-strip` 12×2; `number-card` 3×3 of MER, signal level, packets lost, channel error rate, images received, processor, memory, temperature; `pipeline-steps` 12×4;
`time-series(signal)` 8×6, `event-log` 4×6; `time-series(packets)`, `(images)`, `(host)`, `(frames)` 6×6 each; `all-metrics` 12×8.

**`signal-chain`** (`owner`): `signal-chain` 12×10; `stage-detail` 12×5; `number-card` 3×3 of MER, packets lost, images received, processing ratio; `spectrum` 8×8, `constellation` 4×8;
`time-series(signal)` 8×6, `health-summary` 4×6; `loss-log` 6×6, `metric-table(general)` 6×6; `image-strip` 12×4; `all-metrics` 12×8.

For B, A and C, `operator` is `owner` without `image-strip` and `health-summary`, and `minimal` keeps the first four widgets of the first page. In the Simple mode the
advanced widgets are left out and the grid closes the space.

## Menu variants

All variants draw the same registry, with the same routes and permissions. Labels are the *menu labels*; the page keeps its module name.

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
| Grid | 12 columns | 6 columns | 1 column |
| Menu (new variants) | Side menu, collapsible to icons | Icon rail, menu over the page | Bar at the bottom, *More* sheet, slide-over menu |
| Editing | Drag, resize, keyboard | Drag by the handle, resize, buttons | Order, height, hide and add; the width is fixed |
| Range and *Compare* | In the header | In the header | One row that scrolls inside itself |
| Tabs of B | Tabs | Tabs | Segmented control that scrolls |
| Cards of A | Card with chart | Card with chart | Compact cards; a chart starts as its sparkline and expands |
| Ribbon of C | Across the page | Across the page | Top to bottom |

A phone on its side counts as a phone. Checked sizes: 1440, 820 and 390 px, both themes, both languages, mouse, touch and keyboard.

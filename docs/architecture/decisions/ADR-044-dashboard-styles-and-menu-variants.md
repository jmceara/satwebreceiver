# ADR-044 — Selectable dashboard styles and menu variants on one widget engine

- **Status:** Accepted (task 405, on the owner's order of 2026-12-24). The values marked **proposed** are
  defaults to build with; the owner may change them without a new ADR ([list](#values-proposed-for-the-owners-review)).
  Three of them were approved on 2026-12-24 ([Owner decisions 2026-12-24](#owner-decisions-2026-12-24)).
- **Date:** 2026-12-24
- **Related:** [ADR-026](ADR-026-global-interface-mode.md) (Simple / Advanced),
  [ADR-038](ADR-038-layout-styles-for-collection-screens.md) (collection layout style),
  [ADR-006](ADR-006-persistence.md), [ADR-015](ADR-015-credential-storage.md),
  [ADR-042](ADR-042-text-search-database.md) (memory first). None of them changes.
- **Implemented by:** tasks 406 to 417. What each style and variant contains:
  [dashboard-styles.md](../../frontend/dashboard-styles.md).

## Context

The owner found the dashboard outdated, without charts or chart controls, and asked for a new menu too, both
usable on a computer, a tablet and a phone. Four mockups were reviewed
(mockups). The owner chose to keep all four, in the order D, B, A, C, each
selectable by the operator, and to keep the old menu as an option. Four separate screens would multiply code
and tests, and the charts need a history that the station does not keep today.

## Decisions

### 1. One engine; a style is data

- The dashboard is drawn by one widget engine. A **dashboard style** is a definition: identifier, pages, presets,
  default layouts, default density, chrome options (header, tabs, strips) and allowed widgets. It has no widget
  code of its own.
- Identifiers (stable, stored): `widgets-story` (D, the default), `clean-analytics` (B), `mission-control` (A),
  `signal-chain` (C). The letters are used only in documents.
- A **menu variant** is also data over the one module registry (decision 6). Dashboard style and menu variant are
  two independent choices.
- Neither is the *layout style* of ADR-038: `swr.layoutStyle` stays per browser, for collection screens only, and
  is not read, moved or renamed.
- Every widget shows real data or a standard state. The mockups' figures never enter the product.

### 2. Layout model

A layout belongs to one user and one style. Switching the style never changes the layout of another one.

```json
{
  "schemaVersion": 1,
  "dashboardStyle": "widgets-story",
  "theme": "dark",
  "density": null,
  "menuVariant": "story",
  "menu": { "pins": ["latest-images", "image-gallery"], "collapsed": false, "openGroups": ["images"] },
  "dashboards": {
    "widgets-story": {
      "preset": "owner",
      "pages": {
        "main": {
          "settings": { "range": "6h", "compare": false, "syncZoom": false },
          "widgets": [
            { "id": "w1", "type": "station-story", "version": 1, "options": {} },
            { "id": "w2", "type": "number-card", "version": 1, "options": { "series": "pipeline.mer_db" } }
          ],
          "grids": {
            "pc": [ { "id": "w1", "x": 0, "y": 0, "w": 8, "h": 6 }, { "id": "w2", "x": 8, "y": 0, "w": 4, "h": 3 } ],
            "tablet": null,
            "phone": [ { "id": "w1", "x": 0, "y": 0, "w": 1, "h": 6 } ]
          }
        }
      }
    }
  }
}
```

Shape and limits: [ui-preferences.schema.json](../../frontend/schemas/ui-preferences.schema.json); the example
above and [ui-preferences.example.json](../../frontend/schemas/ui-preferences.example.json) are checked by
`python scripts/check-ui-schemas.py`, whose rules tasks 407 and 408 repeat in their tests.

| Device class | Viewport | Columns |
|---|---|---|
| `phone` | Width below 768 px, or a coarse pointer with a height below 500 px (a phone on its side) | 1 |
| `tablet` | Width 768 to 1099 px, not a phone | 6 |
| `pc` | Width from 1100 px, not a phone | 12 |

- One function, `deviceClass()`, decides the class for the engine and for the menu. ADR-038 `auto` and the
  *Classic* menu keep their own limit of 880 px.
- A row is at least 42 px with a gap of 16 px (`comfortable`) or 40 px with 12 px (`compact`) and grows with its content, so a card has no scrollbar
  (amended 2026-12-24; it was a fixed 44 px). `h` counts rows, 2 to 12.
- **Instance and place are separate.** `widgets` holds each instance once with its options; `grids` holds its place
  per device class. An instance without a place in a grid is **hidden** on that class. *Hide* removes the place on
  the current class; *Remove* deletes the instance everywhere. The picker lists hidden instances first.
- **Derived grids.** A grid that is `null` or absent follows the `pc` grid: tablet width = 3 for a width of up to 3 or of 6,
  else 6 (amended 2026-12-24 to the mockup; it was half the width), packed in reading order (`y`, then `x`); phone = one column in reading order with the phone default
  height of the widget; outside the edit mode two small cards in a row stand side by side. The first edit on a class stores its own grid; *Reset* returns it to `null`. When `pc`
  is `null` or absent, the default `pc` grid of the style is used; shipped layouts therefore have fixed instance identifiers,
  and instances added by a user get `u-<number>`.
- **Adding** on one class appends the widget at the bottom of every stored grid.
- **Collisions.** Widgets never overlap. A moved or resized widget pushes the ones below it down; then every widget
  moves up to the first free row (vertical compaction). The reducer is pure and gives the same result for the same input.
- **Only what was edited is stored.** A style, or a page, that the user never edited is absent and follows the shipped
  default, so later defaults reach that user. *Reset* deletes the page (or, for *Reset all pages*, the style) entry.
- **Presets** are full default layouts of a style: `owner` (default), `operator`, `minimal`. Applying one replaces the
  pages after a confirmation and can be undone in the session.
- **Unknown data.** An unknown widget `type` is kept in the document and not drawn; edit mode lists it as *Not
  available in this version* with *Remove*. `version` is the option version of the type: the registry migrates
  options from an older one; if it cannot, the options return to their defaults.

### 3. Widget registry contract

```ts
interface WidgetDefinition<O> {
  type: string;                 // stable, lowercase with hyphens
  version: number;              // option schema version
  titleKey: TranslationKey;
  descriptionKey: TranslationKey;
  category: 'status' | 'charts' | 'images' | 'events' | 'signal' | 'system';
  mode: InterfaceMode;          // ADR-026
  permission: Permission | null;
  sizes: Record<DeviceClass, { w: number; h: number; minW: number; minH: number }>;
  options: OptionSchema<O>;     // typed fields: choice, series, series list, number, flag
  sources: DataSource[];        // series names, REST resources and channels it reads
  availability(ctx: StationContext): 'available' | 'notImplemented' | 'unsupported';
  multiple: boolean;            // more than one instance per page
  migrate?(from: number, options: unknown): O | null;
  load(): Promise<{ default: ComponentType<WidgetProps<O>> }>;
}
```

- `notImplemented`: the feature or its data source does not exist yet. `unsupported`: this station's receiver, pipeline or
  platform does not offer it. A source that exists but has nothing yet is the widget's **empty state**, not a third value.
- Without the permission a widget is neither drawn nor offered; its place is kept.
- In the Simple mode an `advanced` widget is neither drawn nor offered; its place is kept and edit mode says how many
  the Advanced mode adds.
- A style lists the types it **offers** (absent: every type) and its default layouts. Every type of the catalogue is
  offered in every style unless the style definition says otherwise.
- Each instance has its own error boundary. The recovery notice of the station is not a widget: every style shows it
  above the grid, and it cannot be hidden.
- **One subscription per page.** A page data service collects the `sources` of the drawn widgets, holds one subscription per
  channel and makes one batched history request per range. A widget never opens a socket or polls.
- Charts: the time-series chart uses `uplot`, already approved and in use ([components.md](../../frontend/components.md#time-series-chart-task-227)), through the
  existing `TimeSeriesChart` component, extended. Sparklines, gauges and the signal ribbon are inline SVG of the project. The bar type uses `uplot`
  too. Grid, drag and resize are written in the project. **No new dependency.**

### 4. Per-user preferences

**Store.** Table `user_ui_preferences(user_id, user_created_at, revision, json, updated_at)`, primary key `user_id`, in the
**metadata database** behind its engine-neutral contract (ADR-024). It is not in `auth.sqlite`, which holds credentials only
and is outside the default backup (ADR-015). SQLite may give the identifier of a deleted user to a new one, so deleting a user deletes
the row, a sweep at start removes rows without a user, and a row whose `user_created_at` differs from the user's is ignored.

**API** (`/api/v1`, [api-conventions.md](../api-conventions.md)):

| Request | Access | Answer |
|---|---|---|
| `GET /preferences/ui` | `public` | `{revision, updatedAt, preferences, defaults}`; `ETag: "<revision>"`. Signed out: `revision` and `preferences` are `null`. A signed-in user without a row: `revision` 0, `preferences` `null` |
| `PUT /preferences/ui` | `authenticated` | Body: the whole document. `If-Match` required (`"0"` creates). `200 {revision, updatedAt}` with the new `ETag` |

- The `GET` is public because the sign-in page needs the station's theme; signed out it returns only the five default names.
- There is no user identifier in the request: the session's user is the only one that can be read or written, administrators included.
- Errors: `428 api.precondition_required`; `409 preferences.stale_revision` with the current `{revision, preferences}`; `400
  preferences.invalid` with one `fields` entry for each problem; the size error of the API above the limit.
- **Limits:** 48 KiB of JSON (the general body limit is 64 KiB), 48 instances per style, 8 pages per style, 24 pins.
- **Validation:** the schema; an unknown key is refused. The server does not know the catalogue: it checks the form of `type` and that `options` is a flat, bounded
  object. The interface validates options with the registry. No free HTML, no address, no secret.
- **Upgrade:** a stored document with an older `schemaVersion` is upgraded when read and stored in the new form at the next `PUT`. A newer one (after a
  return to an older binary) is answered as `preferences: null` and is not overwritten until the user saves a choice.

**Effective value**, for each of `dashboardStyle`, `theme`, `density` and `menuVariant`:

1. the user's value; 2. the administrator default; 3. the built-in default: `widgets-story`, `light`, the density of
the style, `story`.

`null` or an absent key means *use the station default* and is an option of each selector. `theme` is `light`, `dark` or `system` (`system` follows
`prefers-color-scheme`); the built-in default stays `light`, as today.

**Administrator default.** Flat keys of the existing `interface` configuration section, beside `language`:
`interface.dashboardStyle`, `interface.dashboardPreset`, `interface.theme`, `interface.density`, `interface.menuVariant`. They need `config.change`, are
edited in *Configuration → Interface* and apply without a restart. The person's own choices are in *Configuration → General*, next to
the interface mode and the collection layout style, and in the dashboard header.

**Browser copy.** `swr.uiPreferences` holds the last effective values, the document, its revision, the user it belongs to and the keys changed
but not sent. It serves the first paint, the signed-out pages and a lost connection.

- `public/theme-init.js` reads it before the first paint. `swr.theme` keeps being written with the resolved `light` or `dark`; while no choice is on the
  server an explicit `swr.theme` already in the browser counts as the user's value on that browser and is not sent until the user makes a choice.
- After sign-in the server's document replaces the copy, then the unsent keys are applied over it and sent. A copy of another user is discarded.
  A choice made while signed out is a browser choice and is sent only if the same user signs in.
- Changes are sent 2 s after the last one; a layout only at *Done*. Dragging sends nothing.

**Conflicts (proposed).** The server never accepts a stale revision. On `409` the client takes the current document, applies again only the
top-level keys (and, in `dashboards`, only the styles) changed on this device, and sends once more; the later save wins **for
that key** and nothing else is lost. A second `409` shows *Changed on another device* with *Keep mine* and *Use the other*.

**Not in the document.** The interface mode (`swr.interfaceMode`, ADR-026) and `swr.layoutStyle` (ADR-038) stay per browser. Recent pages stay in the browser under a key
for the user (`swr.recent.<user id>`, 8 entries): sending them would write to the SD card at every navigation.

### 5. History of the metrics

**Names and values.** A series is a numeric measurement of the monitor under its existing name
([swr-monitor.md](../../modules/swr-monitor.md#source-contract)): nothing is renamed. Each has `unit`, `provenance`, `thresholds` and `kind`:
`gauge` (a level) or `counter` (only grows, returns to 0 at a restart). A drop of a counter is a reset, never a negative
increase. A moment without a value is a gap: `null`, never 0 and never joined by a line.

**Tiers**, in RAM, allocated once per series:

| Tier | Step | Kept | Points | Bytes per point |
|---|---|---|---|---|
| `fine` | 5 s | 2 h | 1 440 | 8 (last value) |
| `minute` | 1 min | 48 h | 2 880 | 20 (min, mean, max as `f32`; last as `f64`) |
| `five` | 5 min | 7 d | 2 016 | 20 |

That is 109 440 bytes per series. At most **96 series**: 10 506 240 bytes (10.0 MiB); the budget is 12 MiB with names and indexes. The series are
the numeric measurements in registration order, without the per-core ones; more than 96 are counted and reported in the log, not kept. The sampler is a
low-priority service that reads `Monitor::snapshot()`, as the quality history does; reception never waits for it.

| Range | Tier | Compare with the previous period |
|---|---|---|
| 15 min, 1 h | `fine` if it covers the range since the start, else `minute` | yes |
| 6 h, 24 h | `minute` | yes |
| 7 d | `five` | no: it would need 14 days; the control is disabled and says so |

**Memory first (owner's rule).** The series live in RAM and reach the SD card **only after the configured interval** and at an orderly
shutdown.

- `monitoring.metricsHistory`: `enabled` (`true`), `flushMinutes` (10, approved 2026-12-24; 5 to 1440), `keepDays` (7, 1 to 7).
- A flush appends the finished `minute` and `five` points since the last one, as **one frame** (length, format version, CRC-32, data) to the segment file
  of the UTC day in `<data>/metrics/`, then syncs once. The `fine` tier is not written. A file is deleted when all of it is older than the retention
  (about 23 MB for seven days of 96 series).
- Append, not temporary file and rename: rewriting the whole history at each flush would write about 9 MB each time (96 series); a frame of ten minutes is about 23 kB, about
  3.3 MB a day (calculated, before the overhead of the file system; task 406 measures it).
- At start the files are read in order. A frame that is cut or fails its CRC ends the reading of that file; what came before it is kept. A missing or unreadable
  file is an empty history and one warning, never a failed start.
- A crash or a power cut loses **at most one interval** of points; an orderly shutdown loses none. The time off is a gap.
- A failed write keeps the points in RAM (they are in the rings) and tries at the next interval; what leaves the rings before that is lost and counted.
- The files are not in the backup set, like the quality history.

**Relation to the quality history (task 226).** By decision of the owner of 2026-12-24 it is memory first too (task 423): its minutes stay in RAM and reach the data tree
with `flushMinutes`, in the frames of this store but in their own daily files, because they keep the counts of the samples and up to 365 days, which the rings do not. The rows
already in the database are not migrated: they are shown until they expire ([swr-monitor](../../modules/swr-monitor.md#minutes-of-the-quality-history-task-423)).

**API** (permission `monitor.view`; memory only; a class of read like the monitor):

| Request | Answer |
|---|---|
| `GET /api/v1/metrics/series` | `{enabled, keepDays, flushMinutes, startedAt, series: [{name, unit, kind, provenance, thresholds, oldest}]}` |
| `GET /api/v1/metrics/history?names=a,b&range=6h&compare=previous&maxPoints=720` | `{from, to, stepSeconds, tier, series: [{name, unit, kind, points, latest, summary, previous}]}` |

- `names`: 1 to 24. `range`: `15m`, `1h`, `6h`, `24h`, `7d`; or `from` and `to` (RFC 3339 UTC, for a zoom) instead of it. `maxPoints`: 10 to 2 000, default 720. The server
  chooses the finest tier that covers the range, then joins whole steps until the points fit. Every series of an answer has the same times.
- A point is `[time, min, mean, max, last]` (`time` in Unix seconds, start of the step); in the `fine` tier the four values are equal.
- `summary`: `{min, mean, max, change}`. `change` is last minus first for a gauge and the sum of the increases for a counter. `previous` (only with
  `compare`): `{points, summary}` of the period of the same length just before, with its own times; the client shifts them. `null` when nothing is stored there.
- **Delta of a card**, always written with its meaning: a counter shows its `change` in the range (*+114 in 6 h*); a gauge shows its mean against the mean of the previous period, or its
  `change` when there is no previous one. A card is coloured only when the measurement has thresholds.
- Rates of counters are computed by the interface, `calculated`, as in Reception Quality.
- Errors: `400 metrics.invalid_query` with `fields`; an unknown name gives an empty series with `kind: null`; `501 api.not_implemented` without the store.
- **Live:** the existing `monitor.snapshot` channel. The page appends to the open step. *Pause* stops drawing, not the subscription; *Resume* loads the range again. A hidden tab does the same.

**Signal chain (task 413).** Each stage counts in the unit it **receives**:

`{stage, state, unit, in, out, lost: [{reason, count}], dropped: [{reason, count}], pending}`, with `in = out + sum(lost) + sum(dropped) + pending`.

- `out` is the part of `in` that was used, not what the stage produces: the next stage starts again in its own unit. `lost` is damage; `dropped` is a
  decision of the settings (*images only*). `pending` is what the stage still holds. `reason` is a fixed identifier with a translation.
- Stages, in order: `receiver` (samples), `demodulator` (samples), `frame-sync` (frames), `error-correction` (frames), `packets` (packets), `files` (files), `images` (images),
  `storage` (products). A protocol lists the ones it has. A stage it has but does not count is `state: "notImplemented"` with every number `null`.
- The counters are relaxed atomics added once per batch, extending the well-known counters of the stage contract. They start at 0 with each run.
- `GET /api/v1/pipelines/{name}/chain` and the channel `pipelines.chain` (`Latest`, snapshot on subscription, at most one per second, all running instances), both
  `pipelines.view`. For the history, `chain.<stage>_<in|out|lost|dropped>` (hyphens as `_`) are measurements summed over the running pipelines.
- **Constellation:** the existing `pipelines.constellation` channel is the feed: at most 1 024 points, every 200 ms, `Latest`, nothing copied without a subscriber. Task
  413 extends it to other demodulators with the same message; until then they are `notImplemented`. **Eye diagram:** no data today. Channel `pipelines.eye` under the same
  rules: at most 64 traces of 32 points as `i8`. If a demodulator cannot give it, the option is `unsupported`.
- **Spectrum:** the existing `spectrum.frames` channel, unchanged. A widget never connects or tunes a receiver. Like the symbols, the frames are
  followed only while the widget is on the screen and the page is neither hidden nor paused: the station runs the FFT only for a follower.

### 6. Menu

- `frontend/src/app/modules.ts` stays the only list of modules: route, permission, mode, state, icon. **No route is added, renamed or moved.**
- A menu variant is `{id, groups, placement, order, labels, top, tabs, sections}`. `placement` is typed over every `ModuleId`, so a new
  module without a place in a variant is a type error. `sections` says whether *Pinned* and *Recent* are shown and where.
- Variants: `story` (from mockup D, the default), `analytics` (B), `mission` (A), `signal` (C) and `classic` (the menu of today, with its groups, names, collapse and 880 px drawer).
  Contents: [dashboard-styles.md](../../frontend/dashboard-styles.md#menu-variants).
- Permission and mode rules apply before the variant: it can never show an item the registry hides. A module with `inMenu: false` (viewer, comparison,
  enhancement) has no item in any variant, although some mockups list them: each works on an image chosen before (tasks 172 and 271).
- **Names.** Module names are the same in every language (ADR-001, which since 2026-12-24 translates the short menu labels). The new variants use shorter *menu labels* (*Gallery*, *Receivers*); as amended on 2026-12-24 (ADR-001) they are translated
  like the group names (task 426). The page title keeps the module name, and the palette finds both. *Amended 2026-12-24 (owner order: the page and the menu equal to the mockup):* the breadcrumb of the new variants uses the menu labels and the group; `classic` keeps the module names.
- **Command palette:** Ctrl+K (Cmd+K) and a visible button, in every variant. It lists the pages the user may open, sections of Configuration, metrics (opens the
  *All metrics* entry) and real actions only: theme, dashboard style, menu variant, edit dashboard, sign out. An advanced page appears in the Simple mode with its *Advanced*
  mark. Nothing that changes reception is an action of the palette.
- **Interface mode.** As amended on 2026-12-24, ADR-026 allows the two-state *Simple / Advanced* switch of the mockups in the menu as well as in
  *Configuration → General*; both are bound to the same stored preference. In the Simple mode the menu also shows the number of hidden screens.
- **Pins** come from the preferences (default: the pins of the variant). **Recent:** the last 8 pages in the browser, 4 shown. **Breadcrumb:** group, parent, page, from the registry and the variant; on a phone the two ends.

| Device class | New variants | `classic` |
|---|---|---|
| `pc` | Side menu, collapsible to icons with tooltips (remembered per user) | As today |
| `tablet` | Icon rail; a group button opens the menu over the page; closes on a route change, an outside tap and Escape | Drawer below 880 px, side menu above |
| `phone` | Bar at the bottom with four items and *More*. *More* opens a sheet with pins, recent pages, the whole tree and the palette; the header button opens the slide-over menu | Drawer |

- The bar starts with Dashboard. The other three items are the `tabs` of the variant until the user changes the pins; then the first three pins that the
  user may open, completed from `tabs`. Safe-area insets are respected. The full-screen *Point* and *Signal* modes
  (ADR-038 decision 9) hide the bar and the rail.
- An open overlay adds one history entry, so the back gesture closes it. Focus goes into the overlay and returns to the control that opened it.

### 7. Health score

One figure for *is the station well*, always labelled **estimate**, with a panel that shows each part. **Proposed** formula, over the last hour, for the selected pipeline:

`score = max(0, 100 − loss − lock − margin − sync − computer)`

| Part | Points taken | Input |
|---|---|---|
| `loss` | `min(40, 1.2 × L)` | `L` = lost ÷ (received + lost) × 100, from the increases of `pipeline.packets_*` |
| `lock` | `20 × (1 − share of the samples locked)` | `pipeline.locked` |
| `margin` | `min(20, 2.2 × max(0, 9 − M))` | `M` = mean of `pipeline.mer_db` in dB |
| `sync` | `min(10, 1.6 × losses per hour)` | Increase of `pipeline.sync_losses` |
| `computer` | `min(10, 4 per warning + 10 per error)` | Threshold state of processor, memory, temperature and storage |

- *Good* from 85, *Fair* from 50, *Poor* below. Points are rounded for each part and the parts add up to what is shown.
- There is **no score** (a dash and the reason) without a running pipeline, or while `loss` or `lock` has no data. Another missing part takes no points and is listed as *not
  counted*. The 9 dB reference is for GOES HRIT, the only pipeline that publishes `mer_db`; a pipeline without a reference has `margin` *not counted*.
- `pipeline.*` are sums over the pipelines: with more than one running, the panel says that the score is for all of them.
- The interface computes it from the series. It raises no alert and controls nothing.

### 8. Budgets, accessibility and tests

**Budgets (proposed;** measured by tasks 406, 409 and 417; a miss is reported, not hidden**).** Reference, build of 2026-12-24: entry script 652 kB and chart chunk 23 kB, compressed.

| Item | Budget |
|---|---|
| Entry script growth, tasks 407 to 416 together | 40 kB compressed |
| Engine and base widgets, a separate chunk | 90 kB compressed |
| One style definition with its own widgets | 25 kB compressed |
| Default dashboard drawn, mid-range phone on the local network, cached files | 2 s |
| Work for one live update, page of 16 widgets | 8 ms on a PC, 16 ms on a phone |
| Metrics store | 12 MiB of memory; sampling 0.5 % of one core on a Pi 4 and 1 % on a Pi 3 |
| History answer, 7 series over 7 days | 50 ms on a Pi 4, 150 ms on a Pi 3 |
| One open dashboard, on the station | 2 % of one core on a Pi 4, 5 % on a Pi 3; no increase of any loss counter |
| Disk writes of the metrics store | 10 MB a day at the default interval |

**Accessibility.** WCAG 2.1 AA in both themes. Move and resize also work without dragging: the handle takes focus, arrows move or resize by one cell, Enter
confirms, Escape cancels, each change is announced, and there are *Move earlier* and *Move later* buttons. Every chart has a text summary and a table of its data. Series differ by dash or label, not only by colour.
`prefers-reduced-motion` removes transitions and the flow animation. Touch targets are at least 44 px. The page never scrolls sideways.

**Tests.** Pure functions (grid reducer, derivation, device class, preference merge, variant resolver, score) with unit tests; one contract test runs every registered widget with no data, no permission,
an error and both modes; one test runs every style over the three device classes; the schema and its examples are shared by the server and the interface. Real browsers and the Raspberry Pi: task 417.

**Measured (task 406, 2026-12-24).** The metrics store with the 96 series of a real station, 7 days simulated at the real cadence and with a write every 10 minutes: 10.02 MiB of memory (budget 12), sampling 0.0004 % of a core on a Pi 4 and 0.0012 % on a Pi 3 (budgets 0.5 % and 1 %), 3.65 MB written a day (budget 10), a 7-series 7-day answer in 0.3 ms on a Pi 4 and 1.1 ms on a Pi 3 (budgets 50 and 150 ms). Table and method in [swr-monitor](../../modules/swr-monitor.md#metrics-history-task-406). The dashboard-side budgets remain for 409 and 417; task 409 measured its part below.

**Measured (task 409, 2026-12-24).** Interface build (`vite build`): entry script 651.5 kB compressed against the reference 652 kB (growth about 0 of the 40 kB for tasks 407 to 416: the widgets are separate chunks); engine 8.2 kB, the base widgets 17.6 kB together (the largest: time-series 5.0, number card 2.8, all metrics 2.2, health summary 1.9, gauge 1.5) and the shared chart chunk 24.2 kB (reference 23): about 50 kB for the engine, the base widgets and the chart, against the 90 kB budget. Real binary, Edge, phone-size window (390 × 844, touch, no CPU throttling, desktop CPU): the layout of ten base widgets with the real history of a fresh station drew with no unfinished widget in well under the 2 s of the budget (the whole test step including sign-in took 10 to 13 s of which the drawing is not separable); seven time-series charts drew in 0.93 s and drew again at 7 days in 1.05 s (a generated payload of 360 points for each series, the shape the station answers for any range; the real store holds only the time since the binary started), JavaScript heap 27 MB, and no long task (over 50 ms) in 10 s of live updates (the 8 ms and 16 ms per update budgets are therefore met on this PC, not measured per update). **Not measured:** the 2 s on a real mid-range phone, and the 2 % and 5 % of a core of one open dashboard on a Pi 4 and a Pi 3: the Pi test needs the new interface on the boards (an update of the station) and a browser on another machine; it is recorded as pending in task 409.

**Measured (task 410, 2026-12-24).** Interface build: entry script 653.3 kB compressed (651.5 before the task: +1.8 kB of the 40 kB for tasks 407 to 416, the header, the appearance menu and the shared choice field), engine 8.5 kB, the three new widgets 1.6 (station story), 1.3 (reception timeline) and 0.9 kB (notices), about 3.8 kB of widgets of style D against 25 kB. Real binary, Edge, phone-size window (390 × 844, touch, desktop CPU, no throttling), the default layout of 13 widgets on a fresh station: drawn with no widget left loading in 0.8 to 1.1 s from navigation, no long task in 10 s of live updates, JS heap 20 to 21 MB. **Not measured:** the 2 s on a real mid-range phone, the work of one live update on a phone, and the 2 % (Pi 4) and 5 % (Pi 3) of one core of one open dashboard: the aarch64 binary cross-built on this PC's WSL needs GLIBC 2.43 and the boards have 2.41, and a build on the Pi 4 would load the station that runs there (the Pi 3 has 1 GB); task 417 measures it.

## Where a task text differs

This ADR prevails over the wording of the task files (AGENTS.md §3).

| Task | Its text | Decision |
|---|---|---|
| 406 | Whole-file write with rename | Daily segments with checked frames (decision 5) |
| 407 | `/api/preferences/ui`; administrator default in *General* | `/api/v1/preferences/ui`; *Configuration → Interface*, the person's choice in *General* |
| 409 | SVG charts unless a dependency is approved | `uplot` for the time-series chart, already in use |
| 413 | A new constellation feed | The feed exists; it is extended |
| 415 | A mode toggle where the mockups show it; recent pages per user | The two-state switch in the menu, allowed by the amendment of ADR-026 of 2026-12-24; recent pages in the browser, per user |

Task 407 applied decision 4 as follows: the browser copy `swr.uiPreferences` is keyed by the user **name** (the session answer carries no identifier); a copy of another name is discarded when someone signs in, and a copy that belongs to nobody (choices made signed out) is laid over the server document of the first user who signs in. The five `interface.*` defaults are enumerations of the configuration (`swr-config`), so *Configuration → Interface* needs no screen of its own.

Task 408 applied decisions 2 and 3 as follows: the engine, the registry and the edit mode are in `frontend/src/shared/widgets/` and the catalogue and the four style definitions in `frontend/src/modules/dashboard/`; `DashboardLayout` is read tolerantly (an unknown widget type, an unknown instance in a grid or a value out of range never fails the page: types are kept, the rest is repaired), a page the person never edited follows the shipped default, and an applied preset is stored as `preset`. A widget type can give its instance a title that depends on its options (`instanceTitle`). The `series` and `seriesList` option fields are text fields checked against `^[a-z][a-z0-9_.]{0,63}$` until task 409 offers a chooser from the series list. Until tasks 409 to 414 deliver their widgets, the shipped layouts of the four styles hold the blocks of the dashboard before this ADR as the first widgets (`metric-table`, `computer-health`) and every other type is registered as `notImplemented`. The engine and its edit mode load as one chunk of 7.2 kB compressed; the entry script grew about 15 kB compressed with tasks 407 and 408 together.

Task 410 was corrected on 2026-12-24 at the owner's request: the default style follows its mockup in layout, proportions and colours, and the bar of the page always has a drop-down of the four styles; a style that is not drawn yet is shown as coming soon and cannot be chosen. A stored choice of such a style is kept and the default style is drawn. Details: [Style D](../../frontend/dashboard-styles.md#style-d-widgets-and-story-task-410).

## Values proposed for the owner's review

| Value | Proposed |
|---|---|
| Interval between writes of the metrics to the SD card | 10 minutes |
| Conflict of two devices | Refused by revision, then joined key by key; the later save wins for the same key |
| Health score | The formula and the bands of decision 7 |
| Default menu of every user, those of today included | `story`; *Classic* is one choice away |
| Budgets | The table of decision 8 |
| Copies kept before a migration | 3 per database (task 404; listed here only for the review) |

Questions with no effect on the start of the work, answered on 2026-12-24 (see below): the quality history moves to the memory-first store (task 423); the menu labels
are translated (amendment of ADR-001, task 426); the menu may hold the two-state switch (amendment of ADR-026).

## Owner decisions 2026-12-24

The owner approved, on 2026-12-24, three of the values above (no longer *proposed*) and answered the open questions:

- The menu variant `story` is the default for every user, those of today included; *Classic* is one choice away.
- The metrics are written to the SD card every 10 minutes (`flushMinutes` 10) and kept for 7 days (`keepDays` 7).
- The retention and the switching off of the backup before a migration (task 404) stay an environment variable; no configuration field.
- The quality history of task 226 is memory first, with the files of this store (task 423, done); the SNR and RSSI series are collected (task 424); the series cap and the
  choice of the kept series are task 425; the short menu labels are translated (ADR-001 amendment, task 426); the menu may hold the
  two-state Simple / Advanced switch (ADR-026 amendment).

## Consequences

- One engine, one catalogue and one menu renderer to test, times four definitions and five variants.
- The dashboard of today is replaced; each of its blocks remains as a widget.
- The station gains a table, a directory, two history resources, one preference resource and two channels; no permission and no dependency.
- Task 383 is replaced: its series by 406, its cards by 409.
- A person's dashboard follows them to every device; the interface mode and the collection layout do not.

## Alternatives considered

- **Four dashboards.** Fastest for the first, four times the work for each later change.
- **Themes made only of colours.** The mockups differ in content and order, not only in look.
- **Preferences in `auth.sqlite`.** A foreign key to the user for free, but out of the default backup and mixed with credentials.
- **Preferences only in the browser**, as ADR-038 does. Does not follow the person, which the owner asked for.
- **The quality history as the source of every chart.** One store, but one-minute steps, reception series only and a database write each minute.
- **A grid library.** Keyboard and touch editing would still have to be written, for tens of kilobytes more.

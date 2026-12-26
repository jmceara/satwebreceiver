# Components

Catalog of the reusable components, ported from the reference theme as React components on top of
CSS classes ([ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)). The
"Status" column is updated when the component is implemented; a component marked Planned does not
exist yet. Implemented components live in `frontend/src/components/` ([frontend.md](../modules/frontend.md#design-system)).

| Component | Source classes | Use | Status |
|---|---|---|---|
| Shell | `app-shell`, `app-main`, `app-content` | Menu + content structure | Implemented (task 021): `Shell`, with the menu slot, the drawer below 880 px and the collapsed-width support |
| Rail | `rail`, `nav-group`, `nav-link`, `rail-foot` | Side menu | Implemented (task 022): `Rail`, `NavGroup`, `NavLink`, `RailFooter` |
| Topbar and breadcrumb | `topbar`, `crumbs` | Top bar | Implemented (task 021): `TopBar`, `Breadcrumb` |
| Page header | `page-header` | Title, subtitle, and actions | Implemented (task 021): `PageHeader` |
| Card | `card`, `card-header`, `card-body`, `card-footer` | Group content | Implemented (task 020): `Card`, `CardHeader`, `CardBody`, `CardFooter` |
| Buttons | `button button-primary\|secondary\|ghost\|success\|danger\|danger-solid\|outline`, `button-small\|large`, `icon-button` | Actions | Implemented (task 020): `Button`, `IconButton` |
| Field | `field`, `field-label`, `input`, `field-help`, `field-error`, `form-grid` | Forms | Implemented (task 020): `Field`, `FormGrid`, `Input`, `Select`, `Textarea`; `Field` `group` renders a `fieldset` named by its `legend` for a group of controls (task 203) |
| Structured editors | `structured-editor`, `structured-rows`, `structured-row`, `structured-pair`, `structured-detail`, `frequency-input` | Lists, key/value tables and frequencies without typing code ([ADR-018](../architecture/decisions/ADR-018-no-code-in-the-interface.md)) | Implemented (task 203): `ListEditor`, `KeyValueTable`, `FrequencyInput` ([below](#structured-editors)) |
| Switch | `switch` | On/off (AGC, Bias-T) | Implemented (task 020): `Switch` |
| Badge and chip | `badge`, `chip` | States and markings | Implemented (task 020): `Badge`, `Chip` |
| Alert | `alert info\|success\|attention\|error` | Inline notice | Implemented (task 020): `Alert` |
| Toast | `toast-stack`, `toast` | Action confirmation, transient error | Implemented (task 026): `ToastProvider`, `useToast` |
| Modal and confirmation | `modal`, `modal-backdrop`, `confirm-*` | Create/edit; confirm destructive action | Implemented (task 020): `Modal`, `ConfirmDialog` |
| Side panel | `side-panel`, `side-panel-backdrop`, `side-panel-close` | The item of a collection screen over its table (style *table-panel*, [layout-styles.md](layout-styles.md#the-four-styles)) | Implemented (task 331): `SidePanel` (`shared/collection/`) |
| Tabs | `tabs`, `tab`, `section-nav` | Sections of a screen (e.g., Configuration) | Implemented (task 020): `Tabs`, `TabPanel`, `SectionNav` (task 258: below 720 px the menu wraps into rows, its items never shrink) |
| Stat tile | `stats`, `stat` | Dashboard numbers | Implemented (task 023): `StatTile`, `StatGrid` |
| Meter | `meter`, `meter-head`, `meter-track`, `meter-fill`, `meter-detail` | CPU, memory, temperature usage | Implemented (task 032): `Meter`, `meterLevel` |
| Data table | `table`, `table-toolbar`, `table-search`, `pager` | Listings (history, logs, images) | Planned (Phase 3) |
| Empty state | `empty-state` | List with no items; `Not Implemented` module | Implemented (task 026): `EmptyState` |
| State badge | `badge`, `state-badge`, `state-reason` | The eight standard states | Implemented (task 026): `StateBadge` |
| Loading indicator | `loading-area`, `spinner` | Content area while data loads | Implemented (task 026): `LoadingIndicator` |
| Error block and boundary | `alert error`, `error-block-*` | Failed request; unexpected rendering failure | Implemented (task 026): `ErrorBlock`, `ErrorBoundary` |
| Value | `value`, `value-unit`, `value-mark` | Real-time and operational values | Implemented (task 026): `Value` |
| Connection indicator | `connection` | Top bar: connected, reconnecting, disconnected | Implemented (task 026): `ConnectionIndicator` |
| Alert indicator | `alert-indicator` | Top bar, before the connection indicator: how many active alerts wait for an acknowledgment and the highest severity among them, a link to Alerts; live over `alerts.events`; absent without `alerts.view` | Implemented (task 316): `AlertIndicator` |
| Sign-in screen | `session-screen`, `session-panel`, `session-form` | Shown instead of the shell while authentication is active and nobody is signed in | Implemented (task 116): `SignInScreen`, built from `Field`, `Input`, `Button` and `Alert` ([navigation.md](navigation.md#sign-in-gate)) |
| Loading picture | `picture-loading`, `picture-loading-text` | In the place of a picture until it arrives: *Loading N%*; asked again while the station makes it, never another picture meanwhile | `ProgressPicture` (gallery, latest images, station story, Simple mode, public gallery) |
| Account item | `account`, `account-row`, `sign-out` | Rail footer: signed-in user, role, sign out | Implemented (task 116): `AccountItem`, in `RailFooter` |
| Icon | Stroke SVG, 24×24, `stroke: currentColor` | Menu and buttons | Implemented (task 020): `Icon` (with `lucide-react`) |

## Rules

- **Buttons:** one primary action per context (`button-primary`). A destructive action uses
  `button-danger` and goes through confirmation. An icon-only button carries `aria-label` and
  `title`.
- **Forms:** label above the field; help below; error per field, next to the field; validation
  before saving; a field that requires a restart or affects the reception in progress is flagged.
- **Tables:** always inside a card; server-side pagination and sorting; horizontal scrolling inside
  the card; per-row actions on the right; explicit empty state.
- **Modals:** fixed header and footer, scrollable body; they close only by explicit action (close,
  cancel, primary action) — clicking outside and Esc do not close them, so that edits are not lost.
- **Side panel:** follows the focus rules of `Modal` (focus moves in and stays inside with Tab and Shift+Tab, the rest of the page is
  inert, the dialog has an accessible name) but, because the item it shows is also an address, it closes with its X, Escape and a press on
  the dimmed backdrop; the caller closes it by the route, so the unsaved-changes prompt runs first, and returns the focus to the row.
- **Notifications:** toast for the result of an operator action; inline alert for a persistent
  condition of the screen; operational events of the station go to the Logs module, not to toasts.
- **Real-time data:** a missing value appears as "—", never as zero; an estimated or demonstration
  value carries a visible marking. The `Value` component implements it ([below](#values)).

## Structured editors

Task 203, `src/components/` (styles in `styles/components/structured.css`). Texts come from the caller;
the rules of the values stay the server's.

- **`ListEditor`** — one input per item (accessible name per row from `itemLabel`), a remove button per
  row and an add button disabled at `maxItems`. The new row takes the focus; after a removal the focus
  goes to the row that took its place, the previous one, or the add button. `errors` puts a message on a
  row (`aria-invalid` and `aria-describedby` on its input).
- **`KeyValueTable<V>`** — a key control (`select` of choices, `text`, or `custom`, for example two
  dependent selects), a value control drawn by `renderValue`, an optional `detail` line (unit, range,
  default) and a remove button per row. A key used by another row is disabled in the select and, when
  typed, reported on the row with `duplicateText`; the add button is disabled at `maxItems` or when every
  choice is used. `valueForKey` gives the value of a row whose key changed. Rows stack below 560 px.
- **`FrequencyInput`** — a decimal value with a unit select (MHz, kHz) given to the caller as a whole
  number of hertz (`parseFrequency`, exact, `.` or `,` as separator, at most 6 or 3 decimals);
  `formatFrequency` shows a value without trailing zeros; a value set by the caller replaces the text.

## SDR device editor

Task 205, `src/modules/sdr/` and `src/modules/configuration/` (styles in `styles/components/sdr.css`). The editor
of `sdr.devices` (ADR-018) holds no device logic: the forms are generated from the capabilities of
[`GET /api/v1/sdr/devices/{id}/capabilities`](../modules/swr-api.md#sdr-devices) and the server validates the section.

- **`useSdrDevices`** — the list (`GET /api/v1/sdr/devices` on entry, the `sdr.devices` channel while connected, the
  answer of a rescan) and `refresh()`, with `refreshing` and the `outcome` of the last Refresh (`done`, `refused` for
  `api.rescan_in_progress` and `api.rescan_rate_limited`, `failed`).
- **`SdrDeviceList`** — **written for reuse by the SDR Manager (task 160)**: cards of the devices it is given (driver,
  model, masked serial, standard state badge, owner pipeline, *Simulated* and *Configured* badges), the Refresh button
  (disabled with a progress indicator while it runs) and its result or refusal, the empty state with the checks
  (cable, driver, permissions per platform, the user guide) and an `actions` slot per card. `DeviceStateBadge` shows
  `Disconnected` for a configured device that is not detected.
- **SDR Manager (task 160)** — `frontend/src/modules/sdr-manager/`: `SdrManagerPage` (the list of `SdrDeviceList` with the per-card actions *Details*, *Connect* and *Disconnect*), `DeviceDetail` (status card, capabilities card, controls) and `ControlsCard`. The controls are generated from the capabilities the driver reported: frequency, sample rate, bandwidth, gain stages, AGC and Bias-T. A feature the receiver lacks is shown as `Unsupported` (never hidden, never simulated); a setting the unit cannot change while it receives is disabled with the reason; a receiver a pipeline owns is locked and names the pipeline. The Bias-T switch asks for a confirmation (`ConfirmDialog`) before it is sent and is switched off without one. The screen sends only the fields that changed (`controlDraft.ts`), except for a receiver that was never configured, whose first request carries the frequency, the sample rate and the gain together. Gain and AGC reuse `GainControls` and `AgcControl` of the configuration form, so the two screens present them alike.
- **`ReceiverDialog`** (`configuration/ReceiverDialog.tsx`; task 295, [ADR-035](../architecture/decisions/ADR-035-sub-records-edited-in-dialogs.md);
  the list of `ReceiversEditor` was removed in task 328) — the dialog of *Add a remote receiver* of the Receivers screen
  (SDR Manager): the *Connection* of a remote source (`RemoteConnectionFields`: name, identifier while new, protocol,
  address, the protocol's option, the times and the reconnection under *More connection options*, the no-encryption
  warning), saved from the dialog through `saveItem`. The settings of an existing receiver are edited in its *Settings*
  section (`sdr-manager/receiverSettings.ts`), not in this dialog; the branch of the dialog that edited an existing device
  is no longer reached. `remoteDeviceId` is the device identifier of a source (`<protocol>:net:<id>`). Configuration → SDR
  no longer lists receivers: `SectionForm` shows one sentence and a link to the SDR Manager (`ReceiversMoved`) where the
  receiver editors were, and keeps `devices`, `remoteSources` and `playbackFiles` as stored when the section is saved.
- **`ItemDialog` and `saveItem`** (task 295, `ItemDialog.tsx`, `itemSave.ts`; reused by task 297) — the dialog of one
  item: *Cancel* discards, *Save* calls `saveItem(changes)` from `SectionForm`, which sends the section **as stored**
  with only the dialog's options replaced (an unsaved edit of the page is not sent), validates first, asks the
  reception confirmation when a changed option affects the reception, and answers with the server's problems by option
  and path (`details`) for the dialog to place on its controls, or one message. The dialog closes on success.
- **`SdrDeviceForm`** — startup and reconnection options, then the receiver settings generated from the
  capabilities: a select for a list of values and a number for ranges (the accepted values in the help), a slider and
  a number for a stepped range, the gain as a preset, one overall value or one control per stage, the AGC as a switch
  (one mode) or a select, the model's own settings from their descriptors, and the Bias-T switch with a confirmation
  dialog. Every option the receiver does not have shows an `Unsupported` badge. A **sample format the receiver fixes**
  (its capabilities list one) is shown as a fact, never as a select (`formatNote`: a remote receiver streams the
  format of its connection); `receiverFooter` shows the network use of a remote receiver under its settings.
  **Help and recommendations** (task 296, `receiverAdvice.ts`): every receiver field says what it is (frequency,
  sample rate, bandwidth, format, gain, Bias-T). Given `needs` (Configuration → SDR only), the sample rate shows what
  the receptions that use the receiver need (the largest `hardwareRequirements.minSampleRate` of their plugins,
  `pipelines.instances` by `source.device`), the **suggested** rate (the smallest the receiver accepts at or above it,
  marked *(suggested)* in the list, with *Use the suggested value*), a warning below the need or when no accepted rate
  meets it, and *No reception uses this receiver yet* otherwise; the bandwidth adds `minBandwidthHz`. Nothing is
  suggested without a declared requirement. The network format of a remote receiver gives the Mbit/s of 8-bit and
  16-bit at the chosen rate, and the estimate the advice to choose the lowest rate and format that meet the receptions. A value the receiver does not accept
  is held as unreadable and blocks the save (`incompleteDevice`); the problems of the server are placed on the control
  by their path (`<id>.settings.gain`, `<id>.reconnect.maxIntervalMs`).
- **`GainControls` and `AgcControl`** (exported by `SdrDeviceForm`, reused by the `GainCard` of the Spectrum Analyzer,
  task 054) — the capability-driven gain and AGC controls. The card keeps a draft of the applied gain, sends it
  after 300 ms without change (`SdrSettingsRequest.gain` / `agc`), takes the answer's status as the new value, shows
  the refusal of the command, disables the controls while a pipeline owns the device or the receiver does not accept
  gain changes while streaming, and adds the clipping suggestion.
- **`ReceptionDialog` and `PipelineInstanceForm`** (task 207; the table editor of Configuration → Pipelines was replaced
  by the Pipeline Manager in task 330, [layout-styles.md](layout-styles.md#pipeline-manager-task-330)) — the guided form
  of a new reception in its dialog (task 297, ADR-035: `ReceptionDialog` with `ItemDialog`, saved from there through
  `saveItem`; *New reception* and *Duplicate* of the Pipeline Manager open it with a new row): name (an empty or repeated name is refused at once), plugin `Select`, pipeline `Select` of the
  chosen plugin, source `Select` grouped into configured receivers (with their state) and declared playback files,
  satellite `Select` limited to what the plugin supports, an autostart `Switch` and the parameters of every stage.
  Every list is read from an endpoint (`GET /api/v1/plugins`, `/plugins/{id}`, `/sdr/devices`, `/satellites`,
  `/pipelines`) and shows the loading or error state while it cannot be read; nothing about a plugin is written in
  the component. Changing the plugin clears the pipeline, the satellite and the parameters. The draft is one row per
  instance (`pipelineInstances.ts`: values given by stage and key, never a value equal to the default; stored values
  the plugin does not describe are kept); the problems of the server are placed on the control by their path
  (`<name>.source.device`); a problem at the bare `<name>` (a name the server refuses) is shown on the Name control
  (task 231).
- **`ParameterFields`** (task 074; `onReset` since task 207) — the parameter form of a stage, rendered from its
  descriptors. Given `onReset`, a parameter that differs from its default offers *Reset to default*.
- **`RemoteSourcesEditor.tsx`** (task 283; the table became part of the receiver list in task 295) — exports
  `RemoteConnectionFields`, `useRemoteTests` and `RemoteTestResult`. `remoteSources.ts` keeps the rows, the checks of
  shape and the estimate. The network format is labelled *Format sent over the network*, apart from the receiver's. The
  bandwidth estimate (labelled *Estimate*) is computed from the sample rate chosen in the receiver settings and the
  network format (ADR-034 decision 8), never from separate inputs. The test result is shown in a status region under
  the card: what the server greets with, or the reason in plain words.
- **`RemoteFacts`, `RemoteLive`, `RemoteBadge`** (`modules/sdr/remote.tsx`, task 283) — what a remote source shows
  wherever a device is listed (the SDR Manager cards, the dashboard SDR block): the *Remote · protocol* badge, the
  address (an IPv6 literal in brackets), the state (`Connected`, `Connecting`, *Reconnecting: attempt N, next try in S s*
  with a countdown the interface runs on its own from the announced time, *Waiting*, *Not connected*, or the standard
  state of a driver the build cannot open), the last failure in plain words, the receiver behind the address and the
  warning when it changed; `RemoteLive` adds the measured data rate and the *Read only* notice of a SpyServer another
  client controls (the controls are disabled and show the server's values).
- **`PlaybackFileDialog`** (`configuration/PlaybackFileDialog.tsx`; task 206, dialogs since task 295; the table of
  `PlaybackFilesEditor` was removed in task 328) — the dialog of *Add a raw IQ file* of the Receivers screen, saved from
  there (`ItemDialog`): name (an empty or repeated name is refused at once), path typed (inside the `recordings` or
  `playback` folder of the data directory), sample format as a `Select` of the formats the server lists, sample rate
  as a whole number in samples per second, and the center frequency as a `FrequencyInput` (MHz or kHz, kept as hertz).
  Formats and limits come from the `options` of the field metadata, never from lists in the component. The settings of a
  declared file are edited in its *Settings* section (`sdr-manager/playbackSettings.ts`: one group *File* with path,
  format, sample rate and center frequency in MHz; the name is a fact; `applyPlaybackChanges` writes the changed fields
  back into the entry and `placePlaybackProblems` puts the server's `<name>.sampleRate` on its field).
- **Capabilities** are read when the form opens; when unknown and the device is free they are read from the device once
  (the probe), and the notice says whether they are live, the last known or unknown.

## Simple reception setup

Task 234 ([ADR-023](../architecture/decisions/ADR-023-simple-and-advanced-configuration.md)), `src/modules/configuration/`
(styles `simple-*` and `mode-switch` in `styles/components/sdr.css`). The default view of the reception setup; the SDR and
Pipelines editors above are the advanced mode, unchanged.

- **`receptionMode.ts`** — since task 254 only the name of the `reception` section and a deprecated `ReceptionMode` alias:
  the mode became the global interface mode ([below](#interface-mode)). The Simple mode lists *Reception* instead of
  *SDR* and *Pipelines*; the Advanced mode lists all three. A link to *SDR* or *Pipelines* opens it in the Simple mode
  under the *Advanced screen* banner. Switching never changes a setting: both modes edit `sdr.devices` and
  `pipelines.instances`.
- **`simpleSetup.ts`** — the derivation, no JSX: the satellites some available plugin supports (`satelliteChoices`), the
  receivers that cannot be chosen (`receiverBlock`: driver `Unsupported` or `Not Implemented`, not detected, in error, in
  use), the lowest supported sample rate at or above the plugin minimum (`lowestAtOrAbove`), the starting gain (the
  middle of the range; the `sensitivity` preset at level 15 when there are presets; each stage at the middle of its scale),
  the name (`generateName`: `<satellite>-<driver>`, then `-2`, `-3`), and `derive`, which returns the documents to save or
  a `Refusal` with the numbers (sample rate, bandwidth, frequency, or the stored rate or bandwidth of an already configured
  receiver). An existing entry with receiver settings is never overwritten; the Bias-T is never on unless chosen.
- **`SimpleReceptionSetup`** — the four steps (*Receiver* with `SdrDeviceList` and its standard states, *Satellite* with a
  `Select`, *Products folder*, *Summary* with the one *Bias-T* switch behind the warning of the SDR guide), then the
  receptions with their live state (`usePipelines`, the `pipelines.state` channel) and *Start*, *Stop*, *Remove*. A
  reception with a non-default parameter or a playback file says *Configured in advanced mode* and links to the advanced
  editor. Confirming saves `storage`, `sdr` (only when it changes) and `pipelines` in that order, each on the revision the
  previous save returned; a problem of the server is shown on the step its path belongs to, and the page says what was
  already saved.
- **Live states.** The Pipeline Manager follows the `pipelines.state` channel, so a reception just saved no longer says
  *Not applied yet* once the station lists it.

## Layout style

Task 323 ([ADR-038](../architecture/decisions/ADR-038-layout-styles-for-collection-screens.md), rule in
[layout-styles.md](layout-styles.md#preference)), `src/shared/layoutStyle/` and the option in
`modules/configuration/LayoutStylePicker.tsx` (styles in `styles/components/layout-style.css`).

- **`layoutStyle.ts`** — `LayoutStyleChoice` (`auto` and the four styles), the stored value (`swr.layoutStyle`, guarded
  storage access, anything else means `auto`) and `resolveLayoutStyle(choice, narrow)`.
- **`LayoutStyleProvider` / `useLayoutStyle`** — the choice, `setChoice` and the resolved `style` (`levels` up to 880 px,
  `list-detail` above, on every resize while the choice is `auto`); in `Providers` and `TestProviders`. Every shell and
  screen of the layout-style tasks reads `style` from this hook.
- **`LayoutStylePicker`** — the option *Layout of list screens* in Configuration → General, in both modes (panel
  `layoutStyle` of the registry): a radio group of buttons with `aria-checked`, a drawing and a sentence each, saved at
  once, and the line naming the style in use. Tests: `shared/layoutStyle/layoutStyle.test.tsx`,
  `modules/configuration/layoutStyle.test.tsx`.

## Collection screens: description and detail body

Task 324 ([ADR-038](../architecture/decisions/ADR-038-layout-styles-for-collection-screens.md) decisions 5–7, rules in
[layout-styles.md](layout-styles.md#screen-description)), `src/shared/collection/` (styles in
`styles/components/collection.css`).

- **`types.ts`** — `ScreenDescription`, `CollectionItem` (id, name, description, `ItemState`, tag, summary, actions, alert,
  sections), `ItemSection` (id, label, blocks) and the six block kinds: `text`, `facts` (rows with mono value, unit and
  note; optional flow), `settings` (groups of fields: switch, choice, number with unit, text; `save` is the `SaveItem` of
  `modules/configuration/itemSave.ts`), `stages`, `chips` (unsupported drawn dashed) and `events` (newest first).
  `GroupNavigation`: `disclosure`, `list` or `single` (one group chosen by the shell).
- **`DetailBody`** — draws one section, every block kind, separated by hairlines and with no card; passes the group
  navigation and `onDirtyChange` to the settings.
- **`SettingsBody`** — the fields the interface mode shows (`modeOf`: the field's own mode or `fieldMode(key)`), a group
  with no visible field not listed, the line *N more settings are shown in Advanced mode*, the option key under the label
  in the Advanced mode, a choice with one value drawn as a fact, an advanced field with a server problem shown again; the
  save bar (*No unsaved changes* / *N unsaved changes*, *Discard*, *Save*) sends only the changed options, puts the
  problems of `ItemSaveResult.details` on their fields (by option name or key) and the message above the bar; a declined
  confirmation keeps the edits. `onDirtyChange` tells the shell when edits exist.
- **`StateMark`** — tone and shape of each standard state (`STATE_MARKS`, a different icon per state), with the exact
  state word and reason when asked, otherwise the state name as the accessible name.
- **`ItemAlert`** — the item alert (`Alert`) with its optional link to another item's address.
- **Test helper** — `test/collection.tsx` (`renderDescription`, `DescriptionView`: every item and section through the
  detail body, no style) and the fixture `test/collectionFixtures.tsx` (every kind and the Simple/Advanced fields). Tests:
  `shared/collection/detailBody.test.tsx`.
- **`CollectionScreen`** (task 325) — the host: page header, the empty state of the description, the route
  (`resolveRoute`, `collectionPath`), the shell of the resolved style (only `ListDetailShell` yet; any other style
  falls back to it), the *not found* state with *Show the list*, and the unsaved-changes dialog (`useBlocker`, so it
  needs a data router).
- **`ListDetailShell`** — one surface: filter field, rows as buttons (state mark, name, description, reason, state
  word; the chosen one with `aria-current`), the count; on the right `ItemHeader` (name, state, tag, description,
  actions, alert), the section tabs (`Tabs`, a real tablist) and the section; an item's `pending` content replaces
  the tabs while its detail is read. Below 880 px the list stacks above the detail. Tests:
  `shared/collection/collectionScreen.test.tsx`; helper `renderDescriptionInStyle` / `renderCollectionScreen` in
  `test/collection.tsx` (a style chosen by hand, a start address, the router returned).

## Interface mode

Task 254 ([ADR-026](../architecture/decisions/ADR-026-global-interface-mode.md), rule and classification in
[simple-forms.md](simple-forms.md)), `src/shared/interfaceMode/` (styles `advanced-banner` and `advanced-hint` in
`styles/components/sdr.css`).

- **`interfaceMode.ts`** — `InterfaceMode` (`simple`, `advanced`), the stored value (`swr.interfaceMode`; the former
  `swr.receptionMode` is moved to it on the first read), `shownIn(current, of)`. Every storage access is guarded: blocked
  storage leaves the Simple mode and a choice lasts for the page.
- **`InterfaceModeProvider` / `useInterfaceMode`** — the mode and `setMode` for the whole application, in `Providers`
  (and in `TestProviders`, whose `mode` prop starts a test in a mode). Outside the provider the hook keeps its own state.
- **`registry.ts`** — `MODULE_MODES`, `SECTION_MODES`, `FIELD_MODES`, `PANEL_MODES` and the helpers `sectionShown`,
  `fieldShown` and `panelShown`: the only place that knows what is advanced.
- **`ModeGate`** — wraps every route (`app/routes.tsx`): an advanced module opened in the Simple mode is shown under
  **`AdvancedScreenBanner`** (an info `Alert` *Advanced screen* with the button *Turn on Advanced mode*).
- **`AdvancedOnly`** — a panel inside a simple screen, shown when `PANEL_MODES` says the current mode shows it (the
  registry decides, not the screen); when hidden it renders its optional `hint` (one line of help text) instead.
- **Configuration.** The *Advanced mode* `Switch` is the panel of the *Interface* section. `SectionForm` takes `shown`:
  an option it hides keeps its draft and is saved with the section (the server replaces a whole section), and is shown
  again when it has a problem. The section says how many options the Advanced mode adds (`interfaceMode.hiddenOptions`).
- **Menu.** `visibleModules(modules, granted, mode)`; a group opens by itself when a mode change adds the current page
  to it.

## Notifications

Task 026. Three channels, one per kind of message:

| Message | Channel |
|---|---|
| The result of an operator action (saved, deleted, failed) | Toast: `useToast().notify({ role, message })` |
| A persistent condition of the screen | Inline `Alert` |
| Requests refused by the rate limit of the server (task 121) | `RateLimitNotice` in the layout: one `Alert` with the seconds left, extended by further refusals, gone when the wait ends |
| An operational event of the station | The Logs module, never a toast |

- Toasts stack in the bottom-right corner (`MAX_VISIBLE_TOASTS` = 4; a new one pushes the oldest out)
  with a stripe, an icon and a role name for `info`, `success`, `attention` and `error`.
- A toast other than an error goes away after `TOAST_DURATION_MS` (6 s); an error stays until it is
  dismissed. The time stops while the pointer or the focus is on the toast. The close button and Esc
  (with focus inside the toast) dismiss it.
- Two live regions exist from the first render: `role="status"` (polite) for results and
  `role="alert"` (assertive) for errors. A toast never takes focus.

## Loading, empty and error patterns

- **Loading:** `LoadingIndicator` fills the content area (minimum height 160 px, so the layout does not
  jump) and shows the spinner and text only after `LOADING_DELAY_MS` (300 ms); a faster answer shows
  nothing. It is `role="status"` with `aria-busy`.
- **Empty:** `EmptyState` (icon, title, one sentence, optional action and badge) for a list with no
  items and for a module that does not exist yet.
- **Error:** `ErrorBlock` shows the translated message, the request identifier and a retry button.
  `ErrorBoundary` wraps the page outlet of the shell: an unexpected rendering failure shows a recovery
  message and "Reload this screen", the menu and top bar keep working, and the failure goes to the
  browser console only. Navigation clears it.
- **Data request helper:** `useRequest(load)` (`src/api/useRequest.ts`) returns `loading`, `success`
  or `error` with the last data kept, `reload()`, and cancels the request when the screen is left or
  the request is superseded; a cancelled request never changes the state. `load` must be stable.

## Standard state badge

`StateBadge` accepts only the eight standard states ([navigation.md](navigation.md#standard-states)),
always with the exact English name as text (never translated or abbreviated). The type requires a
`reason` for `Warning` and `Error` and forbids it for the others. `Initializing` has an activity icon;
`Not Implemented` has a dashed border. The text of a reason comes from `presentStateReason`.

## Values

`Value` presents an operational value: mono font; numbers formatted for the language; the unit written
next to the number; "—" with the accessible name "No value available" when the value is `null` or
`undefined` (zero is shown as zero); marks for `estimated`, `demo` and `stale`.

## Connection status

`ConnectionProvider` is the single source of truth: it starts the shared WebSocket connection and
publishes `{ status, stale }` through `useConnection()`; screens never inspect the socket. It connects
only while the session allows it (`connectionKey`: authentication not active, or a signed-in user with
no password change due) and opens a new connection when the user changes. The client reconnects with
bounded backoff and jitter; on close code 4401 (session ended) it stops and reports the end of the
session, which shows the sign-in screen; on 4402 (session renewed) it reconnects at once (task 120,
[websocket-security.md](../security/websocket-security.md#close-codes)).

| Client state | Indicator | Real-time values |
|---|---|---|
| `open` | Connected | Current |
| `connecting` (first attempt) | Reconnecting | Current |
| `reconnecting` | Reconnecting | Stale |
| `closed` | Disconnected | Stale |

The indicator is in the top bar with an icon and text; below 560 px the text is visually hidden but
stays in the accessible name. Stale values carry the mark "outdated".

## Error presentation

`presentApiError(error, translator)` (`src/api/present.ts`) is the only way an error reaches the
screen:

1. The text of the code, `errors.<code>`; then the text of the class, `errorClasses.<class>`; then the
   English `message` sent by the backend (only when it is a backend error and no key exists); then
   `errors.unknown`.
2. A network failure, a timeout and a server error have distinct texts (`errors.client.network_error`,
   `errors.client.timeout`, `errors.api.internal_error`). The messages of the client's own errors are
   developer text and are never shown.
3. Validation problems are returned per field (`fields[field]`, the first problem of each field) for
   the form to show next to the control.
4. The request identifier is shown (`Request ID: …`) so the operator can find the entry in the log.
5. Causes, stacks, status lines and exception texts are never displayed.

## Spectrum plot (task 049)

`SpectrumCanvas` (`src/components/SpectrumCanvas.tsx`, geometry and drawing in `spectrumPlot.ts`) is the first of
the new components. Like the others it has no text of its own: the accessible label, the unit names and the
number formatter come from the caller.

- **Two stacked canvases.** The axes layer (background, grid, power and frequency labels, center marker, border)
  is redrawn only when the size, the pixel ratio, the power scale, the frequency window, the language or the theme
  change; the trace layer (a polyline over the bins with a translucent fill) is redrawn when a new frame is
  there. The pair has `role="img"` and the label of the caller.
- **Pacing.** Drawing is decoupled from arrival: the component reads the *latest* frame from a ref in a
  `requestAnimationFrame` loop and draws it only if it is not the one already drawn, so frames that arrive faster
  than the display are skipped and nothing is queued. A hidden page gets no animation frames. The trace loop walks
  the bins once with no allocation; the axes layer formats its labels only when it is redrawn.
- **Axes.** Frequency: the window is the center of the device plus or minus half the span (the frame carries
  both), ticks at 1, 2 or 5 times a power of ten, labels in megahertz with the decimals the step needs. Power:
  dBFS with an adjustable reference (the level at the top) and range. Bin `i` of a frame is drawn at the middle of
  the FFT bins it stands for, so the DC bin of an unreduced frame is exactly on the center line.
- **Colors** come from the `--spectrum-*` tokens ([design-system.md](design-system.md#spectrum-and-signal-tokens)),
  read from the computed style and read again when `data-theme` or the system color scheme changes.
- **Signal states are never color alone**: the possible-overload warning is a badge and an alert with text, and the
  peak level is also written in the readout.

**Desktop-receiver drawing (task 276).** The loop now takes the newest frame as the target of a `TraceSmoother`
(`spectrumSmoothing.ts`: per bin, an exponential approach with the attack time constant when the level rises and the
decay one when it falls, at the display rate; a frame of another center, span or bin count replaces the trace at
once; settled, it asks for no redraw) and draws `smoother.levels`. `drawTrace` takes a `LevelTrace` and the window
shown, fills under the line with a vertical gradient (`fillTop` to `fillBottom`) and keeps levels far below the plot
just under its edge. Colors come from `spectrumPalette.ts`: the receiver scheme (fixed dark colors, the default),
the theme scheme (the `--spectrum-*` tokens) or the operator's colors (`#rrggbb`, the fill faded by alpha).
`PlotView` (`plotView.ts`) is the frequency view shared with the waterfall: a zoom and a pan, mutable and read by
the drawing loops, so a drag repaints at the display rate without rendering React; `viewWindow` moves the receiver
window by the pan, then zooms it. The level scale is an optional control (`onScaleChange`): a `role="slider"`
element over the left margin, dragged for the reference level, wheeled (non-passive listener) for the range, arrow
and page keys for both; `clampScale` keeps both inside their limits. The canvas carries `role="img"` itself, so
the slider is not inside an image.

### Peak hold (task 051)

- `modules/spectrum/peakHold.ts`: `PeakHold` keeps the maximum level per bin (dBFS) of the received bins; it resets
  itself when the center, span or bin count of a frame differs, and on `reset()`. Decay (0, 1, 3 or 10 dB/s) lowers
  the held level by the rate times the capture time elapsed between frames. `findPeaks` returns the strongest local
  maxima at least 10 dB above the noise floor estimate (median level), at least 2 % of the bins apart.
- `PeakHoldCard` (switch, decay, reset, table of five peaks refreshed twice a second) and the `peak` prop of
  `SpectrumCanvas`, drawn by `drawPeakTrace` on the trace layer and redrawn when the trace `version` changes.
  Frames are folded in only while the switch is on. The table gives the same information as the line (not color
  alone).

### Markers (task 053)

- `modules/spectrum/markers.ts`: pure functions: `snapFrequency` / `nearestBin` (to the center of a bin of the
  latest frame), `moveByBins`, `levelAt`, `markerDelta` (B minus A), `placeMarker` (A, then B, then the nearer one
  moves), `peakForMarker` (strongest, next or previous peak by frequency, on `findPeaks` with the Peak Hold
  parameters) and `parseStoredMarkers`.
- `MarkerOverlay`: DOM layer in the plot area (same margins as the plots) over the spectrum and over the waterfall,
  both fed by the one marker state (`useMarkers`, persisted in `localStorage` as a convenience only). A click places
  or moves a marker, a handle can be dragged, and a focused handle takes the arrow keys (Shift: ten bins) and Delete.
  The window it positions by is read five times a second from the plot (frame or fallback window; the
  waterfall's includes its zoom).
- `MarkersCard`: table of frequency and level per marker, the delta row, marker to peak buttons, "place at center"
  (keyboard path) and the profile markers table. Level is read from the latest frame, so it follows the live
  trace; it is "Outside the span" when the marker is off the received span.
- Profile markers: `SpectrumPage` / `AnalyzerCard` show the profile selected in the Satellite Manager (`GET /api/v1/satellites`, first configured selection): one dotted,
  named marker per transmission at its effective frequency; the `profileMarkers` prop overrides it. With no
  selection the section stays hidden.

### Signal quality (task 055)

`QualityCard` selects the band to measure (between markers A and B, around a downlink of the selected satellite
profile, or around a frequency the operator types; the profile gives the frequency, so the width is the
operator's choice) and shows what the frames carry: the indicator (a badge whose text says none, weak, usable
or good), SNR, channel power, noise power and density and the occupied bandwidth, with the band measured. The
band is sent with `PUT .../signal-quality` and cleared with `DELETE`; the values come from the frame decoder
(`FrameQuality`, format version 3), not from polling. The card always carries the badge "Calculated estimate" and
says that the values are estimates from the spectrum, not hardware measurements and not a sign that a decoder
will lock. `quality.ts` holds the band rules (pure, tested). A band that cannot be measured (outside the span,
narrower than three bins) says so instead of showing numbers.

### Average (task 052)

`AverageCard` (mode select, spectra per block or time constant of the mode in force, the noise floor estimate)
changes the receiver's averaging through `PUT .../spectrum` (its own command, its own refusal alert) and hands the
answer to the screen, which shows a badge of the averaging in force and lowers the waterfall's row rate to the
published rate of a block average. The averaged trace is the trace itself: the server averages. The binary decoder
reads format versions 1 to 3 (`noiseFloorDb` is `null` in version 1, `quality` in versions 1 and 2) and the readout carries the noise floor of the
last frame, refreshed twice a second.

### Waterfall (task 050)

`WaterfallCanvas` (`src/components/WaterfallCanvas.tsx`; history, color maps and painting in `waterfallPlot.ts`) shows
the history of the spectrum frames: one row per frame, newest at the top.

- **History.** `WaterfallHistory` is a ring of fixed capacity (2 048 rows since task 276) that
  keeps the quantized bins of each frame (one byte per bin) with its center, span, scale and capture time, so memory
  is bounded by the capacity times the bins of a row. With a rate of `0` (the default since task 276) every frame is a
  row; otherwise it takes a row only when `1 / rows per second` has passed since the last. It reuses the array of the
  row it evicts and counts the rows added (`pushed`). Frames
  reach it through the listener of `useSpectrumStream`: the connection allows one spectrum subscription, so the
  spectrum and the waterfall share it, and **pause** (which releases the subscription) pauses both and keeps the
  rows.
- **Painting (scrolling since task 276).** Each row is `lineHeight` image lines (1 to 4), newest at the top; lines
  not received keep the first color of the map, so the image is whole from the first frame and never stretched. When
  only new rows came (`pushed` grew by as much as `version`), `scrollWaterfall` shifts the reused `ImageData` down and
  paints the new rows at the top; any other change (range, map, view, size, colors, a clear) repaints it from the
  history with `paintWaterfall`, so the range, map and zoom still apply to the rows already received. `paintRow`
  places each pixel by frequency (rows received at another center stay at their frequencies) and takes the strongest
  bin under a pixel when the bins outnumber the pixels.
- **Scales.** The plot area has the margins of the spectrum, so the frequency scale lines up with it (at zoom 1 the
  spectrum above and the waterfall show the same window). The time scale labels rows with the clock time of their
  capture, about every 48 pixels. The frequency zoom (1 to 16 times, with a position) is the `PlotView` shared with
  the spectrum; the axes layer fills the margins with the plot background of the chosen scheme.
- **Level range and color maps.** The lowest and highest levels (every 5 dB between -140 and 0 dBFS, at least
  10 dB apart, or the spectrum scale) bound the colors; five maps are offered: receiver, classic, viridis, heat and grayscale
  ([design-system.md](design-system.md#waterfall-color-maps)).
- **Honesty.** The row rate and history are display settings of this screen; nothing here simulates data.

## Image Gallery components (task 089)

- **`Pager`** (`components/Pager.tsx`, class `pager`): the pager of a server-side listing, previous, numbered pages and next. `pagerItems(page, count)`
  gives at most seven steps (first, last, current and neighbors) with a gap where pages are left out, and never a gap
  that hides a single page. The current page has `aria-current="page"`; the buttons have translated names.
  Nothing is shown for fewer than two pages. The page is held by the screen (the gallery keeps it in the address).
- **`ThumbnailCard`** (`components/ThumbnailCard.tsx`, classes `thumb-*`, `gallery.css`): one product of the gallery, a single link
  whose accessible name is its visible text (satellite, channel, region, time in UTC with the zone, product type and status badge with
  text). `ThumbnailImage` shows the thumbnail of `GET /api/v1/products/{id}/thumbnail` in a box of fixed proportion (no layout shift),
  lazy, decorative (`alt=""`, the text of the card says what it is). While the server answers "not ready" it asks again up to
  `THUMBNAIL_RETRIES` times every `THUMBNAIL_RETRY_DELAY_MS`, then keeps a neutral placeholder with the product type text; no image is
  ever drawn in its place. A loading skeleton (`thumb-skeleton`, no animation under `prefers-reduced-motion`), the empty state, the
  error block with a retry and the *new images* alert are the `EmptyState`, `ErrorBlock` and `Alert` of the catalog.
- **Screen** (`modules/image-gallery`): `useGallery` reads `GET /api/v1/products?media=image` and counts the notices of `products.indexed`;
  the grid is replaced only when the person reloads or changes the page. `?page=` and `?size=` (24, 48 or 96) are in the address; a page past
  the end goes to the last one. The filters, the sort and the grouping are task 092 ([Filter bar components](#filter-bar-components-task-092)).

## Filter bar components (task 092)

The filter bar pattern of the Image Gallery (`modules/image-gallery`), a table-toolbar for a listing filtered on the server; later listings
(the reception history, task 170) follow it.

- **`FilterBar`** (`FilterBar.tsx`, classes `filter-*`, `filters.css`, tokens only): a `section` named *Filters* with a panel and the chips.
  Each enumerated criterion (satellite, channel, region, product type, format, reception status) is a native `details` disclosure whose
  summary shows the name and a *n selected* badge, with a `fieldset` of checkboxes inside: label, value and the count from
  `GET /api/v1/products/facets` (the values are those of the index, never a list in the interface; the status vocabulary goes through the
  catalog). A chosen value the index no longer offers stays listed with a count of 0; at most 20 values per criterion, the rest of the boxes
  are disabled. The date range and the time-of-day range are `Field`s with native date and time inputs, labelled *(UTC)* and with the
  zone repeated in the help text; the date inputs take `min` and `max` from the facet bounds. If the facets cannot be read the bar says so and
  the chosen filters still apply.
- **Chips**: one `Chip` per value and per bound, in a list named *Active filters*; the remove button is named *Remove filter <text>*; *Clear
  all* removes every filter and returns to the first page. The chips stay visible when the panel is collapsed.
- **Collapse**: below 880 px (`DRAWER_QUERY`, `useMediaQuery`) the panel is `hidden` and a button *Filters (n)* with `aria-expanded` and
  `aria-controls` opens it; at 880 px and above the panel is always shown and there is no button.
- **`OrganizeControls`**: *Sort by* (date and time, satellite, channel, region, product type, format, reception status), *Order* (*Newest first*
  and *Oldest first* for the date, *Ascending* and *Descending* for the rest) and *Group by* (none or one of date, satellite, channel, region,
  product type, format, reception status), three selects in a `role="group"`. **`GroupedGrid`**: one `section` per run of the page with
  the same group value, an `h2` header with the value and the count of the group over the whole listing (from `groups` of the list), and its grid
  named by the header; a group that continues over a page boundary shows its header again.
- **State and requests** (`galleryView.ts`, `useGallery.ts`): the view is parsed from the address and written back ([address contract](../modules/swr-image.md#gallery-address-stable-contract)); a change of the
  filters goes to page 1 and waits `FILTER_DEBOUNCE_MS` (250 ms) for the next change before the list and the facets are asked again, a page or
  a sort is asked at once, and a new request cancels the one still running (`AbortSignal`). The last sort and grouping are kept in the browser
  (`swr.gallery.organization`); the filters are not. A result with no image says either *No images match the filters* (with *Clear all
  filters*; the bar stays) or *No images received yet* (no bar); the result count is a `role="status"` text.

## Image Viewer components (task 090)

- **`ImageViewer`** (`components/ImageViewer.tsx`, classes `viewer-*`, `viewer.css`): the single viewer component later tasks reuse. It loads
  `src` (`imageUrl(id)` of `api/products`, `GET /api/v1/products/{id}/image`) with `useImageContent`: a `fetch` with its progress (a
  `progress` element and the percentage, or an indeterminate one), the picture kept in memory (`blob:` address released when the address
  changes or the view is left), an explicit *preparing* state while the server makes a display rendition (`503 image.rendition_not_ready`,
  asked again after `Retry-After`, `PREPARING_RETRIES` times) and an **error state** with a *Try again* button that names the cause
  (rendition unavailable, not an image, not ready, other). `X-Image-Variant` says whether the file is the original or a display rendition;
  `onLoaded({ variant, width, height })` tells the screen what is on display. The picture is fitted to the area with its proportion kept
  (`max-width`/`max-height: 100%`, `object-fit: contain`, never cropped); the area behind it is the neutral token `--surface-3`, so the edges
  of an image show in both themes; the text alternative (`alt`) is built by the screen from the product information.
- **Full screen.** The button (`aria-pressed`, `aria-keyshortcuts="F"`) and the `F` key (while focus is inside the viewer, not in a field,
  not with a modifier) enter and leave. It uses the browser capability (`requestFullscreen` on the viewer) and, when the browser has none or
  refuses, **expands the viewer over the layout** (`viewer-expanded`, `role="dialog"`, `aria-modal`, the page behind does not scroll, `Tab` stays
  inside). Focus moves to the button on entering and goes back to where it was on leaving; `F`, the button, `Escape` (expanded form) and the
  browser's own key (native form) leave, so leaving never needs a pointer.
- **Extension points**: `view` (a `ViewController`, below: zoom and pan of the picture and its layers; absent = fitted, not zoomable), `tiles`,
  `preview`, `fallbackSrc` and `navigation` (task 091, below); `overlay` (a layer over the picture that moves with it) for the missing areas of task 094;
  `secondImage` (a second picture over the first, `viewer-second`) used by the comparator of task 172 (below); `toolbar` (controls beside the full-screen
  button). The export of task 095 reads the stored product, not the viewer.
- **Map layers** (task 246, user view in [image-viewer.md](../user-guide/image-viewer.md#map-layers-task-246)). `api/overlay.ts` holds the shapes, the strict guard and `getOverlay` for `GET /api/v1/products/{id}/overlay`. `MapLayersCard` (under the picture) has the three switches, the graticule step (Advanced), the credit line while a layer is on, a loading line, an error with *Try again* and the honest unavailable state (switches disabled with the translated reason: no navigation, or a derived version). `useMapOverlay` asks only when a layer is switched on and keeps the answers in memory per (set of layers, step). The lines are drawn by `MapLinesCanvas`, a `pointer-events: none` canvas the size of the stage (`ImageViewer`'s `stageOverlay` prop), redrawn once per animation frame under the **same view transform** as the picture; `mapDraw.ts` (pure) prepares the lines once per answer (a half pixel for the pixel centres, the scale of a reduced rendition, a bounding box per line) and per frame draws only the lines that meet the visible area, each layer as one path stroked twice (a halo, then the line) with a **constant width in screen pixels** (borders 1.5, 2 from zoom 2; states 1 then 1.5; graticule 1, dashed). A canvas was chosen over SVG because `vector-effect: non-scaling-stroke` is not reliable under an HTML ancestor's CSS transform. The colours are the tokens `--map-halo`, `--map-borders`, `--map-states`, `--map-grid` (one definition for both themes: the lines sit over imagery; the line and halo contrast is at least 7:1, checked by a test). The selection is in the address (`layers=borders,states,grid`, `gridStep`, defaults omitted, pushed so back and forward restore it). The `overlay` operation of the enhancement chain has its name, description, parameters and the choices of `colour` in the catalogs, and the server message that the step needs the navigation of the image is translated at the step (`problems.ts`).
- **`ProductInfoPanel`** (`modules/image-viewer/ProductInfoPanel.tsx`, classes `viewer-fact*`): the product information beside the picture, read from
  `GET /api/v1/products/{id}` (`ProductDetail`): satellite, channel, date and time (UTC with the zone, `time of reception` when the product has none),
  region, product type, format, dimensions (`px`), bit depth (`bit`), file size, the status badge and **Shown as**: *The original, as stored*, or
  *Display rendition* with the size on display and the dimensions and depth of the original. A value the product does not carry is `Value`'s "—",
  never zero. Numbers are in the mono font with their unit.
- **Screen** (`modules/image-viewer`): `?product=<id>` (32 hexadecimal characters; anything else is *Image not found* without asking the server),
  `&page=`/`&size=` only to lead back to the gallery page (`galleryLink`). *Image not found* (an `EmptyState` with a link to the gallery) is shown for
  a `404` or `image.invalid_identifier`; another failure is an `ErrorBlock` with a retry. A product that is not an image shows its information and
  says so. An incomplete or in-progress product opens with its badge and a note that the missing areas are not marked yet.

## Zoom and navigation components (task 091)

- **View transform** (`components/viewTransform.ts`, pure functions, no element, no React): a `View` is `{scale, x, y}` where `scale` is **screen pixels
  per original pixel** (1 = 100 %) and `x`, `y` the offset of the image centre from the area centre in CSS pixels. `fitScale` is
  `min(1, area / image)` (an image is never enlarged on its own); the scale is clamped between fit and `MAX_ZOOM` (8, 800 %); an axis on which the image
  is larger than the area cannot leave a gap, one that fits stays centred, so the image never leaves the area. `zoomAt(view, factor, point)` keeps the
  image point under `point` fixed; `panBy`, `fitView`, `actualView`, `sameDimensions` (the keep-view rule), `wheelFactor` (smooth for a trackpad,
  bounded), `layerTransform`. The tile helpers `levelFor` (the smallest level with at least one of its pixels per device pixel), `exceedsResolution`,
  `visibleTiles` (the tiles that meet the area and the rectangle of each, rounded outward so neighbors leave no seam) and `LruCache`.
- **`useViewTransform()`** (`components/useViewTransform.ts`): the controller (`ViewController`): view, area, the size of the original (`setImage`),
  `percent`, `atFit`, `atMax`, `zoomIn`/`zoomOut` (step 1.25), `zoomBy(factor, point)`, `panBy`, `panStep` (64 px), `fit`, `actualSize`, and the
  `keepView` and `smoothing` choices. It knows no element, so task 172 can hand **one controller to two viewers**. The owner of the controller
  (the Image Viewer screen, not the viewer) keeps it across images, which is what makes *keep the view* work: `setImage` keeps the view only when
  the switch is on, the view is not "fit" and the dimensions are equal.
- **Gestures** (`useViewGestures`): the wheel (native listener, not passive), pointer events for mouse drag, one-finger touch drag and two-finger pinch
  (zoom about the middle, pan with it). The movement is gathered and applied **once per display frame** (`requestAnimationFrame`); the stage has
  `touch-action: none`. Presses on a button or link inside the stage are ignored.
- **`ImageViewer` with `view`**: the layer is drawn at the original size (`view.image`) centred in the area and moved and scaled by the transform
  (so the percentage always refers to original pixels, whichever copy is shown), `image-rendering: pixelated` from 100 % up unless smoothing is on. The area
  is measured with a `ResizeObserver` (also in full screen). The area is a focusable group (`aria-label`) that takes the arrow keys.
  Keys (`VIEWER_KEYS`, while focus is inside the viewer and not in a field): `+`/`=`, `-`, `0` fit, `1` 100 %, arrows pan (only when zoomed and from the area itself),
  `S` smoothing, `P`/`N` through `navigation` (a `null` callback is "none": nothing happens), `F` full screen.
- **Resolution on demand** (`components/zoomTiles.tsx`): `src` is the preview (`previewUrl`, prop `preview`; `fallbackSrc` = the full image content, used when
  the preview is `image.rendition_unavailable` or never ready). When the zoom exceeds the picture on screen (`exceedsResolution`, with the device pixel ratio)
  `useTiles` asks for the manifest once; `image.rendition_not_ready` is asked again every 2 s (`TILES_RETRY_MS`) with a status note while the preview
  stays; any other refusal (an image without tiles: `image.rendition_unavailable`) or a manifest that is not the original size ends in "preview only".
  `TileCanvas` draws the visible tiles of the matching level on a canvas layer (own code, no viewer library, no dependency) at most once per frame, at most
  `TILE_CACHE_SIZE` (64) tiles in memory (LRU), nearest the centre first; tiles come from `tileUrl(id, z, x, y)` through an `Image` (`TileSource.loadTile`
  replaces it in tests); a tile that fails stays blank so the preview shows through. The canvas is decorative (`aria-hidden`).
- **`ZoomControls`** (`components/ZoomControls.tsx`, classes `viewer-zoom*`, `viewer-help*`): icon buttons with `aria-label`, `title` and `aria-keyshortcuts`
  (zoom out, zoom in, fit, 100 %), the zoom as text in an `output` (`aria-live="polite"`), two `Switch` (smooth pixels, keep the view) and the shortcut help (a
  disclosure button with `aria-expanded`; `Escape` closes it and returns the focus). Zoom controls are disabled while the original size is unknown.
- **Screen** (`modules/image-viewer`): `ListingNavigation` (previous/next `IconButton`, the place `Image n of m`, the note for an image outside the listing; after a
  move the focus returns to the button used) and `listing.ts` (`listingParams`: the filters and sort of the product list found in the address, plus
  `media=image`; `viewerSearch`: the address of another product of the listing with `page` set to the gallery page that holds it). The neighbors come from
  `GET /api/v1/products/{id}/neighbors` (an answer is used only for the product it was asked for). Moving pushes a history entry, so back and forward
  walk the images; reload keeps the image and its listing. The controller lives in the page, above the per-product component, so the view survives a move.

## New components (no equivalent in the reference)

Spectrum chart and waterfall (delivered, above), signal meter, image viewer with zoom and pan, image comparator, and
pointing indicator. They are designed in the corresponding batches, with tokens only, and recorded
on this page.

## Image Enhancement components (task 096)

Module `modules/image-enhancement`, route `/image-enhancement`, menu *Images* (icon `Sparkles`); the behaviour is in `navigation.md`, the operator view in
[image-enhancement.md](../user-guide/image-enhancement.md). All of it is tokens and the shared components (`Button`, `Alert`, `Switch`, `Select` and the state components),
44 px targets and no horizontal scroll at 360 px (`mobile-layout.spec.ts` covers the route in both themes).

- **`ImageEnhancementPage`**: reads `?product=` and the gallery parameters, loads the product and the operations (`api/enhancement.ts`), holds the chain and the view, and shows
  the standard states. A product with `derivedFrom` is enhanced like any other and the screen says it is a version, with a link to the original. *Save as a new version* is
  disabled only for an empty chain, a marked value or a save in progress: a chain that ends in a colour step is saved as a colour version (task 251); the saved result and
  `SavedVersions` name its channels (`imageEnhancement.versions.channels.3|4`, from the `channels` of the version). The page is a column of cards (`Workspace`): preview, chain
  editor, tables, save, then `SavedVersions`. When the services carry `composition` (`CompositionServices`, optional so a service that cannot compose shows the chain editor alone)
  a `Tabs` list (*Operation chain*, *RGB composition*) switches the two modes; the chain mode is unchanged and its draft is kept while the other is shown (`TabPanel`).
- **`ChainEditor`** and **`ParameterField`**: one card per step (operation select, move up/down, reset, remove) and one field per **descriptor** of the operation:
  an `integer` with `scale` and `unit` is a slider (and a number input) showing `value / scale` (20.00 %), a `boolean` a `Switch`, a `choice` a `Select`. The names
  come from i18n (`imageEnhancement.operations.<id>.name|description|parameters.<name>|choices.<param>.<value>`) and fall back to the raw identifier, so a new operation works
  before it is translated. `chain.ts` is the model: defaults from descriptors, validation that mirrors the server's, the JSON of the chain; `problems.ts` maps the server's
  `chain[<step>].parameters.<name>` fields to the step and parameter.
- **`usePreview`** and **`PreviewPanel`**: the preview is a `POST` that answers a PNG, so it uses a small `fetch` wrapper (not the JSON helper) that builds an `ApiClientError` from the
  problem body; debounce 300 ms, `AbortController` and a request counter so only the last answer is shown, `429 image.enhancement_busy` waits `Retry-After` and asks again. The
  panel shows Enhanced, Original (`/image?maxSide=`) or Side by side, and says the picture is reduced and 8-bit.
- **`SavedVersions`**: the list of `GET .../enhancements` with the chain summary, picture on demand (`.../enhancements/{id}/image`), download, *Open in viewer* and *Load chain
  into editor* (steps of operations the server does not know are left out and counted).
- **Composite** (task 247, user view in [image-enhancement.md](../user-guide/image-enhancement.md#blends-layers-and-daynight-task-247)): a third tab of the Image Enhancement screen, shown when the `composite` service is given. `api/composite.ts` holds the shapes, the guards and the requests (`CompositeServices`: catalog, resolve, save; the preview is a picture request like the others) and `sortCompositeProblems` (an `image.invalid_recipe` field such as `mode.opacity` or `mode.key.tolerance` goes to its control, `sources.<slot>` to the slot). The model is `composite.ts` (pure): the draft (the chosen built-in recipe and its edited mode), `recipeWithMode`, `sourcesOfResolution` and the browser-side checks of the mode that mirror the limits of the server. `CompositePanel` holds the requests, `CompositeSlots` the slots (*Found*, *Missing*, *Refused* with the translated reason), `CompositeModeControls` the opacity, the layer key and the twilight band, `CompositePreview` the picture (the machinery of `usePictureRequest`). A saved composite is listed by `SavedVersions` with a *Composite* badge and its parents by slot, and the viewer notice (`DerivedNotice`) lists them from `derivedFromAll`.
- **RGB composition** (task 104, user view in [image-enhancement.md](../user-guide/image-enhancement.md#rgb-composition)). `api/composition.ts` holds the shapes, the guards and the
  requests (`CompositionServices`: catalog, scan siblings, resolve, save, put/delete recipe; the preview is `postPicture`, the PNG helper `previewEnhancement` shares). The model is
  `composition.ts` (pure): `Draft` (recipe name, description, channel and steps per role, final steps), `recipeBody` (the request body, empty chains left out), `scanRecipe` (channels
  only, so a step does not ask the server to look for files again), `draftFromRecipe`, `sortCompositionProblems` (an `image.invalid_recipe` field such as `roles.red.chain[1].parameters.gamma`
  or `finish[0]` becomes `chain[1].parameters.gamma` / `chain[0]` for the editor of that stage; `roles.<role>.channel` and `sources.<role>` go to the role; the rest to the recipe),
  the stable codes of the reasons (`source_incomplete`, `time_apart`, ... translated by `reasons.ts`; the sentence of the server for an unknown code) and `recipeIdFromName`.
  `CompositionPanel` holds the requests (catalog, siblings, resolution keyed on the three channels) and the save; `RecipeCard` the choice, name, description, save/replace
  (`ConfirmDialog`) and delete of recipes; `CompositionRoles` the three role sections (channel `Select` listing the originals of the scan, the status *Found*/*Missing*/*Refused*, the
  steps behind a disclosure that opens by itself when the server marks a step) and the final steps, both through `ChainEditor` with `allowedOperations` and its optional `labels`;
  `CompositionPreview` the picture. The preview uses `usePictureRequest` (the machinery of `usePreview`, now shared: debounce, `AbortController`, request counter, busy wait). The
  editor stays in `Workspace` so *Load recipe into editor* of `SavedVersions` can fill it. Examples have translated titles and notes (`imageEnhancement.composition.examples.<id>`), the server's text
  is the fallback; a role on an infrared channel (7 to 16) says its raw counts are inverted. `SavedVersions` shows a composition (`derivation: "composition"`) with its `parents`
  (role, channel, *Removed* when `available` is false), its recipe name and digest and *Load recipe into editor*; `DerivedNotice` takes `parents` (`derivedFromAll` of the detail) and
  lists every parent with a link.
- **Derived products elsewhere**: `components/productType.ts` labels the product type `enhanced`; the gallery card has an *Enhanced version* badge (text) when `derivedFrom` is set;
  the viewer shows `DerivedNotice` (*Enhanced version of ...*, link to the original keeping the gallery parameters) and, for a version, does not ask for the coverage or show the
  incomplete or in-progress alerts (the areas no longer apply after a crop or a turn; for a version of an incomplete original it says so in words); the product catalog names an
  undescribed `enhanced` kind *Enhanced versions*. A **colour version** (task 251) is the same: the card, the badge and the thumbnail are those of any version (the images are
  `<img>` and `Image` elements fed with the content type the server answers, JPEG or PNG, so nothing assumes one; the tile manifest `encoding` is `jpeg` or `png`). The product
  detail does not carry the channels, so `modules/image-viewer/useVersionChannels.ts` reads them from the record of the version in `GET /api/v1/products/{original}/enhancements`
  (`getEnhancements` of the viewer services, optional; a failed read or a missing service is grayscale). For a version with `channels > 1` the viewer shows the colour readout,
  adds a line to `DerivedNotice` and replaces the *Enhance* link with a disabled button whose title says a colour version cannot be enhanced further; while the record is on its
  way a derived version shows no *Enhance* action.

## Image Comparison components (task 172)

- **`ImageComparator`** (`components/ImageComparator.tsx`, classes `comparator*`, `comparison-*`): two images by product identifier, in three modes
 Task 250 adds a fourth mode, **fade**: B over A with a display opacity set by a native range slider (0 to 100, 50 by default, written to the address as `opacity=NN` only when not 50), gated like swipe and alternate, with no pixel operation; and the *Compare in an animation or a contact sheet* action (`CompareInAnimation`) that opens the `CompareDialog` of the Image Animation module.
  (`mode`: `side`, `swipe`, `alternate`). Props: `images` (a list; `ComparedImage`: `id`, the letter `label`, the text alternative `alt`, the
  pixel size, and `gaps` for the areas not received), `views` (one `ViewController` per image), `linked`, `split` and `onSplit` (swipe),
  `showing` and `onShowing` (alternate). Side by side draws one `ImageViewer` per image (any number of images); **swipe** and **alternate** draw
  the second image in the `secondImage` extension point of the first viewer, so both are in one zoom layer under one transform and the
  caller offers them only for images of the same pixel size. The comparator holds no zoom or pan logic: linked views are the **same
  controller given twice** (`useViewTransform`, task 091), unlinked ones are two controllers. Zoom controls are shown once while linked.
  Swipe: B is clipped to the right of the divider and A to the left (CSS `clip-path` on the variable `--split`, a thin divider line that keeps
  2 px on screen); the divider is a native range input with a visible label, a visible value (`NN %`) and `aria-valuetext` naming A and B,
  so the keyboard (arrows, `Home`, `End`) and the pointer both move it. Alternate: a button (*Show image B*) and a `role="status"` line
  (*Showing image A*); the image not shown is hidden with `visibility`, so a transparent area of one never shows the other.
  Every image is loaded through the image content endpoint at one size for all (`IMAGE_SIDES`: 1024 first, then 2048, 4096 and the full content as the zoom
  needs, never going down), so the images stay equally sharp while zoomed (the resolution-on-demand rule of task 091, applied in step; no zoom
  tiles in a comparison). The areas not received of each image (task 094) are drawn per image, over that image only (clipped with it in swipe,
  hidden with it in alternate), with one legend per incomplete image (*Image A: areas not received*).
- **`ImagePicker`** (`modules/image-comparison/ImagePicker.tsx`): a `Modal` listing the images (thumbnail, satellite, channel, region, UTC time, status) with
  the gallery list query, eight per page with a `Pager`, pre-filtered by the satellite, channel and region of the other image; a switch
  (*Same satellite, channel and region*) lifts the filter. The other image is never offered. Choosing returns the product; *Cancel* and the
  close button return nothing.
- **Gallery selection** (`modules/image-gallery/CompareSelection.tsx`, `ThumbnailCard` prop `selection`): the *Select to compare* button
  (`aria-pressed`) puts a box on every card (`thumb-select`, its name says which image); at most two can be marked (the first is A). A third is
  **refused**, not replacing: its box is disabled and the bar says *Two images are selected. Clear one to choose another.* The marks are kept in
  the page while the person pages, filters or groups; they end with *Clear selection* or by leaving the mode. The bar (`gallery-selection`)
  names A and B in text and has *Compare* (a link, disabled until two are marked).
- **Screen** (`modules/image-comparison`, route `/image-comparison`, no menu item, parent: the gallery): see `navigation.md`. Each side has a card
  that names it in text (letter, satellite, channel, region, UTC time, status, size, *Open A in the viewer*) and its own not found state; the mode is a
  segmented radio group; *Swap A and B*, *Change image B...* (the picker), and *Link zoom and pan* (side by side; needs equal sizes). Where the sizes differ
  (or the index does not store them) swipe, alternate and linking are disabled and a `role="note"` says why with both sizes. The pixel-alignment
  statement is always on the screen. The viewer toolbar has *Compare with...* (the picker, then the comparison with the viewed image as A).
  `ImageViewer` gained the optional `label` prop (the name of its region) so the two viewers of a comparison are told apart.

## Latest Images components (task 220)

`modules/latest-images/`. `LatestImagesPage` is the page: a satellite `Select`, then one `section` per product kind (heading from the
catalog, kinds the catalog does not describe by their raw type) holding a `latest-grid` (`repeat(auto-fill, minmax(14rem, 1fr))`, two
columns up to 560 px, no horizontal scroll at 360 px). `LatestImageCard` is a `Card` that is one link to the viewer
(`/image-viewer?product=<id>`): the preview in a box whose `aspect-ratio` and `width`/`height` attributes come from the row (so nothing
moves when the image loads), the channel and its short name, the region, the UTC time in mono with the zone, the relative age
(`Intl.RelativeTimeFormat` of the language), a status `Badge` and an attention `Badge` *Stale* when the age is over twice the nominal repeat time.
A preview that is not ready shows the neutral placeholder of the gallery and is asked for once more after 10 s. `useLatestImages` loads
the list and applies the `products.indexed` notices (reading the one product named, replacing the card of its kind, channel and region only
by a newer image; at most 200 cards); `useNow` is the one timer of the page (30 s, paused while the tab is hidden). Reuses `Card`, `Badge`,
`Select`, `EmptyState`, `LoadingIndicator` and `ErrorBlock`. Styles: `styles/components/latest-images.css`.

## Image Animation components (task 221)

`modules/image-animation/`. `ImageAnimationPage` holds the selectors (satellite, product kind, channel and region from `GET /api/v1/products/latest` and the
catalog names, plus `RangePicker`), a *Refresh* button and, for the series that `useSeries` loads, one `PlayerView`: `AnimationPlayer`
(a `<canvas>` as wide as its container, drawn at the device pixel ratio, with the bitmap of the current frame fitted, the UTC time, the place of the
frame and an attention `Badge` for an incomplete one; the box keeps the proportion of the first picture), a `Meter` of the previews loaded, `Timeline` (a range
input over the frames, one mark per frame, the gaps as vertical marks, a legend and the gaps listed as text) and `PlayerControls` (play or pause, first,
previous, next and last frame, speed 1 to 20 frames per second, mode, pause on the last frame of 0, 0.5, 1 or 2 s, and a `Switch` that skips the
incomplete frames). `framePreloader.ts` loads the previews into `ImageBitmap`s, four requests at a time, the newest frame first, at most 300 bitmaps,
closed when the series changes and when the page is left; a preview answered `503` is asked for once more after 10 s and then given up. `playback.ts`
has the rules (next frame in `loop` and `rock` mode, passing over the frames left out, the interval and the dwell) and `usePlayback`, which advances with
`requestAnimationFrame`, stops while the tab is hidden and resumes when it is shown if it was playing. `series.ts` reads and writes the address
(`satellite`, `productType`, `channel`, `region`, `range`, `from`, `to`, `fps`, `mode`) and resolves the ranges. The animation starts from the first frame
once every preview is loaded or given up, unless the person already took control or asked the system for reduced motion. Keys: `Space`, the left and right
arrows, `Home`, `End`, `+` and `-` (inactive while a form field has the focus); touch: a tap plays or pauses and a horizontal swipe of 40 px steps one frame.
The 360 px layout has 44 px buttons. Reuses `Card`, `Select`, `Input`, `Switch`, `Meter`, `Badge`, `IconButton`, `Alert`, `EmptyState` and `ErrorBlock`. Styles:
`styles/components/animation.css`. Memory: a bitmap is the preview decoded to 8-bit RGBA, 2048 px on the longest side by default, about 16 MB for a 2048 x 2048
picture and 8 MB for a 2048 x 1024 one; 96 frames of the larger size are about 1.5 GB. This was not measured in Chrome (see the execution log of task 221):
phones should use ranges of up to 24 hours, and `images.previewMaxSide` and `images.animationMaxFrames` bound the cost.

## Export menu (task 095)

- **`ExportMenu`** (`components/ExportMenu.tsx`, classes `export-*` in `viewer.css`): a secondary small button (*Download*, `aria-expanded`,
  `aria-controls`) that opens a **disclosure panel in the flow of the page** (so a card with `overflow: hidden` never clips it) with two sections.
  *Original*: the primary link **Download original** (`downloadUrl(id)`, the `download` attribute carries the server's name), the file name, size and
  **checksum with its algorithm** in the mono font (`user-select: all`), a hint on how to verify it, and, for an `incomplete` product, an attention
  alert that the download is the file as stored. *Derived versions*: one row per version with a *Derived: <kind>* badge, format, dimensions and size
  (explicit units, mono) and a secondary **Download** link (`versionDownloadUrl`); a kind the interface has no name for is shown as the server states
  it. A file the server says is not on disk (`available: false`) shows an error alert with the re-index guidance and **no** link (a derived row says
  its file is missing); a failed request shows `ErrorBlock` with retry. The list is requested when the panel opens (`GET .../exports`), never before.
- Keyboard: the button opens it with `Enter`/`Space`; `Tab` goes through the links; `Escape` closes it and returns the focus to the button; leaving
  the menu with `Tab` or pressing outside closes it. The panel is a `role="group"` named *Download*.
- **Where it is used:** the viewer (`ImageViewerPage`, top of the side column, keyed by product and status so the list is asked again when the
  product changes) and each gallery card (`ThumbnailCard` `exportApi`, below the link, named after the product: *Download options for <satellite>,
  <channel>, <time>*). Without `getProductExports` in the services the menu is not shown.
- Downloads are plain links to the server, which streams the file; nothing is buffered or re-encoded in the browser.

## Incomplete image viewing (task 094)

- **`MissingAreasOverlay`** (`components/MissingAreas.tsx`, classes `missing-areas*`, `viewer.css`): an SVG in the pixels of the image (`viewBox` the size
  of the original) that draws every region the coverage lists as an **opaque** rectangle, with a hatch pattern (`--missing-fill`, `--missing-line`; the
  hatch keeps a constant size on the screen: its step in image pixels is `12 / scale`) or, with the pattern off, the plain fill. It is decoration
  (`aria-hidden`): the state is said by the legend, the completeness text and the product information. `ImageViewer` draws the `overlay` prop in a layer
  **above the zoom tiles** with the same transform as the picture (class `viewer-overlay-layer`), so nothing of the file underneath shows through at any
  zoom or pan; without a view it sits over the picture.
- **`MissingAreasLegend`**: a swatch, **Not received**, how many areas and the lines they touch (counted from the list, each line once: two areas of one
  partial line block of a Meteor LRPT image share their lines, task 302), a note when the list is not complete and a
  button *Hide pattern* / *Show pattern* (the areas stay visibly empty with the pattern hidden).
- **Completeness** (`components/completeness.ts`): `completenessText` gives "N of M segments" with the real counts, "N segments received" when the
  expected count is unknown, "Segment count not available" when neither is, nothing for a complete product; **never a percentage**. It is shown in the
  product information (*Completeness*), in the alert of the viewer and on the gallery card (`.thumb-completeness`) beside the status badge.
  `reasonKeys` lists why the image is incomplete only from what the coverage states (segments or lines missing, lines lost in transmission, how
  reception ended); with none, "The reason is not known."
- **`ImageViewerPage`**: for an `incomplete` or `in_progress` product it requests the coverage and waits for it before showing the picture (a failed
  request shows the image as stored and says the missing parts are not known); with whole missing lines it asks the partial rendition
  (`imageUrl(id, 2048)`) instead of the preview, falling back to the preview. An image in reception is refreshed on the `products.indexed` notice of its
  own product: at most once per `LIVE_REFRESH_MS` (2 s), the product, the coverage and the picture are loaded again (`ImageViewer` `revision`, the
  request bypasses the browser cache) while the zoom and position are kept (the controller is owned by the page and the size is set again only when the
  product or its size changes). The refresh is lossy (a burst of notices makes one request) and ends when the viewer is left.
- Thumbnails of incomplete images come from the server with an alpha channel, so a gap shows the card background; the placeholder stays for an image with
  nothing to show yet.

## Metadata panel and history (task 093)

`modules/image-viewer/MetadataPanel.tsx` (classes `metadata-*` in `viewer.css`) is composed of catalog components only (`Card`, `Tabs`, `TabPanel`,
`Badge`, `Input`, `IconButton`, `Button`, `EmptyState`, `ErrorBlock`); `metadataModel.ts` holds the pure parts (the filter over keys and values, the
text of a history detail). A button under the product information opens the panel (`aria-expanded`, `aria-controls`); it is a side card on a wide
screen and a **bottom sheet** (fixed, at most 65 % of the height) below 880 px. Nothing is requested until it is opened; each tab requests its own
resource when selected. Opening moves the focus to the panel title; `Escape` or the close button closes it and gives the focus back to the button.
*Metadata* tab: a search box (keys and values, case-insensitive), one `section` with an `h3` and a definition list per section (Product, File,
Reception, Source headers, Derived versions), values in the mono font, a copy icon button per value (named `Copy the value of <name>`, with a polite
status line for the result). An unavailable value is `—` (never zero, no copy button); a value that is a fallback (the product time that is the time
of reception) or was cut or had characters replaced carries a visible `value-mark`. Header names are shown as stored, never translated; every value is
rendered as React text, never as markup. *History* tab: an ordered list newest first with the time (UTC, `<time>`), the translated type (an unknown
type is shown as stored) and the detail as name and value pairs (a status in the words of the interface), with *Show older events* for further pages.
The viewer offers the panel only when its services can answer both resources.

## Reception History components (task 170)

`modules/reception-history` is composed of catalog components only (`Card`, `Badge`, `StatTile`, `EmptyState`, `ErrorBlock`, `LoadingIndicator`, `Pager`,
`ThumbnailCard`, `Value`, `Alert`, `Select`, `Input`, `Button`); the classes `reception-*` are in `reception-history.css`. `receptionHistory.ts` holds
the pure parts (the view in the address, the query of the server, the duration and its text), `useReceptionHistory.ts` the requests and the
`receptions.history` notices (reloading at most once a second, the list and the detail only for the reception they show), and `useNow` the one-second
clock that a reception in progress needs.

- **Table** (`ReceptionTable`): real table semantics (a visually hidden `caption`, `th scope`, the start time of a row is its link, the sort of the start
  column is a button with `aria-sort` on its header), an end badge that always says how it ended, a *Playback* badge for an IQ file, durations and counters
  in the mono font with their units written (`1 h 2 min 5 s`), "—" for what is unknown. The end of an interrupted reception is marked *last checkpoint*.
- **Filters** (`ReceptionFilters`): labelled native controls in a group; a change starts again from the first page; "Clear the filters" is disabled when
  none applies. The view is in the address, so back, forward and reload keep it.
- **Detail** (`ReceptionDetailPage`): a definition list for the configuration, `StatTile`s for the statistics (a value the pipeline does not provide is "—"),
  an `Alert` for an interrupted or failed reception, the products as `ThumbnailCard`s that open the viewer, paged by 12. A reception that does not exist
  (`404`) is an empty state, not an error.
- **Time.** The duration of a row in progress is computed from the server time of the answer (`now`), so a browser clock that differs does not show a
  negative or inflated duration.

## Time-series chart (task 227)

`components/TimeSeriesChart.tsx` draws time series with `uplot` (the only chart library; the spectrum and the waterfall keep their own canvas). It is
generic: the Reception Quality screen is its first user and the System Monitor (task 157) reuses it. `styles/components/charts.css` holds the classes.

- **Props.** `series` (name, translated label, unit symbol, colour token such as `--acc-info`, kind `line`, `step` or `band`), `data`, `height` (default 180),
  `yRange` (fixed ends of the vertical axis, `null` leaves an end to the data) and `label` (the accessible name of the group). `series` and `yRange` must be
  stable between renders (constants or `useMemo`): a new value builds the plot again.
- **Data.** `[times, ...values]`, the times in seconds, `null` for a gap (a gap is never drawn as zero). A `band` series takes **three** arrays in this order: the mean (the
  line), the minimum and the maximum (the filled band between them).
- **Colours** come from the tokens of `tokens.css`, read from the page; a change of the `data-theme` attribute (`app/theme.ts`) builds the plot again with the new colours. The
  plot follows the width of its container with a `ResizeObserver` and is destroyed with the component. A single point gets an axis of one minute around it.
- **Time** is UTC: the axis and the legend say so (`2026-11-14 12:30:05 UTC`).
- **Touch and phone.** The legend sits below the plot and wraps, so it does not overflow at 360 px; touching the plot moves the cursor (the browser sends the
  mouse events) and the legend shows the values of that instant; vertical panning still scrolls the page (`touch-action: pan-y`).
- **Loading.** The screen imports the component with `React.lazy`, so the library is a separate chunk (see [dependencies.md](../development/dependencies.md)).
- **Tests.** `uplot` needs a canvas and `matchMedia`: component tests mock `uplot` and assert the options and the data passed; the real drawing is checked by
  `frontend/e2e/reception-quality.spec.ts`. The wrapper sets `data-points` (the number of points) for that test.

## History widgets and charts (task 409)

`shared/charts/` holds the pure model and the parts the base widgets of the dashboard share; the widgets are in `modules/dashboard/widgets/` ([dashboard-styles.md](dashboard-styles.md#base-widgets-task-409)).

- **`historyModel.ts`** (no React): the increases of a counter (a drop is a reset and a gap), the previous period moved onto the axis of the current one, the delta, the state against ascending or descending thresholds, the text of a value with its unit, and `sparklineShape` (segments split at gaps, a lone point as a dot, a constant series as a straight line).
- **`chartModel.ts`**: from the history of several series to the data of the plot, the rows of the table and the notes (`missing`, `withoutAxis`): at most two units (axes `y` and `y2`), the previous period dashed, the live value appended to the open step.
- **`Sparkline`** and **`Gauge`**: SVG, no library; the sparkline is `role="img"` with a text, the gauge `role="meter"` with `aria-valuetext`. Colours come from tokens.
- **`HistoryChart`**: a controlled component (range, view, compare, pause, zoom, hidden series and the data are props) over `components/TimeSeriesChart`. It adds the legend as toggle buttons that show the values, the zoom panel (buttons and two range sliders as a brush, which work by touch and keyboard), a keyboard cursor on the focusable plot, a text summary and a live readout, and the table view. `TimeSeriesChart` gained the kinds `area` and `bars`, the `y2` axis, dashed and hidden series, `zoom`/`onZoom`, `cursorIndex`/`onCursor` and a `legend` switch; callers must still keep `series` stable.
- **Tests.** `uplot` is mocked in component tests (jsdom has no canvas and no `matchMedia`); a test that loads the whole catalogue installs a `matchMedia` first (`dashboard.test.tsx`).

## Widget engine (task 408)

`shared/widgets/` draws the dashboard from a registry of widget types and the layout of the person; the parts, edit mode, keyboard and touch behaviour and the tests are in
[dashboard-styles.md](dashboard-styles.md#widget-engine-and-edit-mode-task-408). A widget is a default export that takes `WidgetProps` (`id`, `options`, `deviceClass`, `editing`); the engine
puts it in a box with its title (an `article` with a level 2 heading), its own error boundary and `Suspense`, so a widget has no card of its own. `styles/components/widgets.css` holds the classes
(`.widget-grid`, `.widget`, `.widget-handle`, `.widget-resize`, `.widget-picker`).

## System Monitor (task 157)

`modules/system-monitor/` reuses `TimeSeriesChart` (no second wrapper). `useMonitor` gives the current values; `useMonitorHistory` loads
`GET /api/v1/monitor/history/{name}` once for the measurements it draws (a 404 means no series: the card says so) and appends each sample of the
`monitor.snapshot` channel, with no polling. Each series buffer is bounded by the capacity the server reports, never above 3600 points. While the tab is hidden nothing is
appended; when it is shown again the history is loaded again. A chart groups lines of the same sampling group (CPU, per core, memory, temperature,
volumes) on one time axis; a gap is `null`. Tiles take their tone from the thresholds the monitor sends. Processing metrics list every `pipeline.*`
measurement, or `Not Implemented` when there is none. Tests: `systemMonitor.test.tsx` (uPlot mocked), `e2e/system-monitor.spec.ts`.

## Logs (task 156)

`modules/logs/`: `LogFilters` (categories as `aria-pressed` toggle buttons, level select, search box applied 350 ms after the last keystroke, and for the history a
range of UTC `datetime-local` values, read as UTC), `LogList` (a table of time, level badge, category and message; the message is a button that opens the fields of
the entry), `LogsPage` (the two tabs, mounted only while selected, so the live subscription ends when the history is shown). `useLiveLogs` subscribes to `logs.entries`
with the filter as `params` (`SocketClient.subscribe` takes optional parameters; a new filter is a new subscription and starts from an empty screen), keeps the
latest 500 entries newest first (an entry already on screen is not added twice) and counts `skipped` entries and `dropped` messages; `useLogHistory` is a `useRequest` per
query. Exports and the bundle are plain links with `download` to the resources (the browser sends the session cookie). `api/reportError.ts` sends the errors of the
interface to `POST /api/v1/logs/frontend` (window `error`, `unhandledrejection` and the error boundary): five different reports per minute, the same message once, a failed
report dropped. Tests: `logs.test.tsx`, `e2e/logs.spec.ts`.

## Reception Quality components (task 227)

`modules/reception-quality`: `charts.ts` is the constant list of the eight charts, built from the coverage table of [app.md](../modules/app.md#coverage-of-the-requirement)
(a figure that is not published has no series, so its card shows the `Not Implemented` badge and the reason); `useQualitySeries.ts` makes **one** request to
`GET /api/v1/quality/series` for every name of the charts with `maxPoints` = the width in pixels (between 10 and 720, rounded to 40), and in **Live** (the last 15 minutes) appends the
values of the `monitor.snapshot` channel to a buffer of at most 1 800 points per series, with no polling, paused while the tab is hidden and loaded again when it shows;
`ReceptionQualityPage.tsx` has the range selector (`Tabs`, kept as `range` in the address; the ranges longer than `keepDays` are not offered), a card for each chart with its
current value through `MeasurementValue`, an `Alert` when the history is disabled and a grid `repeat(auto-fill, minmax(22rem, 1fr))`, one column below 880 px.

- A cumulative counter (Reed-Solomon octets corrected, valid frames) is drawn as its **rate per second**, computed by the screen between two points of the series (a reset or a
  gap gives no value); its provenance is `calculated`. The other counters (packets lost, samples lost, overruns) are drawn as the counts they are.
- Viterbi is published only as a rate, packets lost only as a total and the lock state, the Reed-Solomon uncorrectable frames and the SNR not at all; the cards say so and no value
  is invented.

## Pointing indicators (task 113)

Reusable by the alignment assistant (task 115) and the rotator integration (task 184); each takes plain numbers, draws an SVG with a `viewBox` and no fixed size (it scales to the card, down to 360 px),
has `role="img"` with an `aria-label` that says the values in words, and uses only the project's tokens (`styles/components/indicators.css`). **Colour never carries the meaning alone**: the marks differ by shape and dash and
`IndicatorLegend` names each one with a swatch.

| Component | What it draws |
|---|---|
| `Compass` | A dial with N, E, S and W; the **true** azimuth as a solid needle and the **magnetic** one as a dashed needle with an open head (only when given); a **tolerance wedge** of plus or minus half the beamwidth estimate (only when given) |
| `ElevationGauge` | A quarter dial from 0 degrees (horizon) to 90 (zenith): the needle at the elevation used, the elevation mask and the 10 degree low-elevation mark, the tolerance band, and a clamped needle with the words "below the horizon" for a negative elevation |
| `SkewIndicator` | A feed rotated by the skew, with the number and the sign convention in words (positive is counter-clockwise seen from behind the dish, looking at the satellite); *not applicable* and *unavailable* are texts with the reason, never a number |
| `IndicatorLegend` | The key with a swatch per mark |

`indicatorGeometry.ts` holds the angle arithmetic (wrapping, clamping, arc paths). Tests: `components/indicators.test.tsx` (the labels, the needle rotations, the band, the clamping).

## Antenna alignment field mode (task 260)

`FieldSignal` (`src/modules/antenna-alignment/`) is a phone-first view with very large values: the quality percentage (`clamp(72px, 26vw, 128px)`, monospace) and its word, a 48 px bar with the
thresholds marked (`role="meter"` with a text value), two tiles (Viterbi per frame and SNR, each with its source) and the gain control. The word and the number carry the meaning; red, orange
and green (`--acc-error`, `--acc-attention`, `--acc-success` and their `-fg` text variants) only repeat it. The gain buttons are 76 × 76 px with a 3 px border, hold to repeat (pointer and Enter or
Space), `aria-disabled` with a dashed border at a limit or when locked, the message under them says why; the current value has `aria-live="polite"` and a range marker between the min and max labels.
Styles: `styles/components/alignment.css` (`.field-*`). Behaviour: [modules/frontend.md](../modules/frontend.md#antenna-alignment-module-task-107).

## Pass sky plot (task 208)

`PassSkyPlot` (`src/modules/antenna-alignment/PassSkyPlot.tsx`): the polar sky plot of one pass, the zenith in the centre, the horizon on the outer
circle, rings at 30° and 60°, north up and east to the right. The path is a solid line, the rise a hollow circle, the set a hollow square, the
highest point a filled diamond and the horizon mask the dashed line of the indicators. Same rules as the pointing indicators: plain values in, an
SVG with a `viewBox`, `role="img"` with the pass in words, tokens only (`styles/components/alignment.css`, `.pass-sky-*`), a text legend; shape
and dash carry the meaning. The geometry (`skyPoint`, `skyPath`, `maskPath`, `maskElevationAt`, the same interpolation as the server) is in
`passesModel.ts`. Tests: `passesPage.test.tsx`.

## Phone heading dial and tilt gauge (task 259)

Two more indicators in `components/`, reusable by the alignment assistant (task 115) and the rotator integration (task 184). Same rules as the pointing indicators: plain numbers in, an SVG with a `viewBox`,
`role="img"` with the values in words, tokens only (`styles/components/indicators.css`), colour never alone.

| Component | What it draws |
|---|---|
| `HeadingDial` | A 360 degree dial that **turns** so the current heading is always at the top (a fixed pointer), with N, E, S and W, the **target** as a solid mark with a dashed line and a tolerance band, a thick **turn arc** from the heading to the target the short way (never drawn on target), and the heading and the state in the middle: *ON TARGET* or the degrees to turn with an arrow. No heading draws the target alone; no target draws the heading alone |
| `TiltGauge` | A quarter dial from the horizon to the zenith with a thick square-ended needle at the tilt, a thin dashed target line and a tolerance band; a tilt below the horizon keeps the needle on the dial and the page writes the value |
| `TiltLevel` | The tilt of the full-screen Point view (task 334): a horizontal rail from the horizon (0°) to the zenith (90°) with the tolerance as a band around the target, a thin dashed tick for the target and a thick marker for the tilt, so shape and not colour tells them apart; the view writes the values beside it |

`indicatorGeometry.ts` gained `shortestTurnDegrees`. Tests: `components/phoneIndicators.test.tsx`. The page that uses them: [modules/frontend.md](../modules/frontend.md#antenna-alignment-module-task-107).

## Icons

The reference uses stroke SVG icons drawn on a 24×24 grid. For the React frontend, use
`lucide-react` (ISC license, same stroke style and grid; version in
[../development/dependencies.md](../development/dependencies.md)), imported per icon so only the
used icons are bundled, no CDN.

## Processing history (task 106)

- **`ProcessingHistory`** (`modules/image-enhancement/ProcessingHistory.tsx`, data in `api/processing.ts`: `getProcessingHistory` for `GET /api/v1/products/{id}/processing`, `reapplyProcessing`,
  `deleteDerivedVersion`, the guard `isProcessingHistory`): a `Card` with an ordered list of the versions made from an original, each with the date (`<time>`, UTC), a `Badge` for the kind, the software version, the steps
  (`StepSummary` with the operation version, or the operation name alone while the descriptors load) or the recipe name, and the parents (a link, or an *Original removed* `Badge`). The actions are text buttons: **Apply to another
  image…** (opens the `ImagePicker` with its own title and introduction, then `reapplyProcessing`; disabled with a note when the server no longer has an operation of the chain; absent for a recipe), **Delete version**
  (a `ConfirmDialog`, focus on cancel, then `deleteDerivedVersion`). A result is an `Alert` (a link to the new version) and a refusal an `ErrorBlock` with the translated code. `only` shows one version (the viewer of a
  derived version) and `onDeleted` lets the viewer leave a deleted version. The card is in the enhancement screen under *Saved versions* and in the viewer as the **Advanced** panel `processingHistory`
  (`shared/interfaceMode/registry.ts`). Tests: `processingHistory.test.tsx` (the list, the empty state, apply, the unavailable chain, the confirmed deletion, the server refusal, axe and `pt-BR`) and `api/processing.test.ts`.

## Watermark stage (task 396)

- **`WatermarkStage`** (`components/WatermarkStage.tsx`, geometry in `watermarkGeometry.ts`, styles `watermark.css`, classes `wm-*`): the
  sample picture with a movable, resizable rectangle, used by the Watermark panel of Configuration → Images. Props: `rect` (fractions of
  the image), `onChange`, `aspect` (width / height of the sample), `imageSrc`, `margin`, `lockShape`, `busy`. Pointer events with capture
  (mouse, pen and touch), eight handles with a hit area that reaches outwards only (the top and bottom ones are hidden on a coarse
  pointer), guides when it snaps to the safe margin or the centre, **Shift** inverts the shape lock. Keyboard: arrows move
  (0.5 %), **Shift** and arrows resize, **Ctrl/Command** takes 5 %. The frame is a focusable group with a described help and a polite
  status announcing the area. It draws no text of its own: every word comes from `watermarkEditor.*`.

## Colour legend (task 248)

- **`ColourLegend`** (`components/ColourLegend.tsx`, `styles/components/legend.css`, classes `colour-legend*`): the caption (satellite, product, region, time) and the colour bar with its ticks, from a `LegendAnswer`
  (`api/enhancement.ts`: `getLegend` for `POST /api/v1/products/{id}/enhancements/legend`, the guard `isLegendAnswer`, `hasBand`, `annotateStep`). The bar is a CSS `linear-gradient` of the stops the server sends
  (`barBackground`: two stops at one place are a hard step, a transparent stop becomes `rgb(... / alpha)`); it is `aria-hidden` and **every value is text**: a `figure` named *Colour legend*, an ordered list named
  *Colour scale in K* whose items carry the value, the unit and the Celsius value for a screen reader, a sentence for the hard step and a description list of the caption fields (localised, `viewer.legend.*`). With
  `legend === null` (a colour picture with no scale) only the caption and the *Visual enhancement* note show. `placement="overlay"` positions it over the stage (`pointer-events: none`, `min(30rem, 100% - 2 space)` wide,
  smaller type under 480 px); the colours of the bar are the data, the frame and text use the tokens of both themes.
- **In the viewer**: `useVersionChannels` also returns the chain of the version; `useVersionLegend` asks the legend of that chain on the version's original (5 ticks, so they fit a 360 px picture) only for a colour version
  without the band; the legend is passed as the `stageOverlay` of `ImageViewer`, with a *Legend* toggle (`aria-pressed`) in its toolbar. `useDownloadWithLegend` stores the chain plus `annotateStep(language)` with
  `saveEnhancement` and starts the download of that version (`versionDownloadUrl`; `startDownload`, replaceable in tests), with *Preparing* while it works and an error line if it fails. A service that cannot answer
  gives no legend and no download, never an invented scale.
- **In the chain editor**: `OperationChannels` has `any` (the annotate step); a step that makes a colour image closes the chain except for an `any` operation. Tests: `components/colourLegend.test.tsx`
  (text values, hard step, counts, caption only, both languages, axe in both themes, the 360 px and token rules of the stylesheet), `modules/image-viewer/legendViewer.test.tsx` (overlay, toggle, download with legend,
  failure, grayscale, band already burned in, server cannot answer), `api/enhancement.test.ts`, `modules/image-enhancement/colourTables.test.tsx` (the band follows a colour step).

## Physical values (task 244)

- **`ImageViewer` `onPointer`**: optional callback with the pixel of the **original** under the pointer (`{x, y}`, from 0) as it moves or is pressed, and `null` when
  the pointer leaves the picture or is outside the image. It needs `view` with the size of the original; the position is the inverse of the transform of the layer
  (`pixelAtPoint` in `viewTransform.ts`, centre of the area, offset, scale about the centre of the layer). Pointer only: the keyboard has no pointer to follow.
- **`PixelReadout`** (`modules/image-viewer/PixelReadout.tsx`, classes `pixel-*`, `viewer.css`): the card *Value under the cursor* under the picture. It reads the
  pixel from `getProductPixel` a moment (`POINTER_SETTLE_MS`, 120 ms) after the pointer stops, drops the request of a pointer that moved on, and shows the position,
  the count and the value from the `calibration` table of the product metadata (`pixelValue.ts`: `valueOfCount`, kelvin to Celsius by 273.15, the unit and the digits
  per quantity). A line that was not received says so instead of a value; a count without a value shows `—`; an original that cannot be read (`422`) or a failed read
  says so in a note. The card exists only for an image whose metadata carry a calibration, and the page asks for the metadata only for an image. Texts come from the
  catalogs (`viewer.pixel.*`, both languages); a quantity name the product gives is shown as text. For a colour version (task 251) the page passes `calibration={null}` and the
  card shows the answer's `color` (`channels` 3 or 4) as a swatch over a checkerboard (`.pixel-swatch`), its `#rrggbb` text, the red, green and blue samples and, with 4
  channels, the opacity; the answer has no count and the card shows no count, value or Celsius. The guard `isProductPixel` accepts the grayscale shape (`count`) or the colour shape
  (`channels` and `color`, no `count`) and nothing in between.
  Task 245: when the answer carries `location` the card adds *Latitude* and *Longitude* (`LocationRows`: three decimals, the hemisphere letter from
  `viewer.pixel.hemisphere.*`, N/S/E/W in English and N/S/L/O in Portuguese) and a note on where they come from, or *Off the disk* for `onDisk: false`; an answer
  without `location` shows none. The page reads `calibration` and `navigation` from one metadata request and offers the card for a calibration, a navigation or a
  colour version; the prop `colour` (default: no calibration) chooses the source note, so an image with a navigation and no calibration does not get the colour
  note. Guards `isProductNavigation` and `isPixelLocation`.
- **`pointerStore.ts`**: the pointer moves many times a second and only the card needs it, so the pixel under it is kept in a small external store
  (`useSyncExternalStore`), not in the state of the page: a movement re-renders the card, not the viewer, its tiles or its panels.

- **`HistogramPanel`** and **`useHistogram`** (task 099): the histogram card of the Image Enhancement screen. The hook asks `POST .../enhancements/histogram` for the original (empty chain) and for the chain, after the operator stops changing it (cancelling the request in flight; no polling); a failure is shown as "not available", never as an error screen. The bars are an SVG drawn from theme tokens (`--acc-info-solid` on `--surface-2`), with a linear or logarithmic scale, a text alternative that states the bit depth and the count, and the number of pixels left out as missing lines. The panel is shown only when the service supplies `getHistogram`.

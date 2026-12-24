# Layout styles and full-screen field modes

Specification of the collection screens and their four layout styles, and of the full-screen *Point*
and *Signal* modes on the phone. Decision: [ADR-038](../architecture/decisions/ADR-038-layout-styles-for-collection-screens.md).
Work plan: tasks 323–336 (M3). The owner reviewed
these designs on a private design canvas on 2026-11-26; this document is the reference, not the canvas.

**Status:** done (tasks 323–339); the screens left to tasks 340–341 are listed in the audit below. Each task updated the row it delivered.

| Part | Task | State |
|---|---|---|
| Preference and resolver | 323 | Implemented |
| Screen description and detail body | 324 | Implemented |
| Item routes, *list + detail*, Plugin Manager | 325 | Implemented |
| *Levels* and the automatic phone layout | 326 | Implemented |
| Receivers (SDR Manager and Configuration → SDR) | 327, 328 | Receivers screen implemented (327); raw IQ files and the link from Configuration → SDR implemented (328) |
| Satellite Manager | 329 | Implemented |
| Pipeline Manager and Configuration → Pipelines | 330 | Implemented |
| *Table + side panel* | 331 | Implemented |
| *A page per item* | 332 | Implemented |
| Other list screens | 333, 339 | Audit done ([below](#audit-of-the-other-screens-task-333)); Administration users implemented; retention policies implemented (339, [below](#retention-policies-task-339)); enhanced product rules and the Antenna Alignment satellites left to tasks 340–341 |
| Full-screen *Point* | 334 | Implemented |
| Full-screen *Signal* | 335 | Implemented |
| Cross-style audit and user guide | 336 | Implemented: `e2e/layout-styles.spec.ts`, the Signal view in the phone audit, `docs/user-guide/layout-styles.md` |

## Preference

- Key `swr.layoutStyle` in the browser: `auto` (default), `list-detail`, `table-panel`, `item-page`,
  `levels`; any other value, or storage that cannot be read, means `auto`.
- `auto` resolves to `levels` when the window is at most 880 px wide (the breakpoint where the menu
  becomes a drawer, [design-system.md](design-system.md#responsiveness)) and to `list-detail`
  otherwise, again on every resize.
- Option *Layout of list screens* in *Configuration → General*, listed in both modes: five choices,
  each with a small drawing and one sentence; the line under them says what this browser uses now
  ("List + detail (automatic)"). Saved at once, like the theme.

## Screen description

One object per collection screen, written once and read by every style:

- **Title, one-sentence purpose, singular and plural noun** of the items.
- **Add action** (optional): opens the *add* dialog of ADR-035.
- **Summary columns:** up to three, shown as table columns (*table-panel*) or as the second line
  (other styles).
- **Items:** id (stable, used in the route), name, one-line description, state (a standard state with
  a tone and a shape), optional tag (*Active*, *Autostart*), actions (one primary at most), optional
  alert (tone, title, text, optional link to another item's address).
- **Sections of an item:** the first is *Overview*; the others are any of the kinds below, in the order
  the screen gives. A section has an id (used in the route), a label and its content as one or more
  blocks of these kinds (an Overview is usually a text and facts); at most one Settings block per
  section. Types: `frontend/src/shared/collection/types.ts`.

## Detail body

One component draws a section of any kind, in every style, without inner cards:

| Kind | Content |
|---|---|
| Facts | Label and value rows; a value may carry a note (source and date of a verified value); values in the mono font when they are operational values; optional flow of steps (*Receiver → Demodulation → Decoding → Products*) |
| Settings | Groups of fields (switch, choice, number with unit, text, and a set chosen with checkboxes with *All* first, task 339); one sentence of help per field; the option key under the label in the Advanced mode only |
| Stages | Number, name, kind and state (or data types when there is no state) |
| Chips | Groups of short labels; an unsupported capability is drawn dashed |
| Events | Time, state mark and text, newest first |
| Text | A paragraph above any of the others |

## Settings groups and the interface mode

- The mode registry of ADR-026 decides each field. In the Simple mode an advanced field is not drawn,
  a group with no simple field is not listed, and one line at the end says *N more settings are shown
  in Advanced mode*. An advanced field the server finds a problem in is shown again.
- Long settings are navigated by group: groups open and close (*list-detail*, *table-panel*; the
  first is open), a group list beside the fields with one group shown (*item-page*), one level per
  group (*levels*).
- Save bar at the end of a Settings section: *No unsaved changes* or *N unsaved changes*, *Discard*,
  *Save*. Save follows ADR-035 decision 3 through the existing per-item save
  (`frontend/src/modules/configuration/itemSave.ts`).

## The four styles

All styles keep the application menu and header and draw one surface; the page title and purpose
stay above it.

- **List + detail** (`list-detail`). One surface split in two: on the left (280–340 px) a filter field,
  one row per item (state mark, name, description, state word) and the item count; on the right the
  header of the chosen item (name, state, tag, description, actions), its alert, the section tabs and
  the section. With no item in the route the first item is shown. Below 880 px it is replaced by
  *levels* when the preference is `auto`; chosen by hand, the list stacks above the detail.
- **Table + side panel** (`table-panel`). Search, an *All / Needs attention* filter and the add action
  above a full-width table (state, name and description, the summary columns, a quick action such as
  *Start* for a pipeline instance, an open button). Opening an item slides a panel of at most 620 px
  over the right side with a dimmed backdrop: header, actions, alert, sections as a segmented control,
  the section, the save bar. The backdrop, the X and Escape close it; focus returns to the row.
- **A page per item** (`item-page`). A plain list (state mark, name and description, summary in one
  line, state, chevron). An item opens its page: a back link, the large name with state and tag, the
  actions, the alert, the section tabs and the section on one surface; a Settings section shows the
  group list on the left and one group on the right.
- **Levels** (`levels`). One centred column (at most 780 px) of grouped lists. Level 0: title,
  purpose, search, the items, the add action as the last row. Level 1 (item): back link, name, state,
  description, alert, actions as round buttons, *Information* (the overview facts), *More* (one row per
  other section with a summary: *4 settings · 26 in Advanced*, *14 stages*, *3 events*). Level 2: a
  section; for Settings, one row per group. Level 3: one group of settings and the save bar.

  Implementation (task 326, `LevelsShell.tsx`): the route gives the level: no item is level 0; an item,
  or its first section (the *Overview*, drawn as *Information*), is level 1; any other section is level 2.
  The group of a Settings section (level 3) is component state of the section, so the edits made in one
  group survive a visit to the group list and to another group; the address stays that of the section, and
  the browser's back button leaves the section, not the group (a held change asks first). The back link of
  levels 1 and 2 is a link to the level above, so it behaves like the back button there; at level 3 it is a
  button to the group list. At level 2 the save bar appears while edits wait, so they are never stranded.
  The summaries of *More* count the fields the interface mode shows plus the ones only Advanced shows
  (*3 settings · 3 in Advanced*; *6 settings* in Advanced), the stages, the events, the values of facts, and
  list the group names of chips. Opening a level moves the focus to its heading; back at level 0 the row the
  item was opened from takes it again. Rows and back links are at least 44 px high in every window; the
  column is at most 780 px and centred. With the preference `auto` the host draws *levels* up to 880 px and
  *list-detail* from 881 px, again on every resize, with the address unchanged.

**Implementation of *table + side panel* (task 331, `TablePanelShell.tsx`, `SidePanel.tsx`).** The surface holds the toolbar (search,
the *All / Needs attention* filter with the two counts as buttons with `aria-pressed`, the add action), the table and the count. The
table is a real `table`: state (mark and word, with the reason), name (a button, with the description under it), one column per
summary column of the description, the quick action, and an open button (the chevron); a row is not a clickable `div`. *Needs
attention* means a *Warning* or *Error* state, or an alert whose tone is *attention* or *error* (`needsAttention`). The quick action
is the first action of the item marked `quick` in the description (`ItemAction.quick`; the Pipeline Manager marks *Start*); it is
drawn on the row with the name of the item in its accessible name (*Start main*), acts without opening the item, and the header of
the panel keeps the same action. Below 640 px the summary and quick columns are hidden (CSS), leaving state, name and the open button.
The panel (`role="dialog"`, `aria-modal`, named by the item) is rendered into `body` over a dimmed backdrop (the modal's `--overlay`),
at most 620 px wide and the whole width on a phone: a close X first in the tab order, the header of the item with its alert, the
sections as a segmented control (the same `Tabs`, so the arrow keys and the route work), the section with its groups opening and
closing, and the save bar kept at the bottom of the scrolling body. The item and the section follow the route, so the back button
closes the panel and a link opens it; an unknown section is said inside the panel, an unknown item replaces the table. The X, Escape
and a press on the backdrop (a press that starts inside the panel does not close it) ask the host to go to the list address, so the
unsaved-changes prompt of the host runs first (*Stay* leaves the panel and its edits as they were); when the panel is gone the focus
returns to the name button of its row, whichever way it closed. **Focus after a route change (task 331):** `AppLayout` moves the focus
to the main region after every route change; it now leaves the focus where the page placed it when that is inside a dialog or inside a
part marked `data-manages-focus` (the three shells that move the focus themselves set it). Before this the main region took the focus
back from the shells of *levels* and *table-panel* in a real browser (found by the phone audit; the component tests have no
`AppLayout`).

**Implementation of *a page per item* (task 332, `ItemPageShell.tsx`).** With no item in the address the style draws the list (the
other styles show the first item): one row per item, a button with the state mark, the name and the description, the summary columns
joined in one mono line (empty values left out), the state word, the reason of a *Warning* or *Error* and a chevron; under it the count
and the add action. An address that names an item draws its page on one surface: the back link (*Back to* the screen title), the large
name with state and tag, the description, the actions, the alert, the section tabs and the section. Opening an item moves the focus to
its name and going back to the list returns it to the row the item was opened from (neither happens on the first draw, so a page opened
from an address does not take the focus). A Settings section uses `GroupNavigation` `list` (`SettingsBody`): the group list on the left
with each group's field count, and under it the line of what only the Advanced mode shows (the same sentence as in the other styles,
drawn once); the chosen group is on the right, the first one at the start, and the edits of every group are kept while another is
shown. The save bar stays under the groups. Below 640 px the group list is replaced by a choice (*Group*, each option with its field
count) above the fields; the switch is made in script from the same width (`useMediaQuery`), so only one of the two is in the page.

## Routes

`/<module>/<item>/<section>`, both parts optional, for every style; the group of a Settings section
is not in the route. An unknown item or section shows the screen's *not found* state with a link to
the list. The style never changes the address.

Implementation (task 325): `CollectionScreen` (`frontend/src/shared/collection/`) reads the route
(`useParams`), resolves the item and section (`resolveRoute`: the first ones when the route names
none) and draws the shell of the resolved style; a style without a shell yet is drawn as *list-detail*.
Opening an item or a section pushes a history entry (`collectionPath`), so the back button returns. A collection in a tab of a
module (ADR-038 *Amendment 2*) has the tab as its base: `/<module>/<tab>/<item>/<section>` (task 341).
While a Settings section has unsaved edits, any change of path (a row, a tab, a link, the back button)
is held by `useBlocker` and the dialog *Leave without saving?* asks first (*Stay* / *Leave*).

## Screens

| Screen | Items | Sections | Absorbs |
|---|---|---|---|
| Receivers (SDR Manager) | local receivers, remote sources, configured receivers not detected, raw IQ files | Overview, Settings, Controls, Capabilities, History | the editors of Configuration → SDR, which keeps a link |
| Satellite Manager | satellite profiles | Overview (verified values with source and date), Transmissions, Receptions | — |
| Plugin Manager | compiled protocol plugins | Overview, Capabilities, Settings, Pipeline | — |
| Pipeline Manager | pipeline instances | Overview (with the flow), Settings (reception group first, then one group per stage), Stages, History | the editor that was in Configuration → Pipelines, which no longer lists it |
| Administration (users) | users of the station | Overview, Role, Sessions | the *Users* and *Sessions* tabs of Administration (task 333) |
| Retention Policies | retention policies | Overview, Settings, Runs | the policy editor of Configuration → Storage, which keeps a link (task 339) |
| Enhanced Product Rules | rules of the automatic enhanced products | Overview, Settings, Preview (Advanced) | the rules of the *Enhanced products* panel of Configuration → Images, which keeps a link (task 340) |
| Antenna Alignment → Satellite (a tab) | satellites to point at, built-in and the operator's | Overview, Orbital elements, Settings (operator) | the edit dialog of a satellite, and the tracked satellites of the Orbit tab, which keeps a sentence and a link (task 341) |
| Others | see the audit below | | |

### Receivers (task 327)

`SdrManagerPage` (`frontend/src/modules/sdr-manager/`) describes the screen; the items are the devices of
`GET /api/v1/sdr/devices` (detected, remote sources, configured and not detected) followed by the entries of
`sdr.devices` and `sdr.remoteSources` the list does not have. State: the standard state of the device, with
the reason in words (*Reconnecting: attempt N*, *Not detected*, *Disconnected*); a source whose driver the
build cannot open shows that driver's state. Summary: connection (*On this computer* or the protocol),
address or masked serial, the reception that uses it. Actions of the chosen item: *Connect* (*Reconnect now*
for a source that is waiting or failed), *Disconnect*, *Read from the device* (unknown capabilities, free
receiver), *Search again* (not detected), *Test connection* (remote), *Remove* (asks first). The toolbar holds
*Refresh*, the time of the last search and its outcome; *Add a remote receiver* keeps its dialog of task 295.

- **Overview**: state, driver, connection (the remote facts: address, state with the countdown, last
  failure, receiver behind the address), masked serial, manufacturer, firmware, used by, temperature, lost
  samples, last failure, last search; the data rate and the read-only notice of a remote source.
- **Settings**: the receiver dialog of task 295 in three groups (`receiverSettings.ts`): *Connection* (the
  remote connection, starting, reconnecting), *Reception* (*Apply these settings*, frequency typed in MHz,
  sample rate, bandwidth, format, gain mode and the fields of the chosen mode, AGC, Bias-T) and *Calibration*
  (the settings the driver declares for the model). Each field has its mode in `RECEIVER_SETTING_MODES` of the
  registry; a value the driver fixes or does not have is a fact; the recommendations of task 296 are in the
  help of the sample rate and the bandwidth, the suggested rate is marked in its choices; the network estimate
  of a remote source is a fact above the groups (from the stored rate). The save turns the changed fields
  back into this entry of `sdr.devices` and this row of `sdr.remoteSources` (`applyReceiverChanges`), asks
  before switching the Bias-T on, and goes through the per-item save of Configuration (`useItemSave`:
  validation, confirmation of a change that affects the reception); the problems of the server are put on
  their fields (`placeProblems`). Read only with `config.view`; saved with `config.change`.
- **Controls** (with `sdr.control`): the live controls of an open receiver (`ControlsCard`, applied at once,
  no save bar); a closed receiver says to connect first. This section is beyond the four of the table: the
  live tuning existed in the SDR Manager and is not a stored setting.
- **Capabilities**: where they come from, the supported and unsupported features as chips (unsupported
  dashed), the accepted values as facts.
- **History**: the connection changes the screen sees while it is open (`connectionHistory.ts`: life
  cycle, state, attempt, reason; at most 20 per receiver). The station keeps no connection history; the
  section says so.

### Satellite Manager (task 329)

`SatelliteManagerPage` and `satelliteDescription.tsx` (`frontend/src/modules/satellite-manager/`). Items are the profiles
(`/satellite-manager/<profile>/<section>`); the state is the standard state of the operational status (transmitting
*Available*, standby *Warning*, not transmitting *Stopped*, decommissioned *Unsupported*) with the status in words as the
reason; the tag is *Active* (a pipeline uses it) or *Suggested*; a synthetic profile has an alert saying so. Summary: orbit
and position, downlink frequency in effect, protocol plugin. The action *Select as active satellite* (`satellites.manage`) is
the disabled *Active satellite* once it is the one of pipeline `default`; it keeps the revision check, the conflict notice
and the not-transmitting notice of before. Above the list (the toolbar): those notices, the files not accepted, the overrides
that match nothing, and the active satellite of each pipeline.

- **Overview**: operator, profile version, orbit, longitude or orbital data reference, operational status, each verified value
  with *Source* and *Checked on* as its note; who selected it.
- **Transmissions**: one block per transmission: frequency in effect (an operator override is marked, with the verified one and
  its source and date as the note), polarization, symbol rate reference, protocol plugin.
- **Receptions**: the pipelines that use the satellite as their active one (the satellite API names no other reception).

### Pipeline Manager (task 330)

`PipelineManagerPage`, `instanceSections.tsx` and `instanceSettings.ts` (`frontend/src/modules/pipeline-manager/`). Items are the
instances the station lists, followed by the receptions saved in `pipelines.instances` that it does not list yet (*Stopped*, reason
*Not applied yet*) (`/pipeline-manager/<instance>/<section>`). State: the standard state with the reason in words. Tag: *Autostart*,
*Manual start* or *With the passes*. Summary: receiver, satellite, start. Alert, in this order: a refused command or removal; the
last error, with *Open the receiver* (`/sdr-manager/<source>`) when the source is not ready (the error `pipeline.source_not_ready`,
the reason *noInput*, or a receiver not detected, failed or disconnected); *The receiver is not ready* with the same link; *Restart
needed*. Actions: *Start* (disabled while it runs), *Stop*, *Restart* (for an instance the station lists), *Duplicate* and *Remove*
(asks first; refused while it runs or starts), with `config.change`. *New reception* (the *add* action) keeps the dialog of task 297
(`ReceptionDialog`); `/pipeline-manager?new=reception` opens it on arrival.

- **Overview**: plugin, pipeline, receiver (a link to it, its state as the note), satellite, start, the pass margins, state with
  *since*, *Restart needed*, the last error (code and server text, its translation and time as the note); the flow *Receiver
  (state) → Demodulation → Decoding → Products*.
- **Settings**: the entry of `pipelines.instances` in groups (`instanceSettingsGroups`): *Reception* (plugin, pipeline, receiver,
  satellite, *Start*: by hand, with the station or with the passes, and the two margins while it starts with the passes);
  *Products* (*Record the IQ of each pass* while it starts with the passes, and the stage parameters `PIPELINE_PRODUCT_PARAMETERS`
  lists: *Fill missing lines*); then one group per stage with parameters. A parameter's label is its translated description, its
  unit is drawn after the value, its help says the default and, when it is not live, that it applies when the reception restarts;
  the key `<stage>.<parameter>` is under the label in the Advanced mode. Save: changes that are only live parameters of a running
  instance, or only parameters of a stopped one, go to `PUT /api/v1/pipelines/{name}/parameters` (applied at once and stored by the
  station); anything else (a reception field, a parameter that is not live while it runs) goes back into this entry
  (`applyInstanceChanges`; a new plugin takes its first pipeline and drops the parameters and a satellite it does not support,
  `withNewPlugin`) and through the per-item save of Configuration (`useItemSave`: validation, the reception confirmation); a running
  instance then reports *Restart needed* and *Restart* is offered. The server's problems are put on their fields
  (`placeInstanceProblems`). Read with `config.view`; without it, only the parameters of the running instance are shown, with the
  values in effect. A choice with one value (a plugin with one pipeline) is drawn as a fact.
- **Stages**: name and version (or *not built yet*), kind and state, from `GET /api/v1/pipelines/{name}`.
- **History**: the state changes of the run, newest first, with their reason.

**Configuration has no Pipelines section (task 330; owner correction 2026-12-24).** The receptions are edited only in the Pipeline
Manager; the section, which held one sentence and a link, is not listed (`UNLISTED_SECTIONS` in `shared/interfaceMode/registry.ts`,
with `alerts`, whose rules, noise and channels are edited in Alerts), and an old `?section=pipelines` address opens the first
section. `/configuration?section=pipelines&new=reception` redirects to
`/pipeline-manager?new=reception` in the Advanced mode and keeps opening the simple *Reception* setup in the Simple mode; *Open in
advanced mode* of a reception in the simple setup links to `/pipeline-manager/<name>/settings`.

**Raw IQ files (task 328).** Each file declared in `sdr.playbackFiles` is an item with the id `file:sn:<name>` (the
receiver the file driver lists for it; a declared file the list does not have yet follows the other configured
receivers, *Not detected*). Summary: *Raw IQ file*, its path, the reception (`pipelines.instances`, `source.file`) or
pipeline that uses it. Overview: the usual facts plus the group *File* (path, format, sample rate, center frequency,
used by). Settings: one group *File* (`playbackSettings.ts`): path, sample format, sample rate and center frequency
in MHz, with the checks of the dialog before the save and the server's problems on their fields; the name is a fact
(a rename is a remove and an add). *Remove* asks first and says the file itself is not deleted. *Add a raw IQ file*
(toolbar) keeps the dialog of task 206 (`PlaybackFileDialog`). A file the file driver lists that is not declared (a
SigMF recording) says it has no settings. The live Controls are not offered for a file. Every receiver, remote
source and raw IQ file option of the schema is editable here; a test walks the options (`sdrManager.test.tsx`).

**Configuration → SDR (task 328)** edits no receiver: where the editors were, one sentence and a link to the SDR
Manager, in both modes; `scanIntervalSeconds`, `simulatedDevicesEnabled` and `maxConnectedDevices` stay with the
section's *Save*, which keeps `devices`, `remoteSources` and `playbackFiles` as stored. The address
`/configuration?section=sdr&receiver=<id>` redirects to `/sdr-manager/<id>/settings`.

The *add* action of a screen description is drawn by every shell: a button under the list in *list + detail* (the
*levels* style draws its own row) and in the empty state.

Extensions of the shared parts made for it: `ScreenDescription.toolbar`; the `live` block kind; a field's
`check` (holds the save) and `shownWhen` (drawn only while another field holds a value, not counted as
hidden); a decimal comma reads as a point; the blocks of a section are keyed by kind, so a notice that
comes or goes above the Settings block keeps its edits.

### Audit of the other screens (task 333)

Rule: a screen or section whose subject is a list of records of one kind, each with its own state, settings or actions, is a
collection screen; a log or stream, a read-only report, a gallery or viewer, a chart, and a form of section-wide options are not.
Every module of the registry (`frontend/src/app/modules.ts`) and every section of Configuration was checked.

| Screen or section | Decision | Reason |
|---|---|---|
| Dashboard | Not a collection | An overview of the station, not a list (ADR-038 decision 1) |
| Receivers (SDR Manager) | Collection | Tasks 327, 328 |
| Spectrum Analyzer | Not a collection | A live view of one receiver |
| Antenna Alignment: Station, Antenna, Pointing, Phone, Signal, Assistant | Not a collection | Alignment pages (forms, gauges, a guided flow), out of scope of ADR-038 |
| Antenna Alignment: Satellite (built-in and defined for pointing) and Orbit (tracked satellites and their elements) | Collection, migrated (task 341) | Records of one kind with facts, a state (the age flag of the elements, the target), actions (select, edit, remove, position now) and an add dialog. One collection in the Satellite tab with the elements as a section ([below](#antenna-alignment-satellites-task-341)); the Orbit tab keeps its section-wide subjects |
| Antenna Alignment: alignment log (Signal page and assistant step 6) | Not a collection | A log of readings the operator records, newest first, with a comparison of two entries; an entry has no state, settings or sections (adding keeps its dialog, ADR-035) |
| Reception History | Not a collection | A history of thousands of runs, paged, filtered and sorted on the server with the view in the address; the shells hold every item in memory and filter by name. Its detail (`?id=`) stays a page |
| Reception Quality | Not a collection | Charts over a time range |
| Satellite Manager, Plugin Manager, Pipeline Manager | Collection | Tasks 329 and 338, 325, 330 |
| Latest Images, Image Gallery, Image Viewer, Image Comparison, Image Animation | Not a collection | Images: gallery, viewer and players (ADR-038 decision 1) |
| Product Catalog | Not a collection | A read-only reference grouped by satellite with a search; a channel has no state, settings or actions of its own |
| Image Enhancement | Not a collection | A tool on one image; its saved versions and processing history are lists inside that tool |
| System Monitor | Not a collection | Measurements and their history |
| Logs | Not a collection | A log stream and its history |
| Administration: users | Collection, migrated (task 333) | Users with a state, a role, sessions and actions; [below](#administration-users-task-333) |
| Administration: first access | Not a collection | A form shown while no administrator exists |
| Configuration → General, Network, Interface, Security, Database, Monitoring, Processing, Plugins | Not a collection | Section-wide options; the host and network lists and the profile overrides are key → value rows of the structured editors (ADR-035 decision 5); the plugin option is one option of the section (Plugin Manager lists the parameters as facts) |
| Configuration → Reception (Simple mode) | Not a collection | The guided simple setup (ADR-023); its receptions link to the Pipeline Manager (task 330) |
| Configuration → SDR, Pipelines | Link (decision 8) | Tasks 328, 330 |
| Configuration → Satellites | Not a collection | The active satellite of each pipeline and the frequency overrides are key → value tables; the profiles are the Satellite Manager's, which shows an override on *Transmissions* |
| Configuration → Antenna | Not a collection | Edited by the Antenna Alignment pages; the form keeps it |
| Configuration → Storage: retention policies (Advanced) | Collection, migrated (task 339) | Policies with an enabled state, a schedule, a preview, a run and a history of runs. Now the module *Retention Policies* ([below](#retention-policies-task-339)); the section keeps its options and *Cleaning up stored files* (Simple) |
| Configuration → Storage: backups | Not a collection | Stored files with four row actions (download, verify, restore, remove) and no settings or sections; the operations are section-wide (one at a time, the outcome of the last, a file chosen on the computer) |
| Configuration → Images: rules of the automatic enhanced products | Collection, migrated (task 340) | Rules with an on/off state, what each made, an editor, preview, duplicate, remove and back-fill. Now the module *Enhanced Product Rules* ([below](#enhanced-product-rules-task-340)); the master switch, the runner counters, the back-fill progress and the public gallery stay in the section |
| Configuration → Images: public gallery | Not a collection | One option of the section (`images.publicGallery`) edited as a form |

A collection that is not a module becomes a module of the registry with `collection: true` (ADR-038 *Amendment 1*, task 339,
accepted by the owner on 2026-11-26): the retention policies are the module *Retention Policies*; the rules of the enhanced
products the module *Enhanced Product Rules* (task 340). A collection that is one tab of a module is drawn in that tab, with routed
tabs (ADR-038 *Amendment 2*, task 341): the satellites of Antenna Alignment.

### Administration: users (task 333)

`UsersScreen.tsx` (`frontend/src/modules/administration/`), drawn by `AdministrationPage` once an administrator exists (the first
access and the *Administration is not available* states are unchanged). Items are the users (`/administration/<user>/<section>`,
the user name as the id: names are unique and safe in an address). State: *Available* while enabled, *Stopped* with the reason
*Disabled*. Tag: *You* on the signed-in user. Alert (information): *Must change password*. Summary: role, last sign-in, live
sessions. Actions, with `users.manage`: *Disable* (asks) or *Enable*, *Reset password* (its dialog), *End sessions* (asks; disabled
with no session) and *Delete* (asks; the list opens after it). *Add user* keeps its dialog and opens the new user. The toolbar holds
*End every other session* (asks, says how many end).

- **Overview**: role, what the role allows, state, password (*Must change password* or chosen by the user), created, last sign-in,
  sessions.
- **Role**: the sentence that the station keeps one enabled administrator, then one Settings group with the role (a choice, simple
  in both modes). The save asks first (*Change the role of …?*, the sessions of the user end); *Cancel* keeps the edit; a refusal of
  the server (the last administrator) is shown in the section. Without `users.manage` the role is a fact.
- **Sessions**: the live sessions of that user (`GET /api/v1/sessions` filtered by `userId`), a `live` block: device, address,
  signed in, last used, latest end, *This session*, *End session* (asks; disabled for the caller's own). With none it says the user
  is not signed in anywhere; a failed read shows its error with a retry inside the section.

The former *Sessions* tab listed every session of the station on one table; each session is now in its user's section, and the
number per user is a summary column. The API and the permissions are unchanged.

### Retention policies (task 339)

`RetentionPoliciesPage`, `policySettings.ts` and `RetentionDialogs.tsx` (`frontend/src/modules/retention-policies/`), the module
`retention-policies` of the registry (System group, Advanced mode, permission `config.view`; ADR-038 *Amendment 1*). Items are the
policies of `GET /api/v1/storage/retention` (`/retention-policies/<policy>/<section>`, the identifier as the id: lowercase letters,
digits and hyphens). State: *Stopped* (reason *Disabled*) while disabled; enabled, *Running* while its run is in progress (the
`runningPolicy` of the status) and *Available* otherwise. Tag: the action (*Delete*, *Compact (lossless)*). Description: what it acts on
(files, satellites, types, status, rule). Summary: the limit in words, the schedule, the last run (time and outcome). Actions, as the
panel had them: *Enable…* (only through the preview dialog, which sends the digest of that preview) or *Disable* (at once), with
`storage.manage`; *Run now…* (through the preview; disabled while the policy is disabled or any run is in progress; the quick action
of *table-panel*), with `retention.run`; *Remove* (asks; no file is deleted; the list opens after it), with `storage.manage`.
*Add policy* keeps the editor dialog of task 257 (`RetentionPolicyForm`, ADR-035) and opens the new policy. The toolbar holds the
introduction, the state of the retention service with its reason, *Refresh* and the next scheduled evaluation. The preview dialog is
unchanged: the files, oldest first, at most 50 (`PREVIEW_ROWS`) and how many more, a missing file and the derived versions said, the
estimate of a compaction.

- **Overview**: the policy in words (`policySentence`), then identifier, state, action, what it acts on, the limit, the schedule and
  the last run with its counts as the note.
- **Settings** (with `storage.manage`; otherwise one sentence says the permission is needed): the fields of the editor in four groups
  (`policySettingsGroups`): *Policy* (the identifier as a fact, name, action), *Files it acts on* (files, satellites, product types,
  status, rule of the enhanced products), *Limit* (criterion and the number of each criterion with its unit), *Schedule* (check every,
  period). The sets are checkbox lists with *All* (the `choices` control); a field that does not apply is not drawn (`shownWhen` with a
  test of several fields: a compaction has no files, status or criterion choice and its number is an age; the rule only for derived
  versions; one number for the criterion in effect). The save turns the changes into the policy as the editor does
  (`formWithChanges`: a compaction acts on the received products by age with no status), checks it as the editor does (`draftOf`:
  the problems on their fields), and sends it alone (`PUT …/policies/{id}`); the server's problems are put on their fields by path
  (`criterion` on the number in effect). A sentence above the groups says a policy whose files or limit change is saved disabled. When
  the lists cannot be read, a sentence says so and the stored choices stay visible. The live sentence under the editor is in the
  *Add policy* dialog; the Settings section shows the stored policy in words in its Overview.
- **Runs**: the runs of the policy among the latest 100 of the station (`RUN_ROWS`; the API filters no policy), newest first, as
  events: the outcome as a state (*Completed* Available, *Stopped*, *Interrupted* Warning, *Error* with its detail, in progress
  Running), who started it, the rule, files removed or compacted, space released, files left as received and errors. The former
  panel showed the latest 20 runs of every policy in one table; a run of a removed policy is no longer listed.

**Configuration → Storage (task 339)** keeps `retentionIntervalMinutes` and the other options with its *Save* (the policies are sent as
stored), the *Cleaning up stored files* panel of the Simple mode (its four choices are policies under fixed identifiers and are items
of the screen) and the backups; where the editor was, the Advanced mode shows one sentence and a link to the screen (`RetentionMoved`).

Extensions of the shared parts made for it: the `choices` control of a Settings field (`SetChoice`, a value that is a list; the draft
is the sorted list, so an edit back to the stored set is no change) and a `shownWhen` that is a test of the values the block holds
(`SettingCondition`).

### Enhanced product rules (task 340)

`EnhancedProductRulesPage`, `ruleModel.ts` and `RuleDialogs.tsx` (`frontend/src/modules/enhanced-product-rules/`), the module
`enhanced-product-rules` of the registry (Images group after Image Enhancement, **Simple** mode, permission `images.view`; ADR-038
*Amendment 1*). Items are the rules of `GET /api/v1/images/enhanced-products` (`/enhanced-product-rules/<rule>/<section>`, the
identifier as the id). State: *Warning* with *Cannot run* and the problem of the server when the rule cannot run; *Stopped* (reason
*Off*) while off, or (reason: the master switch is off) while the master switch *Colour images like Goestools* is off; *Running* while
the back-fill of the station works on it; *Available* otherwise. Tag: the product kind. Description: what it reads (satellites,
regions, channels, Level 2+ products or the channels a recipe needs). Summary: what it makes, what it made since the start, when it
last made something. Actions, with `images.process`: *Switch off* or *Switch on* in both modes (the quick action of *table-panel*;
the rule is saved with its flag, as the switch of the former panel did); in the Advanced mode also *Preview on a recent image* (opens
the Preview section and runs it), *Duplicate* (the editor dialog with a copy; disabled at the limit of rules), *Back-fill* (the
dialog of task 249: a UTC range, the count, the start; disabled while a back-fill runs or the rule cannot run) and *Remove* (asks;
the list opens after it). *New rule* (Advanced, `images.process`, below the limit) keeps the editor dialog with its preview of the
unsaved rule and opens the new rule. The toolbar holds the state of the master switch with a link to Configuration → Images, the
progress of a back-fill with *Cancel the back-fill* (Advanced), *Reset to the defaults* (asks; Advanced), the limit when it is
reached, the Simple mode hint, and the link to Image Enhancement.

- **Overview**: one sentence (what it makes from what it reads), then identifier, state, kind, what it makes, what it reads, map
  layers and their colour, legend, the wait (a recipe of several channels), made, last made, the last problem and why it cannot run.
- **Settings** (with `images.process`; otherwise one sentence says the permission is needed): the fields of the editor in four groups
  (`ruleSettingsGroups`): *Rule* (identifier as a fact, name, kind), *What it makes* (type, colour table, the steps as JSON in a box
  of six lines, the recipe of a composition or of a composite, the wait), *Images it reads* (satellites, regions as a set with *Any
  region*, channels, Level 2+ products), *Map layers and legend* (three switches, the colour, the legend). Fields that do not apply are
  not drawn (`shownWhen`: the colour table, channels and products of a chain, the steps of *Other steps*, the recipe of its type, the
  wait of a recipe). The keys `images.enhancementRules.<rule>.<option>` are not in the mode registry, so every field is advanced: the
  Simple mode shows the hidden count. The save builds the rule as the editor does (`formWithChanges`, `buildRule`: the problems on their
  fields) and sends it alone (`PUT …/rules/{id}`) with its on/off flag unchanged; the server's problems go to their fields by path
  (`optionOfProblem`: `recipe.example` to the recipe in effect, `recipe.steps` to the colour table or the steps).
- **Preview** (Advanced, `images.process`): what the stored rule makes of a recent image it selects (`POST …/preview`, 512 px), with a
  link to that image, or the reason there is none. The editor dialog previews an unsaved new rule; an edit in Settings is previewed
  once saved.

**Configuration → Images (task 340)** keeps the master switch (a field of the form, with its *Save*), the *Enhanced products* panel with
the state, the notes, the counters of the runner and the progress of a back-fill (one at a time for the station, with *Cancel* in the
Advanced mode), and the public gallery; where the rules were, one sentence and a link to the screen.

Extensions of the shared parts made for it: the `text` control takes `lines` (a box of that many lines in the mono font) and a field
drawn as a fact (one choice) shows the problem the server found in it.

### Antenna Alignment: satellites (task 341)

`SatellitePage.tsx` (`frontend/src/modules/antenna-alignment/`), drawn by the *Satellite* tab of `AntennaAlignmentPage` through
`CollectionScreen` with `embedded` (ADR-038 *Amendment 2*, shape (a) of the task). **Host.** `embedded` draws no page header (the
module's header and tabs are above it), only the purpose (`.collection-purpose`) and the toolbar; the base of the addresses is the tab,
`antenna-alignment/satellite` (`collectionPath` keeps each part of a base, `collectionIdPrefix` turns its `/` into `-` for the element
ids). **Tabs with addresses.** The module is `tabbed` in the registry: route `/antenna-alignment/:tab?/:item?/:section?`; the Station is
at `/antenna-alignment` (`/antenna-alignment/station` too), every other tab at `/antenna-alignment/<tab>`; a tab change pushes an entry, an
address naming no tab is replaced by the base. The field mode asked for the Signal tab lasts one visit (leaving the tab drops it, the back
button too). The full-screen *Point* view is state of the page, as before.

Items are the satellites that can be pointed at (`candidates`: the built-in profiles first, then the operator's;
`/antenna-alignment/satellite/<satellite>/<section>`, the identifier as the id). State: *Error* (reason: the stored elements cannot be
used) when its set is invalid; *Stopped* with the verified status as the reason when that status is not *transmitting*; *Warning* with
the age reason when its elements are older than the warning age; *Available* otherwise. Tag: *Built-in* or *Defined by you*, with
*· Target* on the selected one. Description: the orbit with the longitude, or with the NORAD number. Summary: orbit, NORAD number,
visibility from the station. Alert (the target only): below the horizon, or not transmitting. Actions: *Point at this satellite*
(primary, the quick action of *table-panel*; *Selected* and disabled on the target), *Edit* (opens Settings) and *Remove* (asks; says when
it is the target, which is then cleared; the list opens after it) for an operator satellite, all with `config.change`; *Position now*
for a usable set (opens *Orbital elements* and calculates); *Delete the elements* (asks) with `satellites.manage`. *Define a satellite
for pointing* keeps its dialog (task 297, ADR-035, now for a new satellite only: the limit of 16 and the identifier checked before the
request) and opens the new satellite. The toolbar holds the station hint, the line of the target (*Pointing at …*, a target no longer
listed, or none), the conflict with *Reload*, the satellites a built-in one hides, the outcome of the last save, the visibility note and a
link to the Orbit tab.

- **Overview**: source (*Built-in, verified* or *Defined by you, pointing only*), orbit, longitude and NORAD number with the source and
  date of the verified value as the note, status, visibility from the station, notes.
- **Orbital elements**: the elements stored for the satellite's NORAD number (the orbital overview, read beside the configuration and
  the profiles; while it is read a loading indicator, a failure an error block with its retry, in the section only). Facts: state of an
  unusable set, epoch, age with the *Fresh* badge or the *Warning* state, source, fetched, format, geosynchronous, inclination,
  eccentricity, mean motion, and the original text in a closed `details`. A live block: the UTC time of the position (empty is now; one
  field for the screen), *Position now* and the position (`PositionView`) or the error by code. No elements: one sentence (no NORAD
  number, or none stored and how to get them).
- **Settings** (an operator satellite, with `config.change`): one group *Satellite*: identifier (a fact), name, orbit, longitude
  (geostationary) or NORAD number (other orbit), notes in three lines; every field simple (`mode: 'simple'`, the dialog was in both
  modes). The save checks the satellite as the dialog does (`satelliteFromForm`: problems on their fields) and stores the `antenna`
  section with that satellite replaced and the others, the target and the other pointing keys as stored; the server's problems go to
  their fields (`fieldOfPath`), a conflict is said in the save bar and the toolbar.

**Orbit tab (task 341)** keeps the network policy, the refresh and its report, the upload, and the sets that no satellite tracks (time
field, facts, *Position now*, delete). Where the tracked satellites were, one sentence says how many there are and that their elements
are on the Satellite tab, with a link (`orbit-moved`). Each save of the satellites reads the orbital overview again, as the tracked list
follows them.

## Full-screen field modes (phone)

Common rules: opened by one large button on the *Phone* and *Signal* tabs of Antenna Alignment; a
dark view in the theme's dark tokens whatever the theme; no application menu or header; top bar with
X (leave), the satellite and receiver, and one more icon button; a segmented control *1 · Point /
2 · Signal* switches mode inside the view; the screen is kept on (the existing wake lock and its
messages); the Fullscreen API is used where it exists, otherwise a fixed view of `100dvh`; the view
adds a history entry so the back gesture leaves it; touch targets of at least 44 px; texts from the
catalog in both languages.

**Point.** From top to bottom: one large instruction in the accent colour (*Turn right 23°*, then
*Raise 6°*, then *On target*), with the other axis on the second line; a compass dial of about 300 px
whose ring turns with the heading, with a fixed mark at the top and the target azimuth as a dot on the
ring, the heading in large mono figures in the centre with the target under it; a horizontal tilt
level with the ±3° band marked, the current tilt, the instruction and the target; the *Go to signal*
button; one line saying the values are estimates from the phone sensors. Amber while outside the
tolerance, green when both axes are within it. The tolerance is the beamwidth estimate when the
alignment has one, otherwise ±3°, as on the current Phone tab. Calibration opens from the top bar.

**Signal.** From top to bottom: an arc gauge with the quality percent in large mono figures, the word
(*WEAK*, *FAIR*, *GOOD*, *EXCELLENT*) in its colour, marks at the thresholds (defaults 35, 65, 90) and
a dot at the best value of the session; the trend (*Getting better*, *Getting worse*, *Steady*); a line
of the quality over the last minute (new: kept in memory only, never stored); one row with *Viterbi per
frame* against its goal of 500 and the SNR in dB; at the bottom the gain with large − and + buttons
(1 dB per tap, its range under the value) and *Record this position*; one line saying the quality is an
indicator to compare positions, not a calibrated measurement. A bottom sheet, opened from the top bar,
holds the tone, the vibration, the gain control in use, the bias tee and the other switches of
ADR-029, the colour thresholds and the link to the full Signal page. Every state of the current field
mode stays: no reading, waiting for the first reading, receiver closed, gain refused with *Restore* and
*Keep*, the persistence note.

### Implementation of the shell and of Point (task 334)

- **Shell** (`FieldView.tsx`, shared with task 335): a `role="region"` layer fixed at `inset: 0` and `100dvh`,
  `z-index` 55, with the interface tokens mapped onto the `--field-*` tokens of `tokens.css`, which hold the
  values of the dark theme in both themes (`styles/components/field-view.css`). While it is open the module
  renders only the view; leaving returns to the tab that was selected. The top bar has the X, the satellite
  (and, from task 335, the receiver) as one line, and one icon button; below it the *1 · Point / 2 · Signal*
  control (two buttons with `aria-pressed`), the content, and the line of the screen lock with the messages of
  the field mode (`antennaAlignment.field.wake.*`).
- **Browser side** (`useFieldSession.ts`): `requestFullscreen()` on the document element where it exists (the
  document element, not the view, so that dialogs rendered into `body` still show); iPhone Safari has no such
  API and only the fixed layer applies. One history entry carries the key `swrFieldView`; a pop of the history
  (the back gesture) or the browser leaving full screen leaves the view; the X calls the same exit and the
  entry is removed with `history.back()`. The instances that follow each other (the mode switch) share one
  session, left one microtask after the last one unmounts.
- **Bottom sheet** (`FieldSheet.tsx`): rendered inside the view (not in a portal, so it also shows in full
  screen), the rest of the view `inert` while it is open, focus into the sheet and back to the button that
  opened it, Esc, the close button and a tap on the dark area close it.
- **Point** (`PointField.tsx`): reads the configuration, the satellite profiles and the pointing of the saved
  target, and uses the model of the Phone tab (`phonePointing.ts`, also used by `PhoneAlignment`): the
  instruction is the first axis outside the tolerance, the azimuth first, then the elevation, the other axis
  on the second line; both inside gives *ON TARGET* in green with the tolerance on the second line. A missing
  reading says why (no heading yet, no tilt yet, declination needed), and the status of the sensors
  (*Unsupported*, not a secure page, waiting, relative sensor) is shown as on the tab. *Start sensors* is a
  button, since some phones ask a permission on a tap. The compass dial is `HeadingDial`, the tilt level is
  `TiltLevel` (0° to 90°, the band around the target, a thick marker for the tilt and a dashed tick for the
  target). Calibration opens in the sheet from the top bar. *Signal* (the control or *Go to signal*) opens the
  Signal mode (task 335).

### Implementation of Signal (task 335)

- **Where it lives.** `FieldSignal.tsx` is the content of the Signal mode, drawn in the shell of task 334 (`FieldView`) with
  `mode="signal"`. The Signal tab's *Field mode* button, the assistant and the *Signal* control of the Point mode all open it
  (`SignalPage`, `initialField`); it is on screen from the first render, with a loading or error state inside the shell
  (`FieldSignalWaiting`) while the receivers are read, so a change of mode never leaves full screen. The X and the *Full page*
  button of the sheet return to the full Signal page; the *1 · Point* control opens the Point view (`onOpenPoint`).
- **Top bar.** The satellite of the running pipeline that reads from the chosen receiver (`useRunningSatellite`, the same rule as
  the band of the full page) and the receiver, as one line; the icon button opens the options sheet.
- **Content, top to bottom.** The arc gauge (`FieldGauge.tsx`): a half circle from 0 % to 100 % filled to the score in the colour
  of its word, a mark at each threshold (`data-mark`), a dot at the best score of the visit, the percent and the word written in
  the middle, and `role="meter"` with the value text on the wrapper. The line saying where the score comes from; the trend and the
  best; the line of the last minute (`QualityLine`): one reading a second, at most 60 of them (`LAST_MINUTE_READINGS`), held in
  component state only, never stored; the *Viterbi per frame* tile with its goal of 500 and the SNR tile in one row; the
  *Restore* and *Keep* actions with the persistence note; the indicator line.
- **Dock.** Fixed at the bottom while the content scrolls: the gain with the large − and + buttons and its range, the line that says
  what the receiver does (locked and why, at a limit, receiving), *Record position* with its confirmation, and the refusal of a
  command with its reason. Every state of the earlier field mode is kept: no reading, waiting, receiver closed, no source, no
  receiver, gain refused, the persistence note.
- **Options sheet** (`FieldSheet`): tone and vibration (off by default), the stage the gain buttons move (receivers that set the
  gain by stage), the AGC and Bias-T switches of ADR-029 with their locks and the Bias-T confirmation, the colour thresholds
  (applied at once to the marks and the words), and the *Full page* button. Behaviour, defaults and permissions are those of the
  earlier field mode; only the place changed. `ReceiverPanel` of the full page is composed from the same parts
  (`GainControls`, `GainExtras`, `StageChoice`, `ReceiverSwitches`) and looks as before.
- **Leaving.** The live gain is read while the view is open: leaving it, by the X, the *Full page* button, the *Point* control or
  the back gesture, puts the configured gain back unless *Keep this gain* was pressed, as before.

## Tests

- A shared helper renders a screen description in the four styles and checks, in each: the items and
  states, the alert and its link, the actions, every section, the Simple and Advanced settings with the
  hidden count, the save and discard of one item, the unsaved-changes prompt, and the route.
- Component tests of the preference resolver at 880 and 881 px and of the stored values.
- The phone audit at 360 × 740 px on every route keeps passing; the two field views are added to it (task 336: the *Point* and the
  *Signal* view, in both themes, in `e2e/mobile-layout.spec.ts`), and the satellites of Antenna Alignment (task 341: the list,
  a satellite, its *Orbital elements* and the Orbit tab, at their addresses, in *levels*).
- The cross-style end-to-end spec (task 336, `e2e/layout-styles.spec.ts`, the real binary, Edge): the four collection screens the
  test station serves (Plugin Manager, Receivers with the simulated receiver, Satellite Manager, Pipeline Manager with one
  declared reception) in the four styles, in both themes, at 1440 × 900 and 360 × 740 (64 cases). Each case opens the list, opens
  the first item from it with the style's own control, opens a section from its address, and checks the address (the style never
  changes it), no horizontal scroll and no `axe-core` violation at each step, in the Advanced mode. A second group saves one
  receiver's setting (*Wait before the first attempt*) in each style at both widths, confirms the reception question, and finds the
  value again after a reload (8 cases). Administration is not in it: the test station has no administrator, so its address shows
  the first-access form; its four styles are covered by `administration.test.tsx`. Retention Policies is not in it either: the test
  station has no policy, so its address shows the empty state (the phone audit covers that route); its four styles are covered by
  `retentionPolicies.test.tsx`. Enhanced Product Rules is not in it: its list is covered at 360 px by the phone audit (the test
  station has the default rules) and its four styles by `enhancedProductRules.test.tsx`. The satellites of Antenna Alignment are
  not in it: the phone audit covers their addresses and `satellitePage.test.tsx` their four styles; the embedded host and a base that
  is a tab are in `layoutStylesContract.test.tsx` (task 341).
- Real phone checks of the field views (Android Chrome with the Fullscreen API, iPhone Safari with the
  fixed view) are recorded by tasks 334 and 335.

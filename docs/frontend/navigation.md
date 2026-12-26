# Navigation

## Layout

- Side menu (rail) fixed on the left, 252 px; content on the right (implemented by `Shell`, task 021: [../modules/frontend.md](../modules/frontend.md#layout-and-routing)).
- Fixed top bar with the breadcrumb; on mobile, also the button that opens the menu.
- Content: page header (title, subtitle, actions) followed by cards in a vertical stack. A collection
  screen (ADR-038) draws one surface instead, in the layout style of the browser, and its address
  names the chosen item and section: `/<module>/<item>/<section>`, both optional
  ([layout-styles.md](layout-styles.md#routes)). The modules with `collection: true` in
  `app/modules.ts` get the route `<module>/:item?/:section?`; the menu item stays active on every
  address below the module.
- Below 880 px the menu becomes an overlay drawer. Above that, it can be collapsed to icons only
  (choice remembered in the browser), with the item name as a tooltip.

## Side menu

This section describes the variant `classic`. The default is `story`; it and three others draw the same registry and the same routes as groups with short names,
with a search over everything (Ctrl+K), pins, recent pages, icons on a tablet and a bar on a phone (tasks 415, 416 and 426):
[dashboard-styles.md](dashboard-styles.md#menu-variants), [ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md#6-menu).

From top to bottom: brand (application name and subtitle) · collapse button · top-level items ·
collapsible groups · footer (account and sign out while someone is signed in, language, version). The light/dark button is in the top bar.

Rules:

1. Every item has an icon and a label.
2. The color comes from the group and only the icon receives it; the text stays neutral.
3. The group of the current page opens by itself; the active item receives `aria-current="page"`.
4. An item the user has no permission to use does not appear; a group with no visible items
   disappears.
5. The menu is built from a single registry of items (route, label, icon, group, order,
   permission, state, mode), not from lists scattered across the screens.
6. In the Simple interface mode (the default) the menu lists only the simple modules; the Advanced
   mode lists all of them. An advanced module keeps its route: its address opens it under the
   *Advanced screen* banner, with a button that turns the Advanced mode on
   ([simple-forms.md](simple-forms.md), [ADR-026](../architecture/decisions/ADR-026-global-interface-mode.md)).
   The Simple mode of ADR-046, with its own frame and no menu, is what a new viewer sees, at `/simple`
   ([simple-app.md](simple-app.md)).

## Groups and modules

The 16 required modules and their position. The "State" column reflects the actual implementation
and is updated by the task that delivers the module.

| Group | Color | Module | Route | Phase | State |
|---|---|---|---|---|---|
| (top) | info | Dashboard | `/` | 2 | Available (task 023): general information, system resources, SDR (task 162) and processing are real; the SDR RSSI is `Not Implemented` |
| Reception | success | SDR Manager | `/sdr-manager` | 4 | Available (task 160): the detected devices with Connect, Disconnect and Details, the status and capabilities of the chosen one, and settings generated from its capabilities (frequency, sample rate, bandwidth, gain, AGC, Bias-T with a confirmation); a feature the receiver lacks is shown as `Unsupported`; while a pipeline receives only the gain, AGC and Bias-T the station allows stay enabled (task 262) |
| Reception | success | Spectrum Analyzer | `/spectrum-analyzer` | 5 | Available (task 049): the live spectrum of a connected receiver from the binary `spectrum.frames` channel, with the frequency, FFT and display controls, pause and a possible-overload warning; it connects and first-configures a receiver when needed, and with no receiver it says so. Waterfall, peak hold, average, markers, gain and quality indicators follow in tasks 050–055 Task 271: the **Waterfall** menu entry was the same screen under a second name and is removed; `/waterfall` redirects to `/spectrum-analyzer`, so bookmarks keep working. |
| Reception | success | Antenna Alignment | `/antenna-alignment` | 11 | Available (task 107); each tab has an address (task 341, ADR-038 Amendment 2: `/antenna-alignment/<tab>`, the Station at `/antenna-alignment`); the **Satellite** page (task 109) lists the built-in satellites (verified longitude, NORAD number, status, with source and date) and the ones the operator defines for pointing only, flags a geostationary satellite below the horizon of the registered station, and stores the satellite to point at in `antenna.pointing`; since task 341 it is a collection screen in the tab (`/antenna-alignment/satellite/<satellite>/<section>`: Overview, Orbital elements, Settings of an operator satellite; [layout-styles.md](layout-styles.md#antenna-alignment-satellites-task-341)); the **Pointing** page (task 113) shows the angles to the selected satellite from the registered station: a compass with the true and the magnetic azimuth and the beamwidth band, an elevation gauge with the mask, a skew indicator with its sign in words, the position source and the age of the orbital elements, the warnings (not visible, below the mask, low elevation, old data, no station) and a printable, copyable summary; the **Orbit** page (task 110) manages the orbital elements (TLE or OMM) of the tracked satellites: the network fetch is **off by default** and has its switch there, *Refresh now* and the report of the last refresh, the upload of a file, and for every stored set the epoch, the **age** with a `Fresh` badge or the `Warning` state, the source and the original text, with *Position now* (an SGP4 position stated as approximate, always with the epoch, the offset and the age flag) and a confirmed delete (since task 341 the sets of the tracked satellites are in their *Orbital elements* section of the Satellite tab, and the Orbit page keeps the sets no satellite tracks); the **Antenna** page (task 108) registers the antenna (type, diameter or size, feed, polarization, mount, front-end chain, notes) in `antenna.antenna` and shows the beamwidth of a dish as an estimate; the **Station** page registers the station (name, latitude and longitude in decimal degrees or degrees, minutes and seconds, altitude with its reference, time zone, equipment notes) in `antenna.station`, with an explicit *Use this device's location* action; the **Phone** page (task 259) for the coarse alignment with a phone resting on the antenna: location detection confirmed before use, the magnetic azimuth and elevation, the orbital data age and refresh, the phone compass and tilt against the target after a guided calibration kept in the browser; the **Signal** page (task 114) shows the signal of the receiver with its source, trend, best value and history, an opt-in tone and the alignment log, and its **field mode** (task 260) a large quality score and the live gain of the receiver within its limits for a phone; the **Assistant** page (task 115) walks through the eight steps of the alignment (select the satellite, confirm the location, calculate the pointing, view the angles, monitor the signal, record the changes, compare, the best alignment) with pre-checks (station, visibility, orbital data, receiver, Bias-T), its place kept by the station, and on a phone it opens the Phone page and the field mode |
| Reception | success | Reception History | `/reception-history` | 9 | Available (task 170): the receptions the station recorded, one for each run of a pipeline that reached Running, as a table paged, filtered (satellite, pipeline, how it ended, a range of UTC days) and sorted by start on the server: start and end in UTC (or *In progress*; *last checkpoint* for the end of an interrupted run, "—" when it never wrote one), duration, satellite with a *Playback* mark when the samples came from an IQ file, pipeline, how it ended (*In progress*, *Stopped*, *Error*, *Interrupted*, always as text) and the number of products; the view is in the address (`?page=2&satellite=goes-19&end=error`), a row in progress follows the `receptions.history` channel and its duration runs; with nothing recorded it says so, and when the filters match nothing it says that instead. The start of a row opens the detail (`?id=`): the configuration (plugin, pipeline and satellite profile with their versions, source, frequency, sample rate), the statistics as tiles (a value the pipeline does not provide is "—", never zero; the signal quality as minimum, average and maximum), a note for an interrupted or failed run, and the products it received with their thumbnails, each opening the Image Viewer. The gallery has no "this reception" filter yet (the product list API accepts none) |
| Reception | success | Reception Quality | `/reception-quality` | 9 | Available (task 227): time-series charts of the reception (lock state, carrier offset, Viterbi, Reed-Solomon, valid frames, packets lost, SNR, sample loss) over Live or 1 h to 30 days, from the quality history of task 226; a figure the station does not publish shows `Not Implemented` with the reason, and the range is kept in the address; the receiver gain, AGC and Bias-T changes of the range are listed and marked on the charts (task 262) |
| Reception | success | Text Search | `/text-search` | 16 | Available (task 379): search the text the station received (EMWIN bulletins, GOES DCS messages) with a visual filter builder (nested groups with AND/OR and NOT, conditions made of a field, an operator of its type and a value of its type, a summary in words), a column chooser (show, hide, reorder, remembered per source), a table paged (25 to 500 rows, first/previous/next/last and a page box) and sorted on the server (up to three keys with Shift), saved filters per user, CSV and JSON export of the whole result (only for a user with `images.export`; disabled with the reason when empty or above the limit) and the detail of a record with its whole text; the view is in the address; a source with no data shows its empty state, a station without the text index shows `Not Implemented` |
| Processing | attention | Satellite Manager | `/satellite-manager` | 7–8 | Available (task 165): lists the loaded profiles with their sources and dates and selects the active satellite; with no verified profile it says so; a collection screen since task 329, with the item address `/satellite-manager/<profile>/<section>` since task 338 |
| Processing | attention | Plugin Manager | `/plugin-manager` | 7 | Available (task 164): lists exactly the registered plugins with their state and reasons, and the 13 fields of each; with no plugin it says so. A collection screen since task 325 (`/plugin-manager/<plugin>/<section>`) |
| Processing | attention | Pipeline Manager | `/pipeline-manager` | 7 | Available (task 074): a collection screen since task 330 (`/pipeline-manager/<instance>/<section>`): the pipeline instances with their state, Overview, Settings (the reception and the stage parameters, the one place they are edited), Stages and History, and Start, Stop, Restart, Duplicate and Remove; *New reception* opens its dialog here (`/configuration?section=pipelines&new=reception` redirects to `/pipeline-manager?new=reception` in the advanced mode and opens the simple *Reception* setup in the Simple mode) |
| Images | info | Latest Images | `/latest-images` | 9 | Available (task 220): for one satellite (default: the satellite the Satellite Manager has selected, else the first profile) the newest image of every product the station receives, one card per product kind, channel and region, in sections ordered as the product catalog orders its kinds; each card has the preview, the channel number and short name, the region, the time in UTC, the age ("12 minutes ago", refreshed every 30 s, paused while the tab is hidden), the reception status, and a *Stale* badge when the image is older than twice the nominal repeat time of its product (none when the catalog gives no repeat time); activating a card opens the Image Viewer; the cards are replaced live from the `products.indexed` channel and the page never polls; with no image it says so. Task 270: the title of a card is its rule, else its channel, else the `title` the index derived (the ABI level 2 product, the recipe of a composite, the line of an animation, the name of a weather graphic), else the label of its product type, never "unknown"; the gallery cards and the text alternative of the viewer follow the same order, and the products without a channel are one card for each title |
| Images | info | Image Gallery | `/image-gallery` | 9 | Available (task 089): the images the index lists, newest first, as a server-paged grid of real thumbnails (page and size in the address); with no image it says so and shows nothing as an example; a card opens `/image-viewer?product=<id>&page=<n>&size=<n>` (the viewer, task 090) |
| Images | info | Image Viewer | `/image-viewer` | 9 | Available (task 090) (task 294: a **Delete image** button in the page header, offered to who holds `storage.manage`, asks for confirmation and deletes the image with the versions made from it, then returns to the gallery; the server's refusal, such as an image still being received, is shown), no menu item of its own (`inMenu: false`): one stored image fitted to the window or in full screen (button and `F`; `Escape` leaves the expanded form) with its product information; the address is `?product=<id>` and, from the gallery, `&page=<n>&size=<n>`, which the *Back to the gallery* link and the breadcrumb keep (`Crumb.carry`); an unknown, removed or malformed identifier shows an explicit *Image not found* state with a link to the gallery, an `Incomplete` or `In progress` product opens with its status badge and a note; zoom, pan and previous/next image (task 091): the zoom as a percentage of the original pixels (fit to 800 %), wheel, pinch, drag and keys, sharp pixels from 100 % with a smoothing switch, the preview first and zoom tiles on demand, the listing (filters, sort, `page`, `size`) in the address so reload and back/forward keep the image and its neighbors; marking of the missing areas: task 094 |
| Images | info | Image Comparison | `/image-comparison` | 9 | Available (task 172), no menu item of its own (`inMenu: false`; parent: Image Gallery): two images compared, reached from the gallery (*Select to compare*, then *Compare* with exactly two marked) or from the viewer (*Compare with…*, a picker pre-filtered by the satellite, channel and region of the viewed image). The address holds the two product identifiers and the mode (`?a=<id>&b=<id>&mode=side`, `swipe`, `alternate` or `fade`, the last with `&opacity=NN` when not 50; `&sync=off` when zoom and pan are not linked) plus the gallery `page`, `size`, filters and organization, so reload and back/forward restore the comparison and *Back to the gallery* keeps the gallery view. Modes: side by side, swipe (a divider slider with label and value, also by keyboard), alternate (a button, with the visible image named in text) and fade (task 250: B over A at an opacity set by a slider, display only); zoom and pan are linked between the two by default (one transform). Each image is named A or B with satellite, channel, date and time (UTC), status and size; *Swap A and B*. Swipe, alternate, fade and linking need two images of the same known pixel size; otherwise only side by side is offered and the reason is shown. The screen states that alignment is by pixel position, not geographic. An unknown or malformed identifier shows *Image A/B not found* for that side only |
| Images | info | Image Animation | `/image-animation` | 9 | Available (task 221): the images of one product (satellite, product kind, channel and region, chosen from what the station has received) played as a loop, by default the current day (UTC); play and pause, speed 1 to 20 frames per second, loop or back-and-forth mode, a pause on the last frame, frame stepping, a timeline that shows the gaps and the incomplete frames, a range picker (today in UTC or local time, the last 3, 6, 12 or 24 hours, a custom day or interval of up to 7 days) and the keyboard and touch gestures of [image-animation.md](../user-guide/image-animation.md); the product, range, speed and mode are in the address so a reload or a copied address restores the animation; with no image it says so. Opened by the *Animate* action of each Latest Images card and of the viewer toolbar |
| Images | info | Product Catalog | `/product-catalog` | 9 | Available (task 218): per satellite, the product kinds and the channels the station can receive, with what each shows, its wavelength and category, whether the active transmission carries it (*Not in this transmission* when not), the number of stored images and the latest time (UTC) from the index, and *Open in gallery* with the `satellite` and `channel` or `type` parameters of the gallery; a search box (name, number or keyword, case and accent insensitive, in the active language and English) replaces the lists while it is not empty; the texts come from the plugin's catalog (`swr-product-catalog/1`) with source and date, a value no catalog describes is listed raw as *not described*; the same channel description is in the gallery cards (short name) and in the viewer (*About this channel*) |
| Images | info | Image Enhancement | `/image-enhancement` | 10 | Available (task 096): one image (`?product=<id>`, plus the gallery `page`, `size`, filters and organization, which only lead back) enhanced by a **chain of operations** (invert, crop, rotate, flip, levels) whose forms are built from `GET /api/v1/image-operations`, so a later operation needs no change of the screen; add, reorder (buttons, keyboard), reset and remove steps (at most the server's 16), values marked when out of range and the server's problems shown at the step and parameter; a **live preview** (debounced, a stale answer ignored, no polling, *The server is busy* waiting for the queue) shown as *Enhanced*, *Original* or *Side by side*, with its size, the size of the full image and the bit depth, said to be a reduced 8-bit picture; *Reset to original*; *Save as a new version* (disabled with its reason when the chain is empty or has a marked value or a save runs) with the file name, size, bit depth and checksum, *Already stored* for the same chain again, a download link and *Open in viewer*; *Saved versions* (chain, picture on demand, download, *Open in viewer*, *Load chain into editor*); a chain that makes a colour image is saved as a colour version (task 251: the Save button stays enabled, the result names *RGB colour* or *RGBA colour*; a colour version is not offered for enhancement). States: no image chosen, *Image not found*, not an image, *Not Implemented* (a server without the image service). The *Image Viewer* toolbar has an *Enhance* action. The original is only read and the screen says so. A stored version is also listed in the Image Gallery (type *Enhanced*, an *Enhanced version* badge, `derivedFrom`) and opens in the viewer with a notice that links to the original. **RGB composition** (task 104; a second mode of the same screen, a tab beside *Operation chain*, offered when the services can compose): the page's image is the **anchor** and the originals of its scan (`GET /api/v1/products/{id}/scan-siblings`: the same satellite and region, scan times within 60 s, complete originals, one per channel) are the sources; a recipe is chosen (the built-in *examples*, always labelled *Example, not a calibrated product*, the recipes the operator saved, or a custom one), each role (red, green, blue) takes a channel chosen from the scan, the files are found through `POST /api/v1/compositions/resolve` and every role the scan cannot serve is shown *Missing* or *Refused* with its translated reason, never hidden; the steps of each role (invert, levels, gamma, lookup table) and the final steps (those and crop, rotate, flip) are edited with the forms of the chain editor, a colour operation is not offered; a debounced preview (`POST /api/v1/compositions/preview`, the same stale-answer and busy handling as the chain preview) names the three roles by channel; *Save recipe* (replace asked before an identifier that is taken) and *Delete recipe*; *Save composition* stores an 8-bit RGB version linked to its three sources (*Composition stored* or *Already stored*, with a link to open it). Errors name the role (`image.composition_mismatch`) or the step (`image.invalid_recipe`). *Saved versions* shows a composition with its parents by role and channel (a parent removed from the index is marked *Removed*), its recipe and *Load recipe into editor*, and offers no *Load chain into editor* for it; the viewer notice of a composition links all its parents (`derivedFromAll`) and *Enhance* stays unavailable (it is a colour version). A derived version cannot be the anchor: the mode says so Task 271: it has no menu item (it only worked on an image reached from the viewer, so the entry led nowhere of its own); `/image-enhancement` without a valid `product` redirects to the gallery, keeping its parameters. |
| System | identity | System Monitor | `/system-monitor` | 3 | Available (task 157): general information, CPU (total, application and per core), memory, temperature and storage per volume and category with their current values and history charts (`GET /api/v1/monitor/history/{name}`, then the `monitor.snapshot` channel, no polling; charts pause while the tab is hidden and load again when it is shown), the degradation level and the processing metrics (`threads.*`, `reception.*` and `pipeline.*`), which show `Not Implemented` only while the station publishes none; an unavailable value is a dash and an estimate is marked |
| System | identity | Logs | `/logs` | 3 | Available (task 156): two tabs under one set of filters (categories as toggle buttons, the least severe level, words to search, and for the history a range of UTC times). **Live** follows the `logs.entries` channel (subscribed with the filter, so the server sends only what matches), newest first, at most 500 entries, with Pause (what arrives meanwhile is counted, not shown), Clear, and notices for entries or messages lost on the way and for a lost connection. **History** reads `GET /api/v1/logs` in pages of 50 with the total, a notice when the read stopped early or only memory is searched, and the exports (text, JSON lines) of the same filters and the diagnostic bundle as downloads. An entry opens to show its fields; levels have a colour and always their name. Security entries are offered only with `logs.security` |
| System | identity | Configuration | `/configuration` | 3 | Available (task 034); sections without options show `Not Implemented`. The reception setup is simple by default (task 234, [ADR-023](../architecture/decisions/ADR-023-simple-and-advanced-configuration.md)): one *Reception* section (receiver, satellite, products folder, summary, the receptions with *Start*, *Stop* and *Remove*). The interface mode (task 254, [ADR-026](../architecture/decisions/ADR-026-global-interface-mode.md)) decides the options shown in a section and, since 2026-12-24, the sections listed: the Simple mode lists those with a simple option or panel ([simple forms](simple-forms.md#configuration-sections)) and says how many more options each has, the Advanced mode lists every section; both open on *General*, which holds the *Advanced mode* switch. The choice is kept per browser (`swr.interfaceMode`) and changes nothing on the station |
| System | identity | Administration | `/administration` | 12 | Available (task 173, simple): in the menu of users with `administration.view` (administrators). While no administrator exists the page is the **first-access form** ([below](#first-access-and-administration)); afterwards the users. A collection screen since task 333 (`/administration/<user>/<section>`): each user with Overview, Role (saved after a confirmation) and Sessions (that user's live sessions, end one), the actions disable and enable, reset password, end sessions and delete, *Add user* (a dialog) and *End every other session* above the list. With no credential store it says Administration is not available |
| Images | info | Enhanced Product Rules | `/enhanced-product-rules` | 3 | Available (task 340, simple, `images.view`): the rules of the automatic enhanced products, until then a panel of Configuration → Images, as a collection screen (`/enhanced-product-rules/<rule>/<section>`, [layout-styles.md](layout-styles.md#enhanced-product-rules-task-340), ADR-038 *Amendment 1*): each rule with Overview, Settings (the fields of the editor in groups, Advanced) and Preview (Advanced); *Switch on*/*Switch off* in both modes, and in the Advanced mode *Preview on a recent image*, *Duplicate*, *Back-fill* and *Remove* (asks); *New rule* keeps its dialog; *Reset to the defaults* above the list. Configuration → Images keeps the master switch, the counters and the back-fill progress and links here |
| System | identity | Retention Policies | `/retention-policies` | 3 | Available (task 339, advanced, `config.view`): the retention policies, until then the Advanced editor of Configuration → Storage, as a collection screen (`/retention-policies/<policy>/<section>`, [layout-styles.md](layout-styles.md#retention-policies-task-339); place recorded in ADR-038 *Amendment 1*, proposed): each policy with Overview, Settings (the fields of the editor in groups) and Runs, the actions *Enable…* and *Run now…* through the preview of the files, *Disable* and *Remove* (asks); *Add policy* keeps its dialog. Configuration → Storage keeps its options and links here |
| System | identity | Alerts | `/alerts` | 6 | Available (task 316, simple, `alerts.view`): the alerts the station raised, last raised first, with filters (severity, source, state, acknowledgment, UTC period), a detail and the acknowledgment (`alerts.acknowledge`, recording the user and the time); a resolved or withdrawn alert is shown as such. New alerts arrive over `alerts.events` without a reload. The top bar also carries the alert indicator (count and highest severity of the active alerts waiting for acknowledgment, a link to this page) for holders of `alerts.view`. Alerts only inform; the rule editor (task 317: rules and noise settings under the list, saved as the `alerts` configuration section, editable with `config.change`, read-only otherwise) and the channel settings (task 318) |

Routes are generated from the module registry (`frontend/src/app/modules.ts`); paths are lowercase English,
hyphen-separated and stable once published here. Any other path shows the "Page not found" screen inside
the shell. Every module shows the `Not Implemented` screen until its task delivers it. Image Viewer (task 090,
`inMenu: false`), and Image Comparison (task 172, `inMenu: false`) are reached from the gallery; they have no menu item of their own (registry field
`inMenu`, decided by the tasks that deliver them). A module without a menu item names its parent in the route table
(`PARENTS` of `app/routes.tsx`), so its breadcrumb goes back to the parent keeping the page of its list. Sign out uses the error color, in the footer.

## Sign-in gate

Task 116. Before the shell renders, the interface asks the server whether authentication is active
(an enabled administrator exists) and who is signed in (implementation:
[../modules/frontend.md](../modules/frontend.md#session-and-sign-in)).

- **Authentication not active**: the shell opens as before, with no sign-in and no account item.
- **Active, nobody signed in**: the sign-in screen replaces the whole shell: no menu, no module and no
  WebSocket connection until sign-in succeeds. It has the product name, a *Sign in* heading, the user
  name and password fields (visible labels, `autocomplete` `username` and `current-password`) and one
  primary button; Enter submits. A failure shows one message that does not say which value was wrong,
  and the password is cleared. At the address of the station (`/`), with the public gallery on, a
  visitor gets the public page instead; its *Administrator sign-in* (`/?signin`) opens this screen
  ([ADR-036](../architecture/decisions/ADR-036-public-gallery-anonymous-access.md)).
- **Signed in**: the shell opens on the requested address. The rail footer shows the account item
  first: the user name, the role in words, *Sign out* in the error color and *Sign out everywhere*
  (task 118: ends every session of the user on every device). Both return to the sign-in screen.
- **Session ended**: when any request answers that there is no session (expired or revoked, task 118),
  the sign-in screen comes back with the notice *Your session ended. Sign in again to continue where
  you were; changes not yet saved on the page are kept.* The page in use stays mounted behind it,
  hidden and inert, at the same address: signing in again as the same user shows it as it was, with
  its unsaved forms; another user gets a fresh page, so nothing of the previous user is shown.
- **Session unknown**: when the server cannot be asked, the screen says so with *Try again* instead of
  opening the interface.

**Permissions** (task 117, [authorization.md](../security/authorization.md#menu)). `SessionProvider` puts the
`permissions` of the session answer in `PermissionsProvider` (`app/permissions.tsx`). Every module of the registry has
a permission; the menu shows only permitted items and hides a group with none; a module opened by its address
without its permission shows the *No permission* state (`app/NoPermissionPage.tsx`, the empty-state component, both
languages); `Can` and `useCan` render a control only with its permission, and every operate control of a module
screen (non-`GET` route) is absent, not disabled, without the permission of its route in
[authorization.md](../security/authorization.md#routes) (task 266); the values stay shown. A configuration-backed form
(station, antenna, satellite targets) needs `config.change`, the permission of the save route. Outside a provider (component tests) every
permission is granted, as on a server whose authentication is not active. Hiding is convenience only: the server
enforces. The change of password and the account page are task 173 ([first access and administration](#first-access-and-administration)).

## First access and administration

Task 173 ([authentication.md](../security/authentication.md#first-access), user guide:
[administration.md](../user-guide/administration.md)).

- **Notice while no administrator exists.** Every page of the shell shows an attention notice, *No administrator
  exists yet*, with the link *Create the administrator* to `/administration` (`layout/SetupBanner.tsx`), because the
  station is open to everyone who can reach it (ADR-031). It disappears once an administrator exists. The
  interface itself stays usable; nothing is blocked.
- **First-access form** (`FirstAccessPanel`, the Administration page while `setup.open`). Fields: *Setup code*
  (only when the session answer says `codeRequired`: the request does not come from the station itself), *User name*,
  *Password* and *Repeat the password*, with the rules next to the fields and the checks of the server made before the
  request. A wrong or expired code is said at its field; any failure clears the passwords. On success the new
  administrator is signed in, the notice goes and the page becomes the users administration.
- **Users** (a collection screen since task 333, [layout-styles.md](layout-styles.md#administration-users-task-333); before it a
  *Users* and a *Sessions* tab). Each user is an item at `/administration/<user>/<section>`: state *Available* (enabled) or
  *Stopped* with the reason *Disabled*, the tag *You* on the own user, an information alert *Must change password*, the summary
  role, last sign-in and live sessions. Actions: *Disable*/*Enable* (disable asks), *Reset password* (a dialog: the temporary
  password twice; the user must choose a new one), *End sessions* (asks; disabled with no session) and *Delete* (asks; cannot be
  undone; the list opens after it). Sections: *Overview* (role and what it allows, state, password, created, last sign-in,
  sessions), *Role* (the choice with its *Save*; the save asks first, because the user's sessions end, and the server's refusal,
  such as the last administrator, is shown in the section) and *Sessions* (device, address, signed-in time, last use and the
  latest end in UTC, *This session* on the caller's own, and *End session*, which asks and is disabled for the own session that
  *Sign out* ends). *Add user* opens the dialog: user name, role (with what it can do), first password twice and *Must choose a
  new password at the first sign-in* (on by default); the new user opens after it. *End every other session*, above the list,
  asks and says how many end. The other refusals of the server are an error notification in the language of the interface. The
  changes need `users.manage` and are not rendered without it (the role is then a fact).
- **Forced password change.** A user whose password an administrator set sees, after signing in, the screen *Choose a new
  password* (current password, new password twice, *Sign out*) instead of the interface; no module renders and the server
  refuses every other request until it is done.
- **Account page** (`/account`, `modules/account/AccountPage.tsx`). Not a module: it has no registry entry, menu item or
  permission; the user name in the account item of the rail footer links to it. It shows the user name and role,
  *Sign out*, *Sign out everywhere* and *Change password* (current, new, repeat; every other session of the user ends and
  this one continues). While authentication is not active it says there is no account and links to the first access.

## Installable web app

Task 225. The interface can be installed on the home screen of a phone or on a desktop, so it opens
in its own window with the icon and name of the application.

- **Manifest** `frontend/public/manifest.webmanifest`, linked from `index.html` (with `theme-color` and
  `apple-touch-icon`): name `SatWebReceiver`, short name `SatWeb`, `start_url` and `scope` `/`, display
  `standalone`, theme and background color of the dark theme (`--bg`), and the icons below. The server
  answers it as `application/manifest+json` (test in `crates/swr-api/src/assets.rs`).
- **Icons** `frontend/public/icons/`: `icon.svg` (a dish and signal glyph in the dark theme colors, no
  text) and the PNGs `icon-192.png`, `icon-512.png`, `icon-maskable-512.png`, `apple-touch-icon-180.png`,
  rendered from the SVG by `npm run icons` (`frontend/scripts/render-icons.ts`, Playwright). The PNGs are
  committed; run the script again only when the SVG changes. The glyph stays inside the central 80 % of
  the square, so the same artwork is also the maskable icon.
- **No service worker.** Nothing is cached for offline use: the screens show live station data, which
  must never be shown stale. The installed application needs the server to be reachable, exactly like the
  browser tab. Offline mode, push notifications and background sync are not provided.
- **Where it installs.** Browsers offer installation only from a secure context: `https://` or
  `http://localhost`. Over plain `http://` on a local network the interface works, but the browser only
  offers a bookmark. How to reach the interface from another device is in
  [../user-guide/getting-started.md](../user-guide/getting-started.md#use-on-a-phone).

## Progressive availability

Each module appears as soon as it has a functional implementation. A module not yet implemented may
appear in the menu, provided the screen clearly reports the `Not Implemented` state (empty state
component) — never a screen that simulates the feature.

## Standard states

Used in modules, devices, pipelines, and services, in the API and in the interface, always with
these names:

| State | Meaning | Presentation |
|---|---|---|
| `Available` | Ready for use, stopped because it has not been started | Info badge |
| `Running` | Running | Success badge |
| `Stopped` | Stopped by operator action | Neutral badge |
| `Initializing` | Starting | Attention badge, with activity indicator |
| `Warning` | Working with a problem that requires attention | Attention badge |
| `Error` | Failed | Error badge |
| `Not Implemented` | Does not exist yet in this version | Neutral badge, dashed |
| `Unsupported` | Not supported by this hardware or platform | Neutral badge |

The state is always shown with the text, never by color alone. `Warning` and `Error` include the
reason. The `StateBadge` component is the only presentation of a state and enforces these rules
([components.md](components.md#standard-state-badge)).

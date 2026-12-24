# ADR-038 — Layout styles for collection screens, and full-screen field modes on the phone

- **Status:** Accepted — owner's order of 2026-11-26, after reviewing four layout concepts and two
  phone screens on a design canvas.
- **Date:** 2026-11-26
- **Amends:** [ADR-035](ADR-035-sub-records-edited-in-dialogs.md) decision 1, for collection screens.
- **Related:** [ADR-005](ADR-005-frontend-visual-identity.md) (identity), [ADR-026](ADR-026-global-interface-mode.md)
  (Simple / Advanced mode), [layout-styles.md](../../frontend/layout-styles.md) (the specification),
  tasks 323–336, and 339–341 (from the audit of task 333). Amendment 1 (task 339, accepted 2026-11-26): collections that are not
  modules. Amendment 2 (task 341, accepted 2026-11-26): a collection inside a tab of a module.

## Context

The owner found the SDR Manager, Satellite Manager, Plugin Manager and Pipeline Manager screens, and
Configuration → SDR, hard to read and to use: cards inside cards for items that vary in number, the
settings of one item far from the item, the same records edited in two places (a module and a
Configuration section), and Pipeline Manager showing the instances, the stages, about thirty
parameters and the history on one page. Of the four concepts reviewed, the owner chose to keep all of
them as styles a person can choose, with *list + detail* as the default on a computer and *levels* as
the default on a phone. The phone compass and tilt screen and the field signal screen should open in
full screen, like an app, during the alignment.

## Decision

1. **Collection screens.** A screen whose subject is a list of records of one kind (receivers,
   satellites, plugins, pipeline instances and the like) is built from one *screen description*: the
   items with their summary, state and actions, and each item's sections (overview, settings, stages,
   history and so on). It is drawn by a *layout style*. Screens that are not lists (dashboard,
   spectrum, alignment, gallery, viewer) do not change.
2. **Four styles, one content.** *List + detail* (`list-detail`): the list on the left and the chosen
   item on the right, in one surface. *Table + side panel* (`table-panel`): a wide table; the item opens
   in a panel over it on the right. *A page per item* (`item-page`): a plain list; each item has its
   own page with tabs. *Levels* (`levels`): grouped lists, one subject per screen (list → item →
   section → group of settings). Every style shows the same items, states, alerts, actions, sections
   and settings, from the same description and the same detail body; a style changes only where
   things are placed.
3. **The preference.** `swr.layoutStyle` in the browser, values `auto` (default), `list-detail`,
   `table-panel`, `item-page`, `levels`; anything else means `auto`. `auto` is `levels` when the
   window is at most 880 px wide (where the menu becomes a drawer) and `list-detail` otherwise. Like
   the interface mode (ADR-026) it is a preference of the viewer, kept per browser, so a choice made on
   a phone is that phone's override and the computer keeps its own. The option is in
   *Configuration → General*, listed in both modes. A preference stored per user on the server is not
   part of this decision.
4. **One address scheme.** The chosen item and section are in the route in every style:
   `/<module>/<item>/<section>`, both optional. Links, the browser's back button and deep links (an
   alert's *Open the receiver*) work in every style, and changing the style keeps the address.
5. **Editing in the detail.** The settings of an existing item are edited in its *Settings* section,
   wherever the style shows it (the right pane, the side panel, the item page, the level screen). The
   rules of ADR-035 decisions 2 and 3 hold there: one place per setting, a value the driver fixes is a
   fact, *Save* stores that item alone with the server's problems on its fields, *Discard* drops the
   edits, nothing else of the page is sent. Leaving an item with unsaved edits asks first. Adding a new
   item keeps a dialog (ADR-035); removing is confirmed.
6. **Settings in groups.** Settings are grouped. The registry of ADR-026 still decides what is
   advanced: in the Simple mode advanced fields are hidden and a line says how many the Advanced mode
   adds; a group with no simple field is not listed. Long settings are navigated by group (open and
   close in *list-detail* and *table-panel*, a group list beside them on the item page, one level per
   group in *levels*).
7. **No nested panels.** A style draws one surface; the detail body never draws a card inside a card.
   States keep the standard names, and a state differs in shape as well as colour.
8. **One place per subject.** When a Configuration section edits the same records as a module, the
   module's collection screen is the one place to edit them: Configuration → SDR no longer edits
   receivers (Receivers, SDR Manager), and the Pipelines section is not listed (Pipeline Manager); a
   section left with only a sentence and a link is removed, not kept as a signpost (owner correction
   2026-12-24). The configuration file, its schema and the REST API do not change.
9. **Full-screen field modes on the phone.** The phone alignment (*Point*: compass and tilt) and the
   field signal mode (*Signal*) open from one button in a full-screen view without the application
   menu and header: the Fullscreen API where the browser offers it, otherwise a fixed view that covers
   the window. The screen is kept on as today. *Point* and *Signal* switch inside the view; the X and
   the back gesture leave it. The reading is the largest element, the controls used with one hand are
   at the bottom, and the options of the field mode move to a bottom sheet. Every value stays labelled
   as the estimate it is.
10. **Tests.** Each collection screen is tested in the four styles through one shared helper; the
    phone layout audit (`e2e/mobile-layout.spec.ts`) keeps running on every route.

## Amendment 1 — where a collection that is not a module lives (task 339)

**Status: accepted (2026-11-26).** Recorded by task 339 while the owner was away and confirmed by the owner afterwards; it was built as
described here and is reversible (the alternative below needs a change of `app/routes.tsx` and moves no data).

- **Decision.** A collection whose records belong to no module (the retention policies of Configuration → Storage, the
  rules of the automatic enhanced products of Configuration → Images) becomes a **module of the registry** with
  `collection: true`, in the group of its subject, with the mode and the permission of the editor it replaces. The
  routing scheme of decision 4 does not change. The Configuration section keeps its section-wide options and its *Save*
  and shows one sentence and a link where the editor was (decision 8).
- **Retention policies (task 339).** Module `retention-policies`, route `/retention-policies/<policy>/<section>`, name
  *Retention Policies* (a module name, the same in both languages, ADR-001), group *System* after Administration,
  **Advanced** mode (the editor was the Advanced panel `retention` of ADR-026), permission `config.view` (the permission
  of `GET /api/v1/storage/retention`; changing a policy still needs `storage.manage` and running one `retention.run`, as
  the server rules). The Simple *Cleaning up stored files* panel stays in Configuration → Storage.
- **Enhanced product rules (task 340).** Module `enhanced-product-rules`, route `/enhanced-product-rules/<rule>/<section>`,
  name *Enhanced Product Rules* (the same in both languages), group *Images* after Image Enhancement, **Simple** mode (the
  rules panel `enhancedProducts` was simple: both modes switch a rule on or off; the editor fields and the other actions
  are advanced), permission `images.view` (the permission of `GET /api/v1/images/enhanced-products`; changing a rule still
  needs `images.process`). Configuration → Images keeps the master switch, the counters and the back-fill progress.
- **Alternative not taken.** An item route under Configuration (`/configuration/storage/<policy>/<section>`): it keeps
  the policies inside the section they are stored in, but needs a second address scheme in `app/routes.tsx`, a
  Configuration page that is a collection screen only for some sections, and its own phone audit route.

## Amendment 2 — a collection inside a tab of a module (task 341)

**Status: accepted (2026-11-26).** Recorded and built by task 341 under the autonomy the owner gave for that session; it is
reversible (the tabs of Antenna Alignment keep their content and the configuration and API do not change).

- **Decision.** A collection that is one tab of a module that is not a collection screen is drawn in that tab by the same
  host, *embedded*: no second page header (the module's header and tabs stay above it), the purpose and the toolbar under
  the tabs. The tabs of such a module get addresses, `/<module>/<tab>`, with the first tab at `/<module>`; the collection
  tab takes the item and section of decision 4 after the tab, `/<module>/<tab>/<item>/<section>`. A module whose tabs are
  routed so is marked `tabbed` in the registry (route `/<module>/:tab?/:item?/:section?`). A tab change pushes a history
  entry, so the back button returns to the former tab.
- **Antenna Alignment (task 341).** Shape (a) of the task: the *Satellite* tab draws one collection of the satellites that
  can be pointed at (built-in and the operator's), route `/antenna-alignment/satellite/<satellite>/<section>`, with the
  sections *Overview*, *Orbital elements* (the elements stored for that satellite, the position from them and their
  delete) and, for a satellite of the operator, *Settings* (decision 5: the former edit dialog; *Add a satellite* keeps its
  dialog). The *Orbit* tab keeps the section-wide subjects: the network policy, the refresh, the upload and the stored sets
  that no satellite tracks, and says where the elements of a tracked satellite are now (decision 8). The other tabs are
  not lists and do not change.
- **Alternative not taken.** Shape (b), one collection per tab: the same satellites would be listed twice, side by side,
  once for pointing and once for their elements.

## Consequences

Four shells and one detail body to keep, and a test matrix of screens by styles; the shared helper
keeps the cost of a new screen to its description. Receivers and Pipeline Manager absorb the editors
of Configuration → SDR and Configuration → Pipelines. ADR-035 decision 1 (a dialog edits an item) no
longer applies to collection screens; it still applies to adding an item and to sub-records of
screens that are not collections. The phone views need checks on real phones, since the Fullscreen
API is missing on some (iPhone Safari), where the fixed view is used.

## Alternatives considered

- **One fixed style (list + detail).** The simplest to keep; the owner wanted the choice.
- **Keep dialogs for every edit (ADR-035 as it was).** The owner found the result hard to use: the
  dialog hides the list and the item's state while editing.
- **A per-user preference on the server.** Follows the person to every browser, but needs a user
  preference store that does not exist yet, and a phone would still need its own override.

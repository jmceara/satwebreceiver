# ADR-026 — One global Simple / Advanced interface mode, with a mode registry

- **Status:** Accepted
- **Date:** 2026-11-18 (decision of the project owner, recorded with task 254)
- **Amended by:** [ADR-046](ADR-046-simple-mode-as-its-own-application.md) (the Simple mode becomes three screens of its own; applied by tasks 439 to 445)
- **Extends:** [ADR-023](ADR-023-simple-and-advanced-configuration.md)

## Context

ADR-023 (task 234) gave the reception setup two modes, with the *Simple / Advanced* switch inside
*Configuration → Reception*. The other screens stayed as they were: the menu lists 19 modules, and
the Storage and Images sections show every rendition, tile and retention option. The project owner
reported on 2026-11-18 that this is still too complex for the main user, whose goal is to receive
satellite images and look at them. A mode that covers one section cannot fix that, and a later
screen could be added without anyone deciding whether it is simple.

## Decision

- **The mode is global.** One mode for the whole interface: *Simple*, the default, shows what a
  person needs to receive and look at images; *Advanced* shows every setting, editor and tool. The
  Advanced mode is a superset of the Simple one (the simple *Reception* setup stays listed in it).
- **One switch, one place.** The only switch, *Advanced mode*, is in *Configuration → General* (amended 2026-11-19 on the owner's report: it was first placed in *Interface*; *General* is listed in both modes, with its options advanced).
  The switch of the Reception section is removed. A banner on an advanced screen and the
  *Configured in advanced mode* link of the simple setup may turn the mode on; they are actions
  that lead to it, not a second switch.
- **A preference of the viewer.** The mode is kept in the browser (`swr.interfaceMode`). It is not a
  station setting and changes nothing on the station. `swr.receptionMode` of task 234 is read once
  as a fallback and moved to the new key. Unavailable storage leaves the Simple mode.
- **A mode registry.** `frontend/src/shared/interfaceMode/registry.ts` is the only place that knows
  what is advanced: every module, Configuration section, panel and option of a simple section has a
  mode there. The tables are keyed by the module ids and by the catalog groups of the sections and
  options, so adding one without a mode is a type error, and a test checks the sections and options
  the server describes. The menu, the Configuration section list, the panels and the fields read the
  registry; a screen tests the mode itself only to hide an advanced block inside a simple screen
  (`AdvancedOnly`).
- **Nothing is removed.** An advanced screen keeps its route: its address opens it in the Simple
  mode under the one-line *Advanced screen* banner, with a button that turns the mode on. An advanced
  option of a simple section is not shown but is kept and saved with its section, and it is shown
  again when the server finds a problem in it. Standard states (`Not Implemented`, `Unsupported`,
  `Warning`) are shown in both modes.
- **Simple forms by rule.** What a simple screen may ask is the checklist of
  [docs/frontend/simple-forms.md](../../frontend/simple-forms.md), which every later screen task follows.

## Consequences

- `ModuleEntry` gains a required `mode`; `visibleModules` takes the mode. `receptionMode.ts` keeps a
  deprecated `ReceptionMode` alias and the `reception` section name.
- The menu of a fresh browser lists six modules (Dashboard, Latest Images, Image Gallery, Image
  Animation, Product Catalog, Configuration); the Configuration page lists four sections (Interface,
  Reception, Storage, Images) and opens on Interface.
- The simple forms of tasks 255 to 257 (keep only images, incomplete images, retention) are born in
  the registry. Until task 257, the retention policy editor is advanced and the Simple mode names it.
- No change of the REST API, the configuration schema or the station.

## Alternatives considered

- **A mode per screen.** Rejected: several switches with different states, and the owner asked for one.
- **A station setting.** Rejected for the same reason as in ADR-023: the mode changes nothing on the
  station, and two viewers of one station may want different modes. A per-user mode waits for
  authentication.
- **Removing advanced screens from the Simple mode** (redirect or "not found"). Rejected: links in
  the documentation and bookmarks would break, and a hidden screen would look like a missing
  feature.
- **Hiding an option by leaving it out of the saved section.** Rejected: the server replaces a whole
  section on save, so the option would fall back to its default.

## Addendum — every section in both modes (task 269, 2026-11-21)

Not a new decision: the rule for Configuration sections changes from "a section is advanced as a whole"
to "a section is always listed". The owner found no way to reach the host names and trusted proxies of a
station behind a reverse proxy (task 124) in the Simple mode. Both modes now list the same sections in
the same order; the mode only decides the options shown inside a section, as it already did for Storage
and Images. `SECTION_MODES` has no advanced section, `FIELD_MODES` has an entry for every section the
server describes, and a section whose options are all advanced shows the sentence with the count of
hidden options. The *Advanced screen* banner stays for the modules and for deep links to advanced-only
panels. The *Consequences* above that name four listed sections describe the first delivery. The
classification of the options is in [simple-forms.md](../../frontend/simple-forms.md#configuration-sections).


## Amendment 2026-12-24 — the switch may also appear in the menu

Decision of the project owner, who reviewed the mockups of the new menu (ADR-044) and kept their two-state
*Simple / Advanced* switch.

- The mode switch of *Configuration → General* stays. The menu variants may also show a two-state
  *Simple / Advanced* switch, which changes the mode directly.
- **One source of truth.** Both controls read and write the same stored preference (`swr.interfaceMode`, through the
  mode registry); changing one changes the other at once. There is no second state, no mode per screen and no
  per-variant mode.
- The indicator of ADR-044 decision 6 (hidden screens count, link to the switch) stays as a text next to the switch
  in the Simple mode. The banner on an advanced screen stays a pointer, not a switch.
- This replaces the sentence "the only switch is in *Configuration → General*" for the menu only; every other place
  that is not the menu or *General* keeps the single-switch rule. Applied by tasks 415 and 416.

## Amendment 2026-12-24 — the Simple mode does not list a section with advanced options only

Decision of the project owner (Processing, Monitoring and Database were named). It revises the task 269 addendum
(*every section in both modes*):

- A Configuration section is listed in the Simple mode when it has a simple option or a simple panel; the simple
  *Reception* setup is simple as a whole. A section that would only say how many options the Advanced mode adds is not
  listed. The rule is derived in the registry (`SECTION_MODES` from `FIELD_MODES`, `PANEL_SECTIONS` and `PANEL_MODES`),
  not written as a list of names. Today it hides Processing, Database, Monitoring and Satellite support; Network stays.
- Nothing is removed: the address of such a section (`?section=database`) opens it in the Simple mode under the
  *Advanced screen* banner, with all its options and panels, and it is listed while it is open. So it stays on screen,
  with any problem the server reported, when the mode changes to Simple.
- The Advanced mode is unchanged.

# ADR-046 — The Simple mode is a small application of its own

- **Status:** Accepted (the owner approved the mockup on 2026-12-24; the password step of decision 3 waits for its own approval)
- **Date:** 2026-12-24
- **Amends:** [ADR-026](ADR-026-global-interface-mode.md)
- **Mockup:** simple-mode.html, followed exactly

## Context

ADR-026 made the Simple mode a subset of the full interface: the same screens and menu, with fewer entries and options. The owner reported
that it is still too much for a beginner, who only wants to point an antenna and see beautiful pictures, and approved another design.

## Decision

1. **Own frame, same program.** In the Simple mode the interface shows three screens, *Images* (the home), *Antenna* and *Settings*, in a frame
   of their own without the menu, the search and the dashboard. They are pages of the same frontend, loaded on demand, on the same API and
   permissions. There is no second application, station setting or API for the mode.
2. **The mode stays what ADR-026 decided** about storage and default: a preference of the viewer (`swr.interfaceMode`), *Simple* by default. The
   switch to the Advanced mode is in *Settings*; the switches of the Advanced mode (menu and *Configuration → General*) lead back. The Advanced
   mode keeps everything of today. An address of the full interface still opens its screen, under the *Advanced screen* banner.
3. **First run.** While the station has no reception, one question per screen: location, satellite, receiver with Bias-T, alignment of the antenna,
   first picture. Each answer is saved on the station when given, so the first run continues where it stopped. The creation of the
   administrator password as the first screen is drawn and **is not built before the owner approves it**.
4. **Satellites.** All are shown. The highest one for the location, among those that can be received, is marked and preselected. One that cannot be
   received shows its reason and cannot be chosen. Without a location nothing is preselected. The rule is computed by the station.
5. **Alignment.** Direction, height and signal are separate steps. Only a button moves to another step.
6. **Pictures.** Only the USRG GeoColor pictures, kept 2 days by default. No infrared pictures, texts or files.
7. **Words.** One technical figure: the Viterbi corrections per frame, good below 500. No other figure or term of the reception.
8. **Honesty.** Real data or a plain sentence for what is missing, as everywhere (AGENTS.md section 4). No demonstration value of the mockup enters the product.

## Consequences

- The menu with the *Simple / Advanced* switch ([ADR-044](ADR-044-dashboard-styles-and-menu-variants.md)) is seen in the Advanced mode only; its *Simple* side opens the new screens.
- The registry of ADR-026 keeps deciding what is advanced inside the shared screens reached by address.
- GeoColor must be good at night before it is the only picture (task 438).
- Phone sensors need HTTPS; how to reach it without a frightening warning is open (task 444).

## Alternatives considered

- **Hiding more entries of the full interface.** Refused: the frame, the words and the first run would still be those of an expert tool.
- **A second frontend.** Refused: two builds, two sets of components and translations for one API.

## Amendment: types of picture and watermark (task 452, 2026-12-25)

Order of the owner, drawing approved the same day. Decision 6 changes:

- The Simple mode shows seven types of picture, three of them on in a new station (the Earth in colour, clouds, moisture). At least one stays on. The choice is kept in `images.simpleType*`.
- Turning a type off only hides it there. Its enhancement rule keeps running, because the public gallery and the Advanced mode may use it; turning a type on turns its rule and the automatic enhanced products on.
- The time chosen to keep pictures covers every type shown.
- The watermark is turned on and off there, with a name, the date and time, one of four corners and one of three sizes. A mark with a logo, repetition or a free position is only turned on and off.

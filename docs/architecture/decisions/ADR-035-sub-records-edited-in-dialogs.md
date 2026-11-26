# ADR-035 — Sub-records and the settings of a record are edited in dialogs

- **Status:** Accepted — owner's order of 2026-11-22 (review of Configuration → SDR). Decision 1 amended
  by [ADR-038](ADR-038-layout-styles-for-collection-screens.md) on 2026-11-26: on a collection screen an
  existing item is edited in its detail; adding an item and the sub-records of other screens keep the dialog.
- **Date:** 2026-11-22
- **Related:** [components.md](../../frontend/components.md#structured-editors), tasks 295 and 297, the
  spectrum display and receiver dialogs (`frontend/src/modules/spectrum/DisplayDialog.tsx`,
  `ReceiverDialog.tsx`), [ADR-034](ADR-034-remote-sdr-sources.md) decision 8.

## Context

Several screens open the form of one item inside the page, under the list it belongs to: a receiver
and its settings, a remote source, a raw IQ file, a pipeline instance. Each inline form has its own
"Done", the page keeps one Save for everything, and two forms open at once can show fields with the
same name (Configuration → SDR showed *Sample format* twice for one SpyServer receiver). The owner
found the SDR page "extremely complex" for an operator without technical knowledge and asked that
every sub-record be edited in a dialog, as the spectrum and waterfall settings already are.

## Decision

1. **A page lists; a dialog edits.** Adding or editing one item of a list (a sub-record) or the
   settings of one record opens a `Modal`. The page shows the list with each item's summary and
   state and the actions *Add*, *Edit*, *Remove* (confirmed); it never expands a form in place.
2. **One dialog per item.** Everything that configures one item is in its one dialog, grouped in
   parts; a setting appears once. A remote receiver's connection and its receiver settings are one
   dialog. A setting the item's driver fixes is shown as a fact, never as a selector with one choice.
3. **The dialog saves itself.** *Cancel* discards; *Save* validates and stores that item at once
   (through the same validation, confirmation of a change that affects the reception, and save
   endpoint as the page form), keeps the dialog open with the server's problems on its fields when
   refused, and closes on success. No other unsaved edit of the page is sent with it.
4. **Rare options are collapsed** inside the dialog (*More options*), not shown beside the common ones.
5. **Scope.** Plain options of a section (a number, a switch) stay in the page form with its Save.
   Rows of a simple list or key-value table (a host name, a frequency override) stay inline.

## Consequences

Configuration → SDR is rebuilt as one receiver list with dialogs for every driver (task 295); the
other screens with inline item forms move to dialogs in task 297. Each dialog needs its own focus,
keyboard and accessibility tests. Saving per item means two operators editing two items both reach
the revision check, as for any save.

## Applied

Task 295: Configuration → SDR (receivers of every driver, raw IQ files). Task 297 (audit of 2026-11-22): Configuration →
Pipelines (receptions), Antenna Alignment → Satellite (satellites defined for pointing) and the alignment log (a new
reading, also on the assistant's step 6). Already dialogs before: retention policies, enhanced products rules, users. Not
item forms: the orbital data upload (an action) and the key-value rows of the structured editors (decision 5).
Task 333 ([ADR-038](ADR-038-layout-styles-for-collection-screens.md)): the users of Administration became a collection screen;
adding a user keeps its dialog, resetting a password keeps its dialog, and the role is edited in the user's *Role* section. The
audit of the other list screens is in [layout-styles.md](../../frontend/layout-styles.md#screens).
Task 339: the retention policies became the collection screen *Retention Policies*; *Add policy* keeps its dialog (the editor of
task 257), and an existing policy is edited in its *Settings* section instead of the edit dialog.

## Alternatives considered

- **Keep inline forms, remove the duplicates.** Fixes the repeated field but not the long page, the
  several "Done" and the distant Save.
- **A separate page per item.** Loses the list context and needs routes for every sub-record.

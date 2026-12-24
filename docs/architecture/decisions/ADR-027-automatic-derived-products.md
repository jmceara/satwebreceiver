# ADR-027 — Automatic derived products: rules run on index events, below reception and storage

- **Status:** Accepted
- **Date:** 2026-11-19 (recorded with task 249)
- **Extends:** [data-flow.md](../data-flow.md) rule 10 (task 252)

## Context

The owner asked for the coloured, assembled images that Goestools' `goesproc` makes (the enhanced
infrared images, the false colour, the Level 2+ products in colour, with borders), configurable and
switchable. Tasks 096–106 and 244–248 make every one of them on demand; task 252 made two of them by
itself behind two switches. A station needs the general form: rules the operator enables, edits and
adds, run unattended, whose outputs are listed next to the originals and never get in the way of
reception.

## Decision

- **Trigger points.** A rule runs on the events of the image index (`Indexed`, `Updated`: an image that
  completes is an update of its row) for a **complete original image**, and on a **back-fill** the
  operator asks for (a rule over the originals of a time range, at most 31 days, counted first; never
  automatic, not even at an upgrade). A derived version, an incomplete image or a product that is not
  an image never triggers a rule.
- **Priority below reception and storage.** One low-priority thread of the Image Manager reads the
  events through a bounded subscription and submits each job to the bounded enhancement queue of task
  096. A full queue **drops the job and counts it**; lost events are counted too. A rule of several
  channels waits for the other channels of a scan in a table of at most 16 scans, each with the wait of
  its rule (1 to 60 minutes), and is **given up** with the missing channel. A back-fill does one product
  between two looks at the live events. Nothing in reception, storage or the interface waits for it.
- **Rules are configuration.** `images.enhancementRules` (rule identifier → rule) and the master switch
  `images.enhancedProducts`, edited through their own API (`/api/v1/images/enhanced-products`) after the
  Image Manager has checked that the rule can run (its operations and built-in recipe exist); the shape
  is checked by the configuration. A rule that cannot run is reported, never run. The default set equals
  the owner's Goestools configuration; without the keys the master switch and the rules follow the
  switches of task 252 (compatibility aliases from then on), so an upgraded station keeps making what it
  made. The master switch is off by default on every hardware profile: the cost was measured on Windows
  x86_64 only (task 249 execution log).
- **Product type and naming.** An output is a derived version (`stored_files` kind `enhanced`, the
  `derived/` area, a file named from its primary source and a digest of the work and the sources, PNG)
  listed in the index with product type `enhanced` and the **identifier of its rule** (migration 11,
  `product_index.rule`). Each rule is a product line of its own: the latest images partition by it, a
  series takes it, the gallery filters and groups by it. Its metadata names the rule and its product
  kind (`enhanced`, `false-colour`, `composite`) and the processing history records the work and the
  finish (overlay, legend). The same rule on the same sources is the same version (idempotent); a rule
  changed since **replaces** its output from that source (the old version is deleted with its rows).
- **Retention, compaction and the index.** A retention policy of the derived area may select one rule
  (`rule`); without it the derived versions are selected as before. The lossless compaction of task 223
  stays limited to received originals: a derived PNG is not compacted. A re-indexing never rebuilds a
  derived version (it walks the products area), so the rule of a row is never lost by it.

**Amendment (task 400).** The animation of task 392 is on in every built-in rule (24 frames of 500 ms) and the action of task 398 gives it to the rules it adds or restores and, when the owner agrees in the same confirmation, to the saved built-ins that are unedited and have none (`?enableAnimation=true`); a saved entry without the keys is still read as no animation and an edited rule keeps its own values. The bounds of task 392 are unchanged; the cost on a Raspberry Pi 3 is measured in [swr-image.md](../../modules/swr-image.md).

**Amendment (task 398).** A station that already saved `images.enhancementRules` keeps its rules, so built-in rules added later never reach it by themselves. The owner decided the remedy is an explicit action, not an automatic merge: `POST /api/v1/images/enhanced-products/add-missing` adds the built-in rules whose identifier is not saved (a deleted built-in counts as missing), with the built-in's own settings and `enabled`, and never changes, removes or back-fills anything else.

## Consequences

- The colour products of a Goestools station are made without the operator choosing a channel, a
  recipe or a gradient, and the rules editor stays the advanced way to change them.
- The overlay operation accepts a colour image and the colour operations keep the georeference, so a
  chain can draw borders after a gradient and a composition can be finished by a chain.
- The work is bounded but not free: on a full disk each default rule costs 2.7 to 4.9 s of one core on
  the PC it was measured on; a Raspberry Pi was not measured.

## Alternatives considered

- **A file of rules beside the configuration:** another document to back up, migrate and validate;
  rejected for the precedent of the retention policies (a map in the configuration with its own API).
- **A product type per rule kind** (`false-colour` instead of `enhanced`): the type filters, the badge of
  the enhanced versions and every check of a derived version would change; the rule column separates
  the lines without that.
- **Running the rules in the reception pipeline (a stage):** would put decoding and colouring on the
  reception path; refused by the reception-first rule.

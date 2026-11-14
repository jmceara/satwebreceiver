# ADR-019 — Weather text bulletins are classified and kept by policy, not stored wholesale

- **Status:** Proposed — confirm with task 211 (parser verified on the real bulletins) and task 212
- **Date:** 2026-11-14 (proposal studied from the captures of tasks 077 and 200)

## Context

The GOES-R HRIT/EMWIN broadcast carries a continuous stream of plain-text weather bulletins. The
EMWIN handler of task 084 delivers every one as a product, and Goestools does the same: it writes each
file to disk and does nothing else with it (no filtering, no parsing, no retention). Keeping every
bulletin forever grows without bound; keeping none discards the most useful content.

The capture of 2026-11-14 (40 minutes, reference set `goes19-hrit-emwin-long`) holds 912 EMWIN files,
847 of them text bulletins (about 21 per minute, 7.7 MB of text, about 280 MB per day uncompressed —
an estimate). Their composition:

| Group | AWIPS category (first 3 letters) | Bulletins | Value as stored text |
|---|---|---|---|
| Observations and telemetry | RWR 149, SAH 145, MIS 104, OBS 21, RVM/RVF 46, RRM 32 | about 500 | Low: only the latest value per station matters |
| Aviation | TAF 109 | 109 | Medium: only the latest per airport |
| Forecasts | PFM, AFD, ZFP, AFM, SFT, FWF, CWF | about 180 | Medium: replaced by the next one of the same office |
| Warnings and alerts | WSW, MWW, NPW, HWO, SPS, LSR | about 8–15 | High |

The window was a quiet Saturday; severe-weather days carry many more warnings, so this volume is not
a sizing figure. The bulletins have a regular structure that a filter can read without interpreting
prose: the WMO abbreviated heading (`TTAAii CCCC DDHHMM [BBB]`), the AWIPS product identifier
(category plus issuing site, for example `WSWHNX`), UGC lines naming the counties or zones and the
expiry (`CAZ323-325>330-150100-`), VTEC strings (`/O.NEW.KHNX.WW.Y.0007.261114T1650Z-261117T1200Z/`:
action, office, phenomenon, significance, tracking number, validity) and, for short-fuse warnings, a
`LAT...LON` polygon. Limits found: the EMWIN priority field does not identify warnings (21 of the 32
priority-1 files were New Zealand TAFs); priority 1 and 2 bulletins are broadcast twice; international
bulletins (Environment Canada warnings, Australian and New Zealand TAFs) do not follow UGC/VTEC.

## Decision

- **Classify every text bulletin** with a parser of the WMO heading, the AWIPS identifier, UGC and
  VTEC (task 211), recording what it could not parse instead of guessing.
- **Keep bulletins by retention tier**, decided per bulletin by rules (task 212):
  **A** — alerts (VTEC) and anything matching a watch area, kept until expiry plus a configurable
  number of days; **B** — products the operator chose to follow, kept a configurable number of days;
  **C** — latest only per key (station, airport, forecast office and product), each new bulletin
  replaces the previous one; **D** — not stored, only counted for statistics. A total storage budget
  with removal of the oldest tier B/A items is the safety net.
- **Duplicates are dropped** by name and content hash before the tier is chosen.
- **Operator-defined watch areas** (a place resolved to counties and zones, plus polygon tests for
  short-fuse warnings) and product filters select what is kept and notified (tasks 213, 214).
  Notifications reuse the alert channels of task 186 (task 215).
- **Raw files stay available upstream.** The classification and the tiers act on what the station
  stores and shows; the option of keeping the unprocessed LRIT files (`plugins.goesHritStoreLritFiles`)
  is unchanged.
- **No simulated coverage.** A bulletin of an unparsed format is shown as such. The interface states
  that EMWIN reception is not guaranteed (incomplete files are discarded) and that the service is not
  a substitute for official warning channels (AGENTS.md).

## Consequences

- Storage is bounded: tiers A and B are small, tier C is one entry per key, tier D occupies nothing.
- A new document, `docs/protocols/weather-bulletins.md`, holds the parsing rules with a source and
  status per row; tests run against the 847 real bulletins of the reference catalogue.
- Geographic reference data (NWS zones and counties, a place-name table) enters the repository with its
  license assessed under `docs/compliance/licensing.md`.
- Alerts on bulletin content are post-1.0 (task 215 depends on 186); classification and retention
  (211, 212) do not depend on it.
- The decision stays Proposed until the parser has been verified on the real bulletins; rules about
  quantities (default retention days, storage budget) are settings, not fixed by this ADR.

## Alternatives considered

- **Store every bulletin:** simple, unbounded growth, no usefulness beyond a file archive.
- **Store nothing and show only a live feed:** loses history and cannot alert on a place after the fact.
- **Filter on the EMWIN priority field or on file names only:** the priority does not identify
  warnings and names do not carry the area; parsing the body is required.
- **Use natural-language models to read prose:** unnecessary for the structured part, non-deterministic
  and not testable against the catalogue.

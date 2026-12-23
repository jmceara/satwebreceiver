# Weather bulletins: structure and classification

How the text of an EMWIN bulletin (the products of kind `text` of [emwin.md](emwin.md)) is turned into
a structured record: WMO abbreviated heading, AWIPS product identifier, UGC strings, P-VTEC strings,
`LAT...LON` polygons, headlines, class and retention keys. Task 216, normative for
`crates/swr-plugin-goes-hrit/src/bulletin.rs`
([module](../modules/swr-plugin-goes-hrit.md#weather-bulletin-classification)). Decision:
[ADR-019](../architecture/decisions/ADR-019-weather-bulletin-triage.md).

Every row has a source and a status: **confirmed** (official document read for this task),
**implementation only** (the rule is what the 847 real bulletins of the reference catalogue and the
parser agree on; the official document that defines it is named but was **not** re-read in this
session), **open** (not verifiable with the sources and data available). Verification date of every
row: **2026-12-23**. Nothing here is copied from the NWS directives; they are cited.

## Sources

| Id | Issuer, title | Use |
|---|---|---|
| B1 | WMO, *Manual on the Global Telecommunication System* (WMO-No. 386): abbreviated heading, data type designators `T1T2`, `BBB` | heading, designator table |
| B2 | NWS Directive 10-1701, *Text Product Formats and Codes*; 10-1702, *Universal Geographic Code (UGC)*; 10-1703, *Valid Time Event Code (VTEC)* | AWIPS identifier, UGC, P-VTEC, polygon, headline |
| B3 | The 847 real text bulletins of `goes19-hrit-emwin-long` (GOES-19, 2026-11-14 16:48–17:28 UTC, [data](../../tests/data/goes-hrit/README.md)) | every row marked "R" |
| B4 | The 30 bulletins of `goes19-hrit-lrit-nominal` (2026-11-11), kept in Git | tests in the repository |

Not obtained: the text of B2 (no network access in the session that wrote this). Rules sourced to B2
that the data agree with are "implementation only"; reading the directives is open item BULL-OPEN-01.

## Heading and identifier

| Id | Rule | Source | Status |
|---|---|---|---|
| BULL-HEAD-01 | The first line that holds text is the abbreviated heading `TTAAii CCCC DDHHMM [BBB]`: four letters and two digits, four letters, six digits, an optional three-letter `BBB`. Leading blank or control-only lines (SOH, CR, LF) are skipped. The text uses `\r\r\n` line ends (R) or `\n`; trailing `\r` is dropped | B1; R (847 of 847 headings) | implementation only |
| BULL-HEAD-02 | `BBB` first letters: `RR` delayed, `AA` amended, `CC` corrected; any other is kept as written with kind `other` | B1 | implementation only |
| BULL-HEAD-03 | Text with no such first line is `NotParsed` ("no WMO abbreviated heading"), class `other`, no field | — | implementation only |
| BULL-AWIPS-01 | The line after the heading is the AWIPS identifier `NNNxxx` when, trimmed, it is 4–6 uppercase letters or digits, the first three being letters; the first three are the category, the rest the site. `METAR` and `SPECI` are report keywords and never identifiers. Absent for METAR/SPECI/TAF bulletins of the contiguous US (R: 480 of 807 NWS bulletins have one) | B2; R | implementation only |
| BULL-AWIPS-02 | The identifier on this line is not the 8-character name of the EMWIN file (`TAFHFOHI` in the name, `TAFHFO` in the text; `HNWA50US` in a name over a `TWOCP` bulletin); the text line is used | R | implementation only |
| BULL-ORIG-01 | A bulletin is of NWS origin when `CCCC` starts with `K` or `P`, or is `TJSJ` or `NSTU`. Others (Environment Canada `CW..`, `NF..`, `YB..`, `RJTD`, `EGRR`, `NZ..`…) are classified by heading only and marked `NotParsed` with the reason; no field of the body is read. R: 807 NWS, 40 not parsed | B1; R | implementation only |

## Classes

| Id | Rule | Source | Status |
|---|---|---|---|
| BULL-CLASS-01 | Class from the AWIPS category (first three letters) by `CATEGORY_TABLE`: alert (TOR SVR SVS FFW FFS FFA FLW FLS FLA WSW NPW RFW CFW MWW SMW EWW SPS HLS TCV WCN DSW AVW AVA TSU CEM EQR SQW), forecast (AFD AFM ZFP PFM FWF FWS SFT SFP SRF HWO TWO TWD TWS TCD TCP TCM QPF), observation (RWR CLI CLM CF6 OBS), aviation (TAF AWW), hydrology (RVA RVD RVF RVM RVS RRA RRM RRS ESF HYD), marine (CWF OFF HSF GLF NSH TID). Each entry is a product category of the public AWIPS product list (B2); an entry is listed only when its meaning is known. A category not listed is `other` | B2 | implementation only |
| BULL-CLASS-02 | Categories seen in the real data and left in `other` because their class is not established: CGR MTR OMR OPU OSO PNS QPS REC STA TST (and the DCS data of the `SXMN`/`MISDCP` bulletins, whose text is hexadecimal) | R | open |
| BULL-CLASS-03 | Without an AWIPS identifier (METAR, SPECI, TAF of the contiguous US, foreign bulletins) the class comes from the first two letters of `TTAAii` by `DESIGNATOR_TABLE`: SA SP SM SI SN observation, FT FC UA WS WA aviation; otherwise `other` | B1 | implementation only |
| BULL-CLASS-04 | Class counts on the 847 bulletins: alert 4, forecast 182, observation 345, aviation 105, hydrology 85, marine 13, other 113 | R | implementation only |

## UGC

| Id | Rule | Source | Status |
|---|---|---|---|
| BULL-UGC-01 | A UGC string starts a line with `SSFNNN` (two letters, `C` county or `Z` zone, three digits) and consists only of uppercase letters, digits, `-` and `>`. It ends with the expiry `DDHHMM`, normally followed by `-`; the regional roundups (`RWR`) omit that last `-` (R: 18 strings) and some lines carry trailing blanks, both accepted | B2; R | implementation only |
| BULL-UGC-02 | A string longer than a line wraps: following lines made only of UGC characters are joined until the one that ends with the expiry. A continuation that is not UGC text, or the end of the bulletin, leaves the string unparsed | B2 | implementation only |
| BULL-UGC-03 | Tokens separated by `-`: a token with a state prefix `SSF` opens a group; a bare `NNN` or a range `NNN>NNN` belongs to the open group. Ranges are stored as ranges, never expanded in memory. A number that is not three digits, a reversed range, a bare number before any group, or an expiry that is not `DDHHMM` with day 1–31, hour 0–23, minute 0–59 makes the string unparsed (listed, not repaired) | B2; R | implementation only |
| BULL-UGC-04 | The expiry carries day, hour and minute only. The month and year are not in the bulletin and are not inferred | B2 | implementation only |
| BULL-UGC-05 | Real malformed strings, listed as unparsed: `MTZ028>42-…` (a two-digit range end, KTFX roundup) and `…-FLZ074-172-MI076-` (a group prefix lost, two KCHS `OPU` bulletins) | R | confirmed by the data |

## VTEC

| Id | Rule | Source | Status |
|---|---|---|---|
| BULL-VTEC-01 | A P-VTEC string is a whole line `/k.aaa.cccc.pp.s.####.yymmddThhnnZ-yymmddThhnnZ/`: class `O T E X`, action `NEW CON EXT EXA EXB UPG CAN EXP COR ROU`, office, two-letter phenomenon, one-letter significance, four-digit tracking number, two times. A line that starts `/O.`, `/T.`, `/E.` or `/X.` and does not follow it is unparsed | B2; R (15 strings) | implementation only |
| BULL-VTEC-02 | `000000T0000Z` is "not specified" and becomes `None`; no time is invented. The two-digit year is read as 20yy | B2 | implementation only |
| BULL-VTEC-03 | The event identifier is office, phenomenon, significance and tracking number (`KPAH.SV.W.0370`); the year is not part of it, so a tracking number reused in a later year is the same key (see BULL-OPEN-02) | B2 | implementation only |
| BULL-VTEC-04 | H-VTEC lines (`/NWSLI.s.ic.begin.crest.end.r/`) are recognized and skipped, not decoded (hydrology values are out of scope) | B2 | open |

## Segments, polygon, headline

| Id | Rule | Source | Status |
|---|---|---|---|
| BULL-SEG-01 | A line of `$$` ends a segment. A segment is kept when it holds a UGC string, a VTEC string, a polygon or a headline | B2 | implementation only |
| BULL-POLY-01 | A `LAT...LON` block is the line of that start and the following lines made only of digits and blanks. The values are pairs: latitude with four digits, longitude with four or five, in hundredths of a degree **as written** (western longitudes positive); nothing is converted. A block with an odd count, other lengths, latitude above 9000 or longitude above 36000 is unparsed. R: 0 in the 847 (found in the 30 of B4: 1) | B2; B4 | implementation only |
| BULL-HEAD-04 | A headline is a line that starts with `...`, joined with the following lines (at most six) until one ends with `...`, with the dots removed. It is decoded in alert-class bulletins only: elsewhere such lines are area names (`...Central New York...` in a roundup) | B2; R | implementation only |

## Retention keys

| Id | Rule | Source | Status |
|---|---|---|---|
| BULL-KEY-01 | Alert-class bulletins: one `vtec:<event>` key per distinct VTEC event. Observation and aviation bulletins that name reports: one `station:<ICAO>` (observation) or `airport:<ICAO>` (aviation) key per station, in order, without repetition. Every other bulletin with an AWIPS identifier: `product:<CCCC>:<identifier>` (office plus product). Without any of these (foreign, hexadecimal DCP data): `heading:<TTAAii>:<CCCC>` | ADR-019 | implementation only |
| BULL-KEY-02 | Stations are the first token after `=` (or the start) that is not a report keyword (`METAR SPECI TAF AMD COR RTD CCA CCB`) and has four letters or digits starting with a letter; `NIL` reports count. Only NWS bulletins with no AWIPS identifier, or with the `TAF` category, are read for stations; no other text is read as a report | R | implementation only |

## Retention tiers

Task 212 ([ADR-019](../architecture/decisions/ADR-019-weather-bulletin-triage.md)), module
`swr_storage::bulletins` ([swr-storage.md](../modules/swr-storage.md#weather-bulletins)). The rules
act on the classification above; every number is a setting of the policy with limits (clamped).

| Id | Rule | Source | Status |
|---|---|---|---|
| BULL-RET-01 | Duplicates are dropped before the tier is chosen: a bulletin whose content hash (SHA-256 of the bytes, which include the WMO heading) was seen is a duplicate, whatever its file name. The hash is remembered in a ring of 16 384 and in the index of what is stored | ADR-019 | implementation only |
| BULL-RET-02 | Tier A: a bulletin with at least one operational or experimental P-VTEC string (a `T` test string is not an alert). Kept until the expiry of the event plus `alertGraceDays` (default 3, 0–90). Never removed by the budget before its expiry. An alert that arrives already past expiry plus grace is not stored (counted as expired on arrival) | ADR-019 | implementation only |
| BULL-RET-03 | Tier B: a bulletin one of whose retention keys matches an entry of the follow list (exact, or by prefix when the entry ends in `*`), and that is not tier A. Every bulletin is kept for `followDays` (default 30, 1–365) from reception; it is not replaced | ADR-019 | implementation only |
| BULL-RET-04 | The expiry of an alert is the latest end its VTEC strings state, or the UGC expiry (resolved to the first such day and time not before the issue time) when none states one, and never later than the issue time plus `maxEventDays` (default 14, 1–60). The heading `DDHHMM` is resolved to the latest such time not later than one day after reception. The bound answers BULL-OPEN-02 | ADR-019 | implementation only |
| BULL-RET-05 | Tier C: any other bulletin with a retention key whose class is not in `dropClasses`. One bulletin per key: a bulletin wins a key when no bulletin holds it or the holder has an issue time not later than its own; it is stored when it wins at least one key, and an older bulletin that no longer holds any key is deleted (replaced). A bulletin that wins no key is dropped as older. An equal issue time replaces | ADR-019 | implementation only |
| BULL-RET-06 | Tier D: not stored, only counted: the classes of `dropClasses` (default `other`) and a bulletin with no retention key (no key means nothing could replace it, so it could not be bounded) | ADR-019 | implementation only |
| BULL-RET-07 | Budget: the compressed files total at most `budgetBytes` (default 256 MiB, 1 MiB–64 GiB). When exceeded, the oldest tier B (by issue time) goes first, then the oldest tier A already expired (grace ignored), and as a last resort the oldest tier C; never a tier A that has not expired. When nothing else may go the shortfall is counted (`budgetBlocked`). Each removal is recorded (identifier, tier, class, size, reason) and counted | ADR-019 | implementation only |
| BULL-RET-08 | Statistics per tier and per class: received, stored, replaced, dropped, removed; and the totals of duplicates, older, expired on arrival, too large, queue drops, budget removals, bytes freed, shortfalls and failures | ADR-019 | implementation only |
| BULL-RET-09 | The search database ([text-index.md](../modules/text-index.md), task 376) records each bulletin that reaches the store: with the reference of its file when stored, and, while `textIndexBulletinDays` > 0, also those only counted (tier D), found older or expired on arrival; never duplicates or refused ones. Not an import: only what arrives after the feature is on | task 376 | implementation only |
| BULL-RET-10 | A bulletin file removed by BULL-RET-02..07 loses its reference in the index row (the text stays, up to `textIndexBulletinDays`); with `textIndexBulletinDays` = 0 the row goes in the same flush and bulletins that are only counted are not recorded | task 376 | implementation only |

**Results on the 847 real bulletins** (`cargo test -p satwebreceiver --release --bin satwebreceiver
bulletins -- --ignored`, default policy, no follow list, received at the capture times): 4 alert
bulletins stored in tier A (the 15 VTEC strings), 0 in tier B, 730 reach tier C (10 older than the
holder of their keys and dropped, 720 stored, 217 of them later replaced, 503 remain), 113 counted in tier D
(class `other`), no duplicates (the capture has none by content). Raw text 7 735 736 octets, stored
871 209 (compressed, thinned). A second replay stores nothing. With every station, airport and product
followed and the smallest budget (1 MiB) the total never exceeds the budget, 61 tier B and C items are
removed and no alert.

**Settings and run time (task 212).** The numbers are the `storage.bulletin*` options (budget, alert grace days, follow
days, longest event, follow list, dropped classes), with the limits above; they apply at the next cycle of the worker
without a restart. The statistics of BULL-RET-08 are published as the `bulletins.*` readings of the monitor
([app.md](../modules/app.md#weather-bulletin-retention)). The stage hands text products to the store through a bounded
queue and never waits for it; a bulletin refused by a full queue is counted (`queue_dropped`).

## Real bulletins: results

Run on `goes19-hrit-emwin-long` (`cargo test -p swr-plugin-goes-hrit --release --test bulletin_long -- --ignored`),
with the independent count of `tests/data/goes-hrit/tools/bulletin-counts.py` (regular expressions over
the whole text, written separately):

| Quantity | Parser | Independent count |
|---|---|---|
| Text bulletins | 847 | 847 |
| WMO headings parsed | 847 | 847 |
| NWS origin | 807 | 807 |
| UGC strings | 3 967 | 3 967 |
| UGC numbers (ranges expanded) | 12 873 | 12 873 |
| Malformed UGC strings (listed as unparsed) | 3 | 3 |
| P-VTEC strings | 15 | 15 |
| Polygons | 0 | 0 |

**Not fully parsed, each explained:**

- 40 bulletins of non-NWS origin, `NotParsed` by BULL-ORIG-01: Environment Canada (18: `CWAO` 15 observations, `CWVR` a warning, `CWWG` and `CWNT` forecasts), Fiji (`NFFN` 8), Australia (`YBBN` 3, `AMMC` 2), Japan (`RJTD` 1), New Zealand (`NZKL` 3), French Polynesia and Tahiti (`NFTF` 2, `NTAA` 1), Vanuatu (`NVVV` 1) and the United Kingdom (`EGRR` 1).
- 3 bulletins with one unparsed line each: one KTFX roundup with `MTZ028>42` and two KCHS `OPU` bulletins with `MI076` (BULL-UGC-05). The remainder of each bulletin is parsed.
- Every other bulletin parses completely: no unparsed line.

Free text, tables, METAR/TAF values and the hexadecimal DCP data are not interpreted (out of scope).

## Open items

| Id | Item |
|---|---|
| BULL-OPEN-01 | Read B2 (Directives 10-1701/1702/1703) and the WMO Manual and confirm or correct the rows marked "implementation only"; extend `CATEGORY_TABLE` with the categories of BULL-CLASS-02 once their class is established |
| BULL-OPEN-02 | Resolved by BULL-RET-04 (task 212): the age of an alert event is bounded by `max_event_days`, so a tracking number reused in a later year cannot keep an old bulletin alive |
| BULL-OPEN-03 | The bulletins have no alert-class sample with a polygon in the 847 (a quiet weather day); polygon parsing is verified on the 30 of B4 and on synthetic text only |

## Geographic reference data

Task 213, module `swr_plugin_goes_hrit::geo`. Maps a place or a point to the UGC county and zone codes
that bulletins use, and tests a point against a warning polygon. Offline, no new dependency.

- **File** (`SWRG`, version 1, little endian): three `u8`-prefixed texts (source, version, date), zone
  and place counts (`u32`), then per zone the 6-character UGC code, name, centroid, bounding box
  (`f32`), ring count (`u16`) and rings (`u32` count, `f32` lat/lon pairs); per place name, state
  (2 bytes) and `f32` lat/lon. Built by `tools/geo-reference/build_reference.py`
  (see `crates/swr-plugin-goes-hrit/data/README.md`). Coordinates: lat north, lon east positive.
- **Resolution**: `resolve_place` / `resolve_point` return `Exact` (point inside the boundaries: at
  most one county and one zone), `Approximate` (nearest centroid, only for zones the file holds without a
  boundary, within 25 km) or `Unsupported`. An unknown place, a point outside every boundary or inside a
  hole, and a name shared by several places without a state are `Unsupported`; a zone is never guessed.
  A point on a shared edge belongs to the first zone by code.
- **Polygon test**: `point_in_ring` (even-odd, `Inside`/`Outside`/`Edge`) and
  `point_in_bulletin_polygon`, which converts the bulletin units (hundredths of a degree, west positive).
  Polygons across the antimeridian are not supported.
- **Lazy loading**: `LazyReference` reads and parses on first use, so start-up and reception never
  wait for it.
- **Tests**: `tests/geo.rs` on the synthetic fixture (not geography).

| Id | Item |
|---|---|
| BULL-GEO-01 | The official NWS and Census files are not yet in the repository (no network in the session that did task 213): download, verify licence and date, build `ugc-reference.bin`, record size, load time and memory (development machine and Raspberry Pi 3), add the table of known places checked against the official data, and the licensing entries |

# HimawariCast

Feasibility, carrier, transport and file format of HimawariCast, the dissemination of the images of the
Himawari satellites by the Japan Meteorological Agency (JMA) through a commercial communication
satellite. Task 368 (epic 178); consumers: tasks 369 (files), 370 (transport stream), 371 and 372
(DVB-S2), 373 (images), 374 (plugin) and 375 (real reception). Requirement:
[../requirements/plugins-satellites.md](../requirements/plugins-satellites.md).

This document is **normative for the code**: the tasks define their constants from the rows below and
cite the row id. It is not the Himawari-9 relay of the GOES HRIT broadcast, which is another signal with
another file dialect ([LRIT-IMG-16 to -19](lrit.md#image-products), task 344).

Status values: **official** (stated by JMA, ETSI or the satellite's operator), **measured** (verified on
the real datagrams and files of the [reference sets](../../tests/data/himawaricast/README.md)),
**implementation only** (used by the open-source receivers at the commits given, not found in an official
text), **computed** (derived here from the rows cited), **inferred** (consistent with every source, proved
by none). Verification date of every row: **2026-12-23**, the date the sources were retrieved and read.

## Sources

| Id | Issuer, title, revision | Obtained from | Retrieved |
|---|---|---|---|
| S1 | JMA, *HimawariCast* service page (technical requirements, equipment, software; no page date; newest entry of its news page 23 July 2026) | `data.jma.go.jp/mscweb/en/himawari89/himawari_cast/himawari_cast.php`, `…/himawari_cast/morenews.html`; Japanese: `…/mscweb/ja/info/himawaricast_recive.html`, `…/himawaricast_notice.html` | 2026-12-23 |
| S2 | JMA, *HimawariCast: dataset*, 13 December 2022 | `…/himawari_cast/note/HimawariCast_dataset_20221213_en.pdf` | 2026-12-23 |
| S3 | JMA, figure *JCSAT-2B* (antenna diameter by region), linked by S1 | `…/himawari_cast/fig/antenna_size_en.png` | 2026-12-23 |
| S4 | JMA, *Himawari Services*, leaflet of November 2026 | `jma.go.jp/jma/en/Publications/202611_Himawari_Services.pdf` | 2026-12-23 |
| S5 | ETSI EN 302 307-1 V1.4.1 (2014-11), *DVB-S2* | `etsi.org/deliver/etsi_en/302300_302399/30230701/01.04.01_60/` | 2026-12-23 |
| S6 | ETSI EN 301 192 V1.7.1, *DVB specification for data broadcasting* | `etsi.org/deliver/etsi_en/301100_301199/301192/01.07.01_60/` | 2026-12-23 |
| S7 | `sam210723/himawari-rx` 0.1.3, commit `f257b5bb51f45fe4556bf2c226a90c03d1f0ec5c` (last change 2022-05-04, repository archived 2024-05-06), MIT: `src/assembler.py`, `src/file.py`, `scripts/`, `samples/` | GitHub | 2026-12-23 |
| S8 | SatDump (`SatDump/SatDump`), commit `9fee0793c7d42bea2d401d330422e18c33c126fa` (2026-10-22), GPL-3.0: `resources/pipelines/Himawari.json`, `plugins/himawari_support/himawaricast/`, `src-core/common/mpeg_ts/fazzt_processor.cpp` | GitHub | 2026-12-23 |
| S9 | Satbeams, *JCSAT-2B* (as summarized by a web search; the page itself was not read) | `satbeams.com/satellites?id=2626` | 2026-12-23 |
| S10 | JMA, *Terms of Use* of its website | `jma.go.jp/jma/en/copyright.html` | 2026-12-23 |

Not obtained: a specification of the KenCast Fazzt protocol (proprietary, none published); the
transponder's EIRP in figures; ISO/IEC 13818-1 (transport stream) and 13818-6 (DSM-CC sections), whose
fields are taken from S6 and from the open-source receivers.

## Feasibility

| Row | Question | Answer | Source | Status |
|---|---|---|---|---|
| HC-SVC-01 | Is it operating? | Yes. JMA lists it as a current service in November 2026 (34 national services receive it, S4); its notices of 2026 are maintenance and sun interference only, none announces an end or a replacement (S1). JMA plans an "update of HimawariCast receiving systems" without details, and Himawari-10 for the Japanese fiscal year 2030 (S4) | S1, S4 | official |
| HC-SVC-02 | Who transmits? | **JCSAT-2B** (SKY Perfect JSAT), geostationary at 154° E, since July 2016. **Not** the imaging satellite | S1; longitude: S7, S9 | official (satellite); implementation only (longitude) |
| HC-SVC-03 | Who images? | Himawari-9, at 140.7° E, operational since 2022-12-13. No file names the satellite number | S1, S2; navigation header `GEOS(140.70)` | official |
| HC-SVC-04 | Coverage | East Asia, South-East Asia, Oceania and the western and central Pacific: longitudes of about 75° E to 125° W seen from 154° E. **The Americas (except Alaska's edge), Europe and Africa are outside** | S3 | official (estimate of JMA) |
| HC-SVC-05 | Access condition | None: no registration needed (S1), no key, no encryption seen in the real datagrams. JMA provides its satellite data "on a free and unrestricted basis" (S4); its website terms are the Public Data License 1.0, compatible with CC BY 4.0, source cited (S10), and do not mention the disseminated files. JMA states that a KenCast Fazzt Professional Client "must be installed; no substitute available": see [open item H1](#open-items): decided, the own Fazzt reader ships, it is not the official client | S1, S4, S10; reference set | official; measured (no encryption) |
| HC-SVC-06 | Antenna | 2.4 m dish, 19.6 dB/K, over the whole coverage; 1.8 m, 16.5 dB/K, in its centre (Micronesia, Papua New Guinea), for 99.5 % availability; C-band feed with a linear LNB (PLL type in JMA's list). A 4 148 MHz band-pass filter against 4G/5G | S1, S3 | official |

### Fit with the supported receivers

| Row | Item | Value | Source | Status |
|---|---|---|---|---|
| HC-RX-01 | Occupied bandwidth | 2 586 148 × (1 + 0.2) = **3.103 MHz** | HC-CAR rows | computed |
| HC-RX-02 | Tuned frequency | a C-band LNB with a 5 150 MHz oscillator gives 5 150 − 4 148 = **1 002 MHz**, **spectrum inverted** (oscillator above the signal). No supported receiver tunes 4 148 MHz | S7; computed | computed |
| HC-RX-03 | Airspy Mini | **fits** at 6 MS/s only; 3 MS/s is narrower than the carrier | [airspy.md](../hardware/airspy.md); computed | computed, not tested |
| HC-RX-04 | Airspy R2 | fits at 10 MS/s; not at 2.5 MS/s | as above | computed, not tested |
| HC-RX-05 | RTL-SDR | **does not fit**: lossless up to 2.56 MS/s on the tested unit, below 3.103 MHz | [rtl-sdr.md](../hardware/rtl-sdr.md) | computed |
| HC-RX-06 | LNB supply | 13 to 18 V, which the 4.5 V Bias-T of the receivers does not give: an external power inserter with a DC block towards the receiver | practice | practice; not tested |
| HC-RX-07 | Processing load | 2.586 Msym/s demodulated at 6 MS/s and 77.7 LDPC frames of 64 800 bits per second. Measured by tasks 371 and 372; **no hardware profile is promised** | computed | computed |

**Verdict (2026-12-23): go for the software, no reception possible at the project's station.** The carrier
fits the Airspy receivers, uses published standards up to the datagrams, and the only undocumented layer
(Fazzt) is verified here on real datagrams. The station's fixed L-band antenna points at GOES-19 and
cannot receive this service; a real reception needs another station (task 375).

## Carrier

| Row | Parameter | Value | Source | Status |
|---|---|---|---|---|
| HC-CAR-01 | Downlink frequency, polarization | 4 148.000 MHz, linear **horizontal** | S1 | official |
| HC-CAR-02 | Standard, modulation, code | DVB-S2, QPSK, FEC 3/5 (MODCOD 5) | S1; S5 table 12 | official |
| HC-CAR-03 | Roll-off | 0.20 | S1 | official |
| HC-CAR-04 | Symbol rate | 2 586 148 sym/s ("2,586.148 ksps") | S1 | official |
| HC-CAR-05 | FECFRAME | normal, 64 800 bits | S8 (`shortframes: false`); HC-CAR-07 | implementation only |
| HC-CAR-06 | Pilots | on | S8 (`pilots: true`); HC-CAR-07 | implementation only |
| HC-CAR-07 | Check of the two rows above | with normal frames and pilots the net rate is 2 586 148 / 33 282 × 38 608 = **3 000 000 bit/s**, a round figure; the other three combinations give 3.073, 2.927 and 2.991 Mbit/s | HC-CAR-04; S5 | computed, **inferred** |
| HC-CAR-08 | Threshold | Es/N0 2.23 dB (QPSK 3/5, normal frame, quasi error free, ideal receiver) | S5 table 13 | official |
| HC-CAR-09 | Physical layer scrambling | code n = 0, the default for broadcast | S5 §5.5.4; S8 uses no other | inferred |

## DVB-S2 layers

What the receiver implements of S5: single transport stream, constant coding, QPSK 3/5, normal frames.
The clause is the reference; only the values the code needs are repeated.

| Row | Parameter | Value | Source |
|---|---|---|---|
| HC-PL-01 | `PLFRAME` | header 90 symbols, 360 slots of 90 symbols, 22 pilot blocks of 36 after every 16 slots (none at the end): 33 282 symbols; 32 490 without pilots | §5.5, table 11 |
| HC-PL-02 | Header modulation | π/2-BPSK: odd positions `(1−2y)(1+j)/√2`, even positions `(1−2y)(−1+j)/√2` | §5.5.2 |
| HC-PL-03 | Start of frame | 26 symbols, `0x18D2E82` | §5.5.2.1 |
| HC-PL-04 | PLS code | MODCOD (5 bits) and TYPE (size, pilots): bi-orthogonal (32,6) code, each bit repeated, the repetition inverted when pilots are on, scrambled with a 64-bit word | §5.5.2.2 to §5.5.2.4 |
| HC-PL-05 | Physical layer scrambling | Gold sequence of `1+x⁷+x¹⁸` and `1+y⁵+y⁷+y¹⁰+y¹⁸`, a rotation by `R·90°`, restarted after each header; pilots are scrambled too | §5.5.4 |
| HC-PL-06 | Constellation | QPSK, Gray: first bit on I, second on Q, `0` positive | §5.4.1 |
| HC-FEC-01 | LDPC | n = 64 800, k = 38 880, q = 72, table B.5 | §5.3.2.1, annex B |
| HC-FEC-02 | BCH | N = 38 880, K = 38 688, t = 12, GF(2¹⁶), generator = the product of the 12 polynomials of table 6a | §5.3.1 |
| HC-BB-01 | Base-band scrambling | `1+x¹⁴+x¹⁵`, initial `100101010000000`, restarted on every frame | §5.2.2 |
| HC-BB-02 | `BBHEADER` | 10 octets: MATYPE, UPL (1 504), DFL, SYNC (`0x47`), SYNCD, CRC-8 (`x⁸+x⁷+x⁶+x⁴+x²+1`, initial 0) | §5.1.6 |
| HC-BB-03 | User packets | 188 octets whose sync octet is replaced by the CRC-8 of the **previous** packet; they run on from frame to frame, the first whole one at SYNCD bits | §5.1.4, §5.1.5 |

## Transport stream to datagrams

| Row | Parameter | Value | Source | Status |
|---|---|---|---|---|
| HC-TS-01 | PID | 1001 (`0x3E9`) | S1 | official |
| HC-TS-02 | Encapsulation | multiprotocol encapsulation: `datagram_section`, table id `0x3E`, 12-octet header, CRC-32 | S6 §7; S7 (`tsp -P mpe`), S8 | implementation only |
| HC-TS-03 | Datagram | IPv4, UDP, to 239.0.0.1 port 8001 | S1 | official |
| HC-TS-04 | Offset of the Fazzt datagram in the section | 40 = 12 + 20 (IPv4 without options) + 8 | S8 | implementation only |

## Fazzt datagrams

Field positions in the UDP payload, little-endian. Read from S7 and S8 and verified on 176 file-information
and 474 file-content datagrams received on 2020-07-06 (the reference set).

| Row | Datagram | Fields | Status |
|---|---|---|---|
| HC-FZ-01 | every one | 0: `0x00`; 1: type (1 content, 3 information, 255 complete); 2–3: length of the whole datagram; 4–7: file identifier | measured (types 1 and 3); implementation only (type 255) |
| HC-FZ-02 | content (type 1), 1 427 octets | 8–11: part number from 0; 12–15: zero; 16–: part data, 1 411 octets | measured |
| HC-FZ-03 | information (type 3), 242 octets for an image | 56–59: octets per part (1 411); 60–63: time; 72–75: number of parts sent; 84–: file name, zero-terminated; then, counted from the zero after the name (`z`): `z`+56: file length (8 octets), `z`+64: length of all parts (8 octets), `z`+72: path, zero-terminated | measured (18 files) |
| HC-FZ-04 | order and repetition | the information datagram is repeated 1 to 18 times among the content; it may come after the first parts | measured (repetition); S7 (order) |
| HC-FZ-05 | redundant parts | the number of parts sent exceeds the parts that hold the file, `⌈length / 1 411⌉`, by 11 to 12 % (374 of 416, 2 210 of 2 460). The file is the first `length` octets of the parts in order; the rest is an erasure code of **unknown construction**, not used here: a lost data part makes the file incomplete | measured (counts); inferred (purpose) |
| HC-FZ-06 | integrity | no checksum of the file was identified (a 16-octet field is a random identifier, version 4 UUID). The bzip2 block and stream CRC-32 protect the content | measured |
| HC-FZ-07 | bounds | the largest file of S2 is 75 MB over 10 segments; a larger announced length than the code's bound is refused | S2; computed |

## Files

| Row | Item | Value | Source | Status |
|---|---|---|---|---|
| HC-FILE-01 | Compression | bzip2, **several streams one after the other** in a file (made with `pbzip2`) | S1; reference sets | measured |
| HC-FILE-02 | HRIT images | `IMG_DK01<band>_<YYYYMMDDhhmm>_<nnn>.bz2`, 10 segments numbered from 1, every 10 minutes: 14 bands (all but 1 and 2 of the 16; `VIS` is band 3) at 4 km, `VIS` at 1 km, and band 7 at 2 km as `B07` from 08:00 to 21:50 UTC. The band code is that of [LRIT-IMG-17](lrit.md#image-products); the time is the start of the observation | S2 | official |
| HC-FILE-03 | LRIT images | the same names with **the minute plus one** (`…1111` for the 11:10 observation), 4 bands (`VIS`, `IR1`, `IR3`, `IR4`) at 5 km, 10 segments | S2 | official |
| HC-FILE-04 | Other files | `GS<YYMMDD>.Z<hh>.bz2` (forecast grids), `essential_1_<time>.tar.bz2` (surface and upper-air observations), `essential_2_<time>.tar.bz2` (ASCAT winds), in the SATAID format | S2 | official |
| HC-FILE-05 | HRIT segment | file type 0, header 391 to 1 639 octets, **16 bits per pixel** big-endian without compression, 2 750 × 275 at 4 km; `GEOS(140.70)`, CFAC = LFAC = 10 233 137, COFF = LOFF = 1 375 of the whole image in every segment ([LRIT-IMG-18](lrit.md#image-products)) | three real segments | measured |
| HC-FILE-06 | Segment record (type 128, 7 octets) | image segment number (`0x0A` = 10), number of segments (`0x0A` = 10), first line (`0x09AC` = 2 476, counted from 1) | three real segments | measured |
| HC-FILE-07 | Data function (type 3) | `$HALFTONE:=16`, `_NAME`, `_UNIT` (`ALBEDO(%)` or `KELVIN`), then `count:=value` lines from 0 to 1 023 and a last one for 65 535. Counts use 10 bits; the space outside the disk is 0 in the reflective bands and 1 023 in band 11 | three real segments | measured |
| HC-FILE-08 | Other records | 130 (COFF and LOFF per line), 131 (time per line), 132 (`NO_ERROR`): kept as text, not used | three real segments | measured |

## What is reused

| Layer | Component | Verdict |
|---|---|---|
| Carrier to transport stream | `swr-dsp`, `swr-decoder` | **new**, protocol-independent (tasks 371, 372); GOES GRB (task 176) uses the same standard |
| Transport stream, sections, UDP | `swr-decoder` | **new**, protocol-independent (task 370) |
| Fazzt, bzip2 | the plugin | **new** (task 369) |
| LRIT/HRIT header records | `swr_decoder::lrit` | reused (task 373) |
| Navigation of `GEOS(140.70)`, band names, satellite `HIMAWARI-9` | `swr-image` (task 344) | reused as is |
| Rice, Viterbi, Reed-Solomon, CCSDS frames | — | not used by this service |

## Profile: transmitter and imager

The satellite profile (`docs/modules/swr-satellite.md`) describes the satellite that is **received**: its
longitude is what the antenna points at. For this service it is JCSAT-2B at 154° E. The satellite of a
product comes from the file, as for a relayed image (tasks 243, 344), so the images are listed under
HIMAWARI-9. The profile contract already represents both; it does not change.

## Open items

| Id | Item | Effect |
|---|---|---|
| H1 | JMA names a commercial client as mandatory. The Fazzt layer here is written from two open-source receivers and from real datagrams, no code or document of KenCast is used. **Decided by the owner on 2026-12-23: the project ships its own Fazzt reader and keeps the plugin registered.** **It is not the official client** (KenCast Fazzt Professional Client) and is not endorsed by JMA or KenCast, and **real reception was never tested**: the reader, the demodulator and the transport stream have been run only on synthetic signals and on the 2020 reference datagrams (H2, H4, task 375). The plugin, its screens and its user guide must say this | Decided. The notice above is mandatory wherever the plugin is described; it is withdrawn only after task 375 receives a real signal |
| H2 | No IQ recording and no transport stream of the service was found with a usable licence | Demodulator and transport stream tested on synthetic signals only (task 375) |
| H3 | Pilots, frame size and scrambling code (HC-CAR-05, -06, -09) are not official | The receiver reads the first two from each frame header; confirm on a real signal |
| H4 | The reference datagrams are of 2020 (Himawari-8). JMA replaced parts of the ground system on 2025-01-08 and 2025-03-10, "no user-side changes" (S1) | Confirm the Fazzt layout on a present-day reception |
| H5 | The erasure code of HC-FZ-05 is unknown | A file with a lost data part is not repaired |

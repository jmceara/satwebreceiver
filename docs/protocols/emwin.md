# EMWIN products in GOES-R HRIT

How the EMWIN (Emergency Managers Weather Information Network) products carried by the GOES-R
HRIT/EMWIN broadcast are identified in the reconstructed LRIT files of [lrit.md](lrit.md), how they
are named, which kinds exist, and the container they may come in. Task 084. Normative for the EMWIN
handler of [swr-plugin-goes-hrit](../modules/swr-plugin-goes-hrit.md#emwin-processing), whose constants
cite the row ids below; the handling (limits, outputs, counters) is in the module document.

Every row has a source and a status: **confirmed** (official NWS/NOAA document, or the format's own
specification), **implementation only** (Goestools and the recordings of task 077 agree, no official
document found), **open** (not verifiable with the sources and data available). Verification date of
every row: **2026-11-13**.

## Sources

| Id | Issuer, title, revision | Obtained from | Retrieved |
|---|---|---|---|
| E1 | NWS Dissemination Systems Team, *EMWIN GOES-R Filename Convention* (marked draft on E2; PDF of 2016-04-28, 2 pages) | `weather.gov/media/dsb/EMWIN_GOES-R_filename_convention.pdf` (link from E2) | 2026-11-13 |
| E2 | NWS, *EMWIN* web page (General description, Format(s), Documents, Notices) | `weather.gov/emwin/` | 2026-11-13 |
| E3 | NWS, *EMWIN format* web page (broadcast method, filename convention, examples) | `weather.gov/emwin/format` | 2026-11-13 |
| E4 | NWS, *EMWIN Image and Text Data Capture Catalog* v1.3g, 2022-03-29 | `weather.gov/media/emwin/` (link from E2) | 2026-11-13 |
| E5 | PKWARE, *APPNOTE.TXT — .ZIP File Format Specification*, version 6.3.10, 2022-11-01 | `pkware.cachefly.net/webdocs/casestudies/APPNOTE.TXT` | 2026-11-13 |
| E6 | IETF, RFC 1951, *DEFLATE Compressed Data Format Specification* version 1.3, May 1996 | `rfc-editor.org` | 2026-11-13 |
| S3 | NOAA NESDIS OSPO, *HRIT/EMWIN* web page, table "Updated 03/11/2026" ([goes-hrit.md](goes-hrit.md#sources)) | `ospo.noaa.gov/operations/goes/hrit/index.html` | 2026-11-13 |
| S4 | Goestools commit `80ece1a7ab8a93fb5dfa50d47387ae7c4a8f2a73`: `src/goesproc/handler_emwin.cc`, `src/lib/zip.cc` ([goes-hrit.md](goes-hrit.md#sources)) | GitHub | 2026-11-13 |
| R1 | The 30 EMWIN files of `goes19-hrit-lrit-nominal` (task 077; GOES-19, 2026-11-11 23:39:53–23:40:53 UTC) and the products goesproc wrote from them | [tests/data/goes-hrit](../../tests/data/goes-hrit/README.md) | 2026-11-13 |

Not obtained: the NOAA *GOES-R HRIT/EMWIN Interface Specification* (see [goes-hrit.md](goes-hrit.md#sources));
the rows that only it could confirm are "implementation only".

## Carriage in HRIT

| Id | Rule | Source | Status |
|---|---|---|---|
| EMWIN-ID-01 | On GOES-R, each EMWIN product is transmitted as one contiguous file on the HRIT/EMWIN broadcast (GOES-N cut files into 1 024-octet QBT segments; QBT is not part of GOES-R HRIT) | E3; S3 ("sent as individual messages") | confirmed |
| EMWIN-ID-02 | EMWIN uses virtual channels 20 (high priority, text), 21 (graphics: GIF, JPEG) and 22 (low priority, text). Not used to classify files (LRIT-CLS-05) | S3; E2 ("1694.1-MHz / 20,21,22") | confirmed |
| EMWIN-ID-03 | An EMWIN file has the NOAA LRIT header (type 129) with `product_id` 9 (LRIT-CLS-08) | S4 (`handler_emwin.cc`); R1 (30 of 30) | implementation only |
| EMWIN-ID-04 | EMWIN files have `file_type_code` 2 (alphanumeric text). Goestools ignores EMWIN files of any other type; the handler does not require it | S4; R1 (30 of 30) | implementation only |
| EMWIN-ID-05 | The annotation record (type 4) is the product file name of [Naming](#naming) with the extension replaced by `.lrit` (or `.LRIT`) | S4 (`removeSuffix`); R1 (30 of 30, `.lrit`) | implementation only |
| EMWIN-ID-06 | `noaa_specific_compression` (LRIT-129-5) of an EMWIN file: 0 — the data field is the product itself; 10 — the data field is a ZIP archive ([Container](#container)). Other values: not documented | S4; R1 (28 files with 0, 2 with 10, both starting with the ZIP local header signature) | implementation only |
| EMWIN-ID-07 | Priority 1 and 2 products are broadcast twice, about 5 s apart: a receiver sees duplicates with the same name | E3 | confirmed |

## Naming

| Id | Rule | Source | Status |
|---|---|---|---|
| EMWIN-NAME-01 | Structure: `pflag_productidentifier_oflag_originator_yyyyMMddhhmmss[_freeformat].type`, fields separated by `_`; for EMWIN: `(A\|Z)_TTAAiiCCCCYYGGgg[BBB]_C_KWIN_yyyyMMddhhmmss_nnnnnn-p-NNNxxxqq.ext` (WMO Pub 386 convention) | E1; E3 | confirmed |
| EMWIN-NAME-02 | `pflag` `A`: the product identifier is a WMO abbreviated heading T1T2A1A2ii (6 characters), CCCC (4), YYGGgg (6 digits) and BBB (3, only when the bulletin has one), spaces discarded. `Z`: the originating centre's local product identifier (images, for example `Z_QATA00KWBCddhhmm`) | E1; E3; E4 | confirmed |
| EMWIN-NAME-03 | `oflag` `C`: the originator is a CCCC code; the originator is `KWIN` (EMWIN, Washington) | E1 | confirmed |
| EMWIN-NAME-04 | `yyyyMMddhhmmss`: fixed length, the date and time the file was created and assigned the name (the time of transmission, for the handler) | E1; E3 | confirmed |
| EMWIN-NAME-05 | The time zone of `yyyyMMddhhmmss` is not stated; it is read as UTC (the 30 names of R1 are within 70 s of the UTC recording time; Goestools converts it with `mktime`, local time) | R1 | open |
| EMWIN-NAME-06 | `freeformat` for KWIN: `nnnnnn` message sequence number, six digits, 000000–999999 then back to 000000; `p` EMWIN priority, 1 (highest) to 4 (lowest); `NNNxxxqq` eight-character EMWIN file name: NNN product category, xxx originator, qq state (all "nominally"); joined as `nnnnnn-p-NNNxxxqq` | E1; E3 | confirmed |
| EMWIN-NAME-07 | Authorized extensions: `TXT` alphanumeric text, `ZIS` compressed file, `GIF`, `PNG`, `JPG` | E1 | confirmed |

## Product kinds

| Id | Rule | Source | Status |
|---|---|---|---|
| EMWIN-KIND-01 | Text products are WMO bulletins; US products may include AWIPS identifiers with a product category code (NNN) | E2 | confirmed |
| EMWIN-KIND-02 | Image products are broadcast in their native format, identified by the extension: JPG (JPEG), PNG, GIF | E2; E4 (catalogue names end in `.GIF`, `.PNG`, `.JPG`) | confirmed |
| EMWIN-KIND-03 | Products larger than 5 kB are compressed into a ZIP file before broadcast and must be uncompressed to return the product to its original format | E2 | confirmed |
| EMWIN-KIND-04 | Format signatures used to recognize an uncompressed graphic, from the formats' own specifications: GIF `GIF87a`/`GIF89a`, PNG `89 50 4E 47 0D 0A 1A 0A`, JPEG `FF D8 FF` | Format specifications (GIF89a, PNG ISO/IEC 15948, JPEG ITU-T T.81) | confirmed (signatures); their use on EMWIN graphics: open (no graphic in R1) |

## Container

The ZIP archive of an EMWIN file with `noaa_specific_compression` 10 (EMWIN-ID-06). Integers are
little-endian (E5 4.4.1.1).

| Id | Rule | Source | Status |
|---|---|---|---|
| EMWIN-ZIP-01 | End of central directory record: signature `0x06054b50`, 22 octets plus a comment of up to 65 535 octets; fields used: entries in the central directory (offset 10, 2 octets), size of the central directory (12, 4), its offset (16, 4), comment length (20, 2). Multi-disk archives (disk numbers ≠ 0) and ZIP64 (`0xFFFF`/`0xFFFFFFFF` values) are not used by EMWIN and are refused | E5 4.3.16 | confirmed |
| EMWIN-ZIP-02 | Central directory file header: signature `0x02014b50`, 46 octets plus name, extra field and comment; fields used: flags (8, 2), method (10, 2), CRC-32 (16, 4), compressed size (20, 4), uncompressed size (24, 4), name length (28, 2), extra length (30, 2), comment length (32, 2), local header offset (42, 4), name (46) | E5 4.3.12 | confirmed |
| EMWIN-ZIP-03 | Local file header: signature `0x04034b50`, 30 octets plus name (length at 26, 2 octets) and extra field (length at 28, 2); the compressed data follows | E5 4.3.7 | confirmed |
| EMWIN-ZIP-04 | Compression methods: 0 stored, 8 deflated (a raw DEFLATE stream, E6). Any other method is not used by EMWIN and is not expanded | E5 4.4.5; E6 | confirmed |
| EMWIN-ZIP-05 | Flags: bit 0 encrypted (refused); bit 3 the CRC-32 and sizes of the local header are zero and follow the data in a data descriptor — the central directory's values are used; bit 11 the name is UTF-8 | E5 4.4.4 | confirmed |
| EMWIN-ZIP-06 | CRC-32 of the uncompressed data: polynomial `0xEDB88320` (reflected), initial value and final XOR `0xFFFFFFFF` | E5 4.4.7 | confirmed |
| EMWIN-ZIP-07 | Observed EMWIN archives: one entry, deflated, flags `0x0808` (data descriptor, UTF-8 name), no comment; the entry name is the annotation with the extension `.TXT` instead of `.lrit`, and the member is the WMO bulletin byte for byte as goesproc writes it. Goestools refuses archives without exactly one entry and checks no CRC | R1 (2 of 2); S4 | implementation only |

## Divergences and open items

| Id | Item | Effect on the handler |
|---|---|---|
| EMWIN-OPEN-01 | No graphic product in R1 (no virtual channel 21 file in the recording window): the file type, annotation and container of a graphic file are not verified | A graphic is recognized by the entry extension (EMWIN-NAME-07) or the signature (EMWIN-KIND-04); otherwise the product is delivered raw as `unknown` and counted. To verify with the capture of task 200 |
| EMWIN-OPEN-02 | Time zone of the name's time stamp (EMWIN-NAME-05) | Read as UTC, labeled so in the product record |
| EMWIN-OPEN-03 | E1 lists `ZIS` as the compressed extension; E2 says `.zip`; R1 marks archives only through `noaa_specific_compression` 10 and the annotation keeps `.lrit` | The archive is recognized by EMWIN-ID-06 only; an entry named `.ZIS`/`.ZIP` or starting with a ZIP signature is a nested archive: delivered raw as `unknown`, never expanded |
| EMWIN-OPEN-04 | The NOAA HRIT/EMWIN interface specification was not obtained | EMWIN-ID-03 to -06 stay "implementation only" |
| EMWIN-OPEN-05 | Divergence from Goestools: Goestools ignores EMWIN files whose type is not 2, whose name does not parse, or whose archive does not have exactly one entry, and does not check the CRC | The handler delivers them (raw `unknown`, or every entry within the limits), checks the CRC-32 and counts each case: nothing is dropped silently |
| EMWIN-OPEN-06 | E1's example b (`A_FXUS65KABQ121804AAB_C_KWIN_201601121809_008996-2-AFDABQNM.TXT`, repeated in E3) has a 12-digit time stamp, against E1's own fixed 14-digit field | Such a name does not parse: the product is delivered under its annotation name and the file is counted in `unparsed_names` |

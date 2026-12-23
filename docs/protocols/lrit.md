# LRIT/HRIT file format

How the packets of [goes-hrit.md](goes-hrit.md) become files, and what is in a file. Task 076.
Normative for tasks 083, 084, 085 and 169, which cite the row ids below. Source ids, status values
and verification date (**2026-11-12**) are those of
[goes-hrit.md#sources](goes-hrit.md#sources): S1 CGMS LRIT/HRIT Global Specification Issue 2.8,
S2 NOAA GOES LRIT Mission Specific Data (mirror), S3 NOAA OSPO HRIT page, S4 Goestools commit
`80ece1a`. Integers are most-significant octet first (S1 appendix B.1); signed integers are two's
complement (S1 B.2); `character` fields are 7-bit ASCII, one octet each (S1 B.3).

## Files from packets

| Id | Rule | Source | Status |
|---|---|---|---|
| LRIT-FILE-01 | A file is the content of one transport file after its 10-octet transport header: header records followed by one data field ([goes-hrit.md](goes-hrit.md#packets), HRIT-XPORT-03/05) | S1 §4.2.1, §6 | confirmed |
| LRIT-FILE-02 | The first header record is the primary header (type 0); it is the only mandatory record. Up to 256 record types; some may occur several times | S1 §4.2.1 | confirmed |
| LRIT-FILE-03 | Every record starts with `header_type` (1 octet) and `header_length` (2 octets, the length of the whole record including those three octets, 4…65 535) | S1 Figure 4-2 | confirmed |
| LRIT-FILE-04 | Header records are never changed by decryption or decompression (the primary header's data field length is corrected after decompression) | S1 §5.1, §5.6.2 | confirmed |
| LRIT-FILE-05 | The transport header's `tp_sdu_length` is the length of the file in bits before compression; the compression is applied to the packet data | S2 | confirmed |
| LRIT-FILE-06 | To know whether packets are compressed, decode the headers from the first packet(s) first: file type 0, image structure `compression_flag` ≠ 0, then the Rice record | S2 | confirmed |
| LRIT-FILE-07 | When the file has no key header record (type 7), no decryption is applied; GOES-R HRIT products are not encrypted | S1 §5.2 (rule); S3 and S4 (no key handling) | confirmed (rule); the absence of encrypted products on the broadcast is implementation only |

## Header records

| Type | Name | Total length (octets) | Scope | Source | Status |
|---|---|---|---|---|---|
| 0 | Primary header | 16 | all files, mandatory, first | S1 Table 4-1 | confirmed |
| 1 | Image structure | 9 | image files (file type 0), mandatory | S1 Table 4-4 | confirmed |
| 2 | Image navigation | 51 | optional, image files | S1 Table 4-5 | confirmed |
| 3 | Image data function | 3 + up to 65 532 | optional, image files | S1 Table 4-6 | confirmed |
| 4 | Annotation | 3 + up to 64 | optional, all | S1 Table 4-7 | confirmed |
| 5 | Time stamp | 10 | optional, all | S1 Table 4-8 | confirmed |
| 6 | Ancillary text | 3 + up to 65 532 | optional, all | S1 Table 4-9 | confirmed |
| 7 | Key header | 3 + up to 65 532 | encryption control; ignored by the presentation layer | S1 §4.2.2.7 | confirmed |
| 128 | Segment identification | 17 | image segments (GOES) | S4 `lrit.h` | implementation only |
| 129 | NOAA LRIT header | 14 | GOES products (GOES) | S4 `lrit.h` | implementation only |
| 130 | Header structure record | variable | GOES | S4 `lrit.h` | implementation only (open item O8) |
| 131 | Rice compression | 7 | GOES, Rice-compressed images | S2 Figure 6; S4 | confirmed |
| 132 | DCS file name | variable | DCS files | S4 `lrit.h` | implementation only (DCS is out of scope until after M1) |

Types 8…127 are reserved for global use and 128…255 are mission specific (S1 Table 4-3). A parser
keeps unknown records (type, length, bytes) and skips them by `header_length`; it never rejects a
file for an unknown type.

### Field tables

Offsets are from the start of the record. Row id `LRIT-<type>-<n>`.

**Type 0 — primary header** (S1 Table 4-1; confirmed)

| Id | Offset | Size | Field | Meaning |
|---|---|---|---|---|
| LRIT-0-1 | 0 | 1 | `header_type` | 0 |
| LRIT-0-2 | 1 | 2 | `header_length` | 16 |
| LRIT-0-3 | 3 | 1 | `file_type_code` | 0 image, 1 GTS message, 2 alphanumeric text, 3 encryption key message, 4…127 reserved, 128…255 mission specific (S1 Table 4-2) |
| LRIT-0-4 | 4 | 4 | `total_header_length` | octets of all header records including this one; the data field starts at this offset of the file |
| LRIT-0-5 | 8 | 8 | `data_field_length` | bits of the data field |

**Type 1 — image structure** (S1 Table 4-4; confirmed)

| Id | Offset | Size | Field | Meaning |
|---|---|---|---|---|
| LRIT-1-1 | 3 | 1 | `bits_per_pixel` (NB) | 1…255 |
| LRIT-1-2 | 4 | 2 | `columns` (NC) | 1…65 535 |
| LRIT-1-3 | 6 | 2 | `lines` (NL) | 1…65 535 |
| LRIT-1-4 | 8 | 1 | `compression_flag` (CFLG) | 0 none, 1 lossless, 2 lossy (S1 Table 4-4); S2 sets 1 for the Rice-compressed GOES images |

**Type 2 — image navigation** (S1 Table 4-5; confirmed)

| Id | Offset | Size | Field | Meaning |
|---|---|---|---|---|
| LRIT-2-1 | 3 | 32 | `projection_name` | character, e.g. `GEOS(<longitude>)` for the normalized geostationary projection (S1 §4.4.3) |
| LRIT-2-2 | 35 | 4 | `column_scaling_factor` (CFAC) | signed |
| LRIT-2-3 | 39 | 4 | `line_scaling_factor` (LFAC) | signed; negative for south-to-north scans |
| LRIT-2-4 | 43 | 4 | `column_offset` (COFF) | signed |
| LRIT-2-5 | 47 | 4 | `line_offset` (LOFF) | signed |

Scaling (S1 §4.4.4): `c = COFF + nint(x · 2⁻¹⁶ · CFAC)`, `l = LOFF + nint(y · 2⁻¹⁶ · LFAC)`. Goestools
declares these four fields unsigned; the specification says signed and the parser follows the
specification (D6). Their use for the position of a pixel on Earth is [LRIT-IMG-15](#image-products).

**Types 3, 4, 6, 7** — `header_type` (1), `header_length` (2), then the payload: image data function
= a data definition block (S1 §4.3.2: `$HALFTONE`, `$DISCRETE`, `$OVERLAY` statements, `_NAME`,
`_UNIT`, `<count>:=<value>`), annotation = text up to 64 characters, ancillary text = text,
key header = mission specific. Confirmed (S1).

**Type 5 — time stamp** (S1 Table 4-8; confirmed): `header_type` 5, `header_length` 10, then a
7-octet CCSDS time field: the table of S1 gives 7 octets, while appendix B.4 describes a 6-octet
day-segmented code (`days` 2 octets, epoch 1958-01-01; `milliseconds_of_day` 4 octets) whose preamble
octet (`0x40`) is "not transmitted". The record length of 10 and Goestools' `char ccsds[7]` (S4) agree
with a transmitted leading preamble octet. Parse: 1 preamble octet, 2 octets of days, 4 octets of
milliseconds of day, UTC. Status: record length and time fields confirmed; the transmitted preamble
octet is implementation only (open item O9; the document is internally inconsistent).

**Type 128 — segment identification** (S4 `lrit.h`; implementation only)

| Id | Offset | Size | Field |
|---|---|---|---|
| LRIT-128-1 | 3 | 2 | `image_identifier` |
| LRIT-128-2 | 5 | 2 | `segment_number` |
| LRIT-128-3 | 7 | 2 | `segment_start_column` |
| LRIT-128-4 | 9 | 2 | `segment_start_line` |
| LRIT-128-5 | 11 | 2 | `max_segment` |
| LRIT-128-6 | 13 | 2 | `max_column` |
| LRIT-128-7 | 15 | 2 | `max_line` |

**Type 129 — NOAA LRIT header** (S4; implementation only)

| Id | Offset | Size | Field |
|---|---|---|---|
| LRIT-129-1 | 3 | 4 | `agency_signature` (character) |
| LRIT-129-2 | 7 | 2 | `product_id` |
| LRIT-129-3 | 9 | 2 | `product_sub_id` |
| LRIT-129-4 | 11 | 2 | `parameter` |
| LRIT-129-5 | 13 | 1 | `noaa_specific_compression` |

**Type 131 — Rice compression** (S2 Figure 6; confirmed): `header_type` 131, `header_length` 7,
`flags` (2 octets, bitwise or of the values of S2's Table 19), `pixels_per_block` (1 octet),
`scan_lines_per_packet` (1 octet). Defaults when the record is absent (S2): `flags` 49 (0x31),
`pixels_per_block` 16, `scan_lines_per_packet` 1. Observed on every ABI image of the capture of
2026-11-14 (task 200, 190 files): `flags` 177 (0xB1), `pixels_per_block` 32, `scan_lines_per_packet` 1.

## Segmentation

| Id | Rule | Source | Status |
|---|---|---|---|
| LRIT-SEG-01 | A large image is sent as several files ("segments"); each carries the full header set with a type 128 record | S4 `lrit.h`, `goesproc` | implementation only |
| LRIT-SEG-02 | `image_identifier` is shared by the segments of one image; `segment_number` orders them; `max_segment` is the count (bounds the image); `segment_start_line` places the segment in the full image of `max_column` × `max_line` pixels | S4 | implementation only |
| LRIT-SEG-03 | An image is complete when every `segment_number` in 0…`max_segment`−1 (base 0, LRIT-IMG-01) has arrived; incomplete images are closed after a timeout (task 085: 15 minutes of stream time without a segment, [module](../modules/swr-plugin-goes-hrit.md#image-processing)), never silently completed | S4 `goesproc` joins segments by key until complete or flushed | implementation only |
| LRIT-SEG-04 | Within a file, pixels are line by line, left to right, top to bottom, `bits_per_pixel` bits each, MSB first, no gaps; the first pixel is (1,1) | S1 §4.2.3.1 | confirmed |
| LRIT-SEG-05 | Missing lines of a segment (lost packets) can be synthesized only as an explicit option; the data are marked as filled, not as received | S4 `goeslrit`, S5 `fill_missing` | implementation only (project policy: option, off by default) |

## Image products

Task 085. What an image file says about the image it belongs to, as the image handler reads it. Checked on
the 196 image files of the 40-minute capture of 2026-11-14 (task 200: 190 ABI files of GOES-19 and GOES-18,
6 NWS images) and on the image sets made from it; goesproc (S4) is the implementation reference.

| Id | Rule | Source | Status |
|---|---|---|---|
| LRIT-IMG-01 | `segment_number` starts at 0: the segments of an image are 0…`max_segment`−1 (resolves O10); a relayed Himawari image starts at 1 (LRIT-IMG-19) | recording of task 200 (every full disk: 0–15 of 16) | implementation only (observed) |
| LRIT-IMG-02 | Segments of one image do not all have the same number of lines (GOES-18 full disk: 15 × 169 and one of 177); each is placed by its `segment_start_line` (SEG-02), not by its number; they arrive in any order | recording of task 200 | implementation only (observed) |
| LRIT-IMG-03 | The ancillary text (type 6) of an ABI image is a list of `key = value` pairs separated by `;`: `Time of frame start`, `Satellite` (`G19`), `Instrument`, `Channel`, `Imaging Mode`, `Region`, `Resolution`, `Segmented`, then projection parameters; unknown keys are ignored | S4 `handler_goesr.cc`; recording of task 200 | implementation only |
| LRIT-IMG-04 | Region: `Full Disk` is the full disk (`FD`); `Mesoscale` is a mesoscale sector whose number is only in the product field of the file name (`CMIPM1` → `M1`, `CMIPM2` → `M2`). Any other value is kept as it is | S4 | implementation only (FD, M1, M2 observed) |
| LRIT-IMG-05 | Channel: the integer of the `Channel` pair (1–16); when it is not a number, the `C<nn>` of the mode-and-channel field of the file name (`M6C13`); when neither gives one (see LRIT-IMG-11) the image has **no channel** | S4 | implementation only |
| LRIT-IMG-06 | Product: the third `-` field of the annotation (file name) without its region suffix `F`, `M1` or `M2` (`OR_ABI-L2-CMIPF-M6C13_G19_…` → `CMIP`) | S4 | implementation only (only `CMIP` observed) |
| LRIT-IMG-07 | Satellite of ABI imagery: NOAA `product_id` 16–19 are GOES-16 to GOES-19 (CLS-02); the `Satellite` pair agrees. GOES-18 images relayed in the GOES-19 stream carry `product_id` 18 and are images **of GOES-18**: the image index files them under that satellite, not under the one that relayed them (task 243) | S4; recording of task 200 | implementation only; confirmed for 18 and 19 |
| LRIT-IMG-08 | Image time: `Time of frame start`, UTC, `YYYY-MM-DDTHH:MM:SS.sZ`; it equals the start time (`s…`) of the file name. The time stamp record (type 5) is the transmission time, not the image time | S4 (goesproc names images by it); recording of task 200 | implementation only |
| LRIT-IMG-09 | Largest image of the broadcast: 5 424 × 5 424 samples of 8 bits (GOES-19 full disk at 2 km, every channel, channel 2 included); GOES-18 full disk 2 712 × 2 712; mesoscale 2 000 × 2 000 (channel 2) and 500 × 500; NWS images 1 728 × 1 100. Every ABI and NWS image has 8 bits per pixel | recording of task 200 | implementation only (observed) |
| LRIT-IMG-10 | goesproc applies a fixed mapping to every GOES-R image it writes: runs of 255 at both ends of each line become 0 (`Image::fillSides`, the space outside the disk); otherwise the pixels it writes are the transmitted ones. SatWebReceiver keeps the transmitted values; the mapping is enhancement (Phase 10) | S4 `image.cc`; image sets of task 200 (goesproc PNG = transmitted pixels after this mapping, 4 images) | implementation only (verified) |
| LRIT-IMG-11 | The Level 2+ products of virtual channel 25 (`OR_ABI-L2-ACHTF-M6_G19_…`, cloud top temperature; `OR_ABI-L2-TPWF-M6_G19_…`, total precipitable water) are not CMI images: their ancillary text says `Channel = N/A`, their file name has no `C<nn>` (the mode field is `M6`), and their product field is not `CMIP`. `N/A` (any case, also `NA`) is not a channel: the image has none, is not named `CH<nn>` and is not filed by channel. The ancillary text stays verbatim in the record. Before task 242 the value was stored as the channel `N/A` and shown as one | recording of task 210 (text capture, 2026-11-14 22:00:20.8 UTC: `ACHTF` 5 424 × 5 424 with 9 of 16 segments, `TPWF` 1 086 × 1 086) | implementation only (observed) |
| LRIT-IMG-12 | The image data function record (type 3) gives the physical quantity of the pixel values: `$HALFTONE:=8`, `_NAME:=<quantity>`, `_UNIT:=<unit>`, then one `<value>:=<number>` line per level. For the CMI brightness-temperature channels the scale is **inverted**: 255 is the coldest temperature and 0 the warmest (channel 13: 255 = 89.62 K, 0 = 340.35 K; channel 7: 255 = 197.31 K, 0 = 411.04 K; `ACHT`: 255 = 180.00 K, 0 = 339.39 K), so in the stored greyscale clouds are light and warm surfaces (land by day, hot deserts) are dark. SatWebReceiver stores the pixels as transmitted (LRIT-IMG-10) and the data function verbatim in the record (`lrit.data_function`); it never rewrites either. Since task 244 the function is read, not applied to the stored pixels: see LRIT-IMG-13 | S4; real files of tasks 200 and 210 | implementation only (observed) |
| LRIT-IMG-13 | Reading the image data function (task 244): the text is lines `<key>:=<value>`; `$HALFTONE:=<bits>` (1 to 10 accepted; every ABI image has 8) sets the count range `0 … 2^bits − 1`; `_NAME:=` and `_UNIT:=` give the quantity and its unit (at most 128 and 16 characters, no control characters, each once); `<count>:=<value>` gives the physical value of a count (decimal count inside the range, finite value, each count once, any order; the transmitted files list the highest count first). Other `_…` and `$…` keys are ignored; a `$DISCRETE` or `$OVERLAY` block is not a measurement and is refused. At least two levels are needed and the values must be monotonic (equal neighbours allowed, a reversal refused) so that the scale can be inverted; it is read as increasing or decreasing from the table, never assumed. Text over 64 KiB or 4 096 lines is refused. A product whose function is absent or refused has **no physical value** and none is shown. Counts without an entry have no value | S1 §4.3.2 (block syntax); 7 real tables of the capture of 2026-11-14 (256 levels each) | implementation only (observed) |
| LRIT-IMG-14 | Quantities seen in the real functions: channels 07, 08, 09, 13, 14 and 15 are `_NAME:=toa_brightness_temperature`, `_UNIT:=K`, decreasing (count 255 is the coldest); channel 02 is `_NAME:=toa_lambertian_equivalent_albedo_multiplied_by_cosine_solar_zenith_angle`, `_UNIT:=1` (the reflectance factor multiplied by the cosine of the solar zenith angle, unitless), increasing from 0 to 1.2952. Table ends: channel 13 255 = 89.62 K, 0 = 340.3495 K (89.62 K and 340.35 K as Goestools writes them); channel 7 197.31 K to 411.0397 K; channel 8 138.05 K to 310.4294 K; channel 9 137.70 K to 310.4436 K; channel 14 96.19 K to 340.3811 K; channel 15 97.38 K to 340.3881 K. The Level 2+ functions (`ACHT`: 255 = 180.00 K, 0 = 339.39 K) keep the `_NAME` and `_UNIT` the product gives and are reported as quantity "other"; **no recorded Level 2+ function was available to test the parser** (the tests build one from the documented ends, labelled as such) | real files of tasks 200 and 210 | implementation only (observed for CMI; Level 2+ from the documented ends) |
| LRIT-IMG-15 | Native navigation of a GOES-R ABI image (task 245). The navigation record (type 2) gives `geos(<sub-satellite longitude>)`, CFAC, LFAC, COFF and LOFF of the CGMS normalized geostationary projection: column `c = COFF + x · 2⁻¹⁶ · CFAC` with the scan angle `x` in degrees, LFAC positive with lines counted southward (CFAC = LFAC = 20 425 338 is 5.6 × 10⁻⁵ rad per pixel, 2 km at nadir; 10 212 669 is the 4 km GOES-18 relay). COFF and LOFF are counted from the first column and line of **the segment** the headers come from (segment 7 of a full disk: LOFF 338 = 2 711 − its start line 2 373); a mesoscale sector is placed by them (M1 of 2026-11-14 16:52: COFF 250, LOFF 2 139). The ancillary text (LRIT-IMG-03) carries the GOES-R fixed grid of the whole image: `sweep_angle_axis = x`, the GRS80 ellipsoid (6 378 137 m, 6 356 752.31414 m), `perspective_point_height = 35786023` m and the scan angles `x_add_offset`, `x_scale_factor`, `y_add_offset`, `y_scale_factor` (radians, the centre of the first pixel and one pixel, `y` north positive). The integer COFF/LOFF are the fixed grid cut to a whole pixel: the 5 424 full disk has its centre at 2 711.5, the record says 2 711. SatWebReceiver uses the fixed grid when it agrees with the record within one pixel (scale within 0.1 %), the record alone otherwise; the 4 km GOES-18 relay keeps the 2 km `add_offset` (centre at 1 355.75, a quarter of a pixel from the record's 1 356 and the bounds' 1 355.5). Latitude and longitude come from the formulas of the GOES-R PUG for the sweep axis given (GOES-R: `x`; without the ancillary text, `x` only for GOES-16 to GOES-19). An image with no navigation record, another projection, an unknown sweep axis or values out of range is **not georeferenced**; nothing is guessed. On the real full disk of 2026-11-14 17:00:20 UTC the limb of the disk is within 1 pixel of the navigation on 334 lines and five coastline and lake landmarks are within 2 pixels | S1 §4.4.4; GOES-R PUG (fixed grid, navigation formulas and worked example 33.846162° N, 84.690932° W); real files of task 200 | implementation only (verified on real images) |
| LRIT-IMG-16 | Relayed Himawari images: NOAA `product_id` 43. It meant Himawari-8 and was kept for Himawari-9, operational since 2022-12-13; **no header names the satellite number** (JMA removed the name from its files in 2018), so `HIMAWARI-9` is the satellite the product number stands for today and would be wrong if JMA returned to Himawari-8 | S4 `handler_himawari8.cc` and issue 154; SatDump `xrit/identify.cpp`; JMA, *Correction of header information in HimawariCast LRIT files* (6 February 2018) | implementation only (**not verified on a received relay**, task 344) |
| LRIT-IMG-17 | File name of a relayed Himawari image: `IMG_DK01<band>_<YYYYMMDDhhmm>_<nnn>` (`DK01` = full disk): band code, start of the observation in UTC, segment number. The time comes from the name, not from the time stamp record, which S4 found meaningless on the relay. Band codes of JMA and AHI band numbers: `VIS` 3, `IR4` 7, `IR3` 8, `IR1` 13, `IR2` 15, `B04` to `B07`, `B09` to `B12`, `B14`, `B16` the band they name. The relay is reported with `VIS`, `IR1` and `IR3` (`product_sub_id` 1, 3 and 7). SatWebReceiver keeps the code of JMA as the channel (`IR1`, not 13, which is a GOES channel number); another name leaves band, region and time unknown | S4 `handler_himawari8.cc`; JMA, *HimawariCast: dataset* (13 December 2022) | implementation only (**not verified on a received relay**) |
| LRIT-IMG-18 | Navigation of a Himawari full disk: `GEOS(140.70)`, CGMS sweep (`y`), satellite 42 164 km from the centre of the Earth. COFF and LOFF are those of the **whole image in every segment** (LOFF 1 375 in the ten segments of the 4 km files), where a GOES image counts LOFF from the segment (LRIT-IMG-15); S4 met both forms on the relay. SatWebReceiver takes the reading that puts the centre of the disk nearer the centre of the image. The offsets count the first pixel as 1: on the published samples the limb puts the 0-based centre at 1 374.5 (4 km, COFF 1 375) and at 1 099.0 (5 km LRIT, COFF 1 100); half a pixel is subtracted, so the 5 km form would be half a pixel off | S1 §4.4.3.2, §4.4.4; S4 `image.cc`; JMA sample HimawariCast files (HRIT and LRIT, 2017-03-08 02:30 UTC), limb measured by task 344 | implementation only (verified on JMA's files, **not on a received relay**) |
| LRIT-IMG-19 | The segments of a relayed Himawari image are equal horizontal bands numbered **from 1** (a GOES image: from 0, LRIT-IMG-01), ten in the files of JMA. SatWebReceiver places segment `n` at line `(n − 1) × lines`, whatever origin its start line was counted from | SatDump `xrit/goes/segment_decoder.h`; JMA, *HimawariCast: dataset* | implementation only (**not verified on a received relay**) |

## Compression

| Id | Rule | Source | Status |
|---|---|---|---|
| LRIT-CMP-01 | `compression_flag` ≠ 0 in the image structure record means the data field is compressed; only image files (type 0) are compressed | S1 §5.3; S2 | confirmed |
| LRIT-CMP-02 | The GOES mission uses lossless **Rice** compression, not JPEG; it is identified by the type 131 record and applied **per packet**: the application data of each packet (without the 2-octet CRC) decompresses independently and the outputs are concatenated into the file | S2 | confirmed |
| LRIT-CMP-03 | Rice decoding parameters: block size = `pixels_per_block`; pixel width = `bits_per_pixel` of the image structure record; the scan-line length is `columns`; `scan_lines_per_packet` lines per packet; option bits from `flags` | S2 | confirmed (parameters); the mapping of `flags` bits to coding options is [open item O11](#divergences-and-open-items) |
| LRIT-CMP-04 | Goestools decompresses with libaec in the CCSDS 121.0 `szip` interface using the record's flags; SatDump uses 16 pixels per block with MSB/NN/K13/RAW options | S4, S5 | implementation only |
| LRIT-CMP-05 | Non-image files (text, GTS) are not compressed; their data field is the plain message | S1 §4.2.3.2–3 | confirmed |
| LRIT-CMP-06 | Without a Rice record, a Rice-compressed image uses `flags` 49, `pixels_per_block` 16 and `scan_lines_per_packet` 1 | S2 | confirmed |
| LRIT-CMP-07 | The NOAA header's `noaa_specific_compression` names the coding of a compressed image: 1 for Rice (every ABI image of task 200); 5 for the NWS images (product id 6), whose data field is a GIF file (`GIF8…`) with the image structure's compression flag 1 and no Rice record. Only Rice is decompressed; the others are delivered as received | S4 enumeration; recording of task 200 | implementation only (values observed) |
| LRIT-CMP-08 | `szip` convention of the coded packet data: each scan line is one reference sample interval, padded to whole blocks (the padding samples are decoded and dropped); lines follow each other without octet alignment; the last octet of a packet is padded with zero bits | S4 (libaec `SZ_BufftoBuffDecompress`) | implementation only; confirmed bit-exact on 34 goeslrit files of task 200 (columns 500 and 5 424, neither a multiple of 32) |

## Classification, names and times

| Id | Rule | Source | Status |
|---|---|---|---|
| LRIT-CLS-01 | `file_type_code` separates the families: 0 image, 1 GTS message, 2 alphanumeric text | S1 Table 4-2 | confirmed |
| LRIT-CLS-02 | Within a family the NOAA header `product_id` selects the product: 1 = text on GOES-N LRIT (annotation beginning "NWS" = NWS report); 6 = NWS products on the GOES-R stream (image `file_type_code` 0 → NWS image, text `file_type_code` 2 → NWS text); 16…19 = GOES-R ABI imagery of GOES-16…19 (per satellite, task 167); 43 = relayed Himawari full disks (LRIT-IMG-16) | S4 `goesproc` handlers | implementation only (open item O12) |
| LRIT-CLS-03 | `product_sub_id` and `parameter` identify region and channel of ABI imagery; the values are product data and belong to task 167 | S4 | implementation only (open item O12) |
| LRIT-CLS-04 | The annotation record carries the file name of the product (text up to 64 characters, ending in a suffix that tools strip); it is the only name of the file on the downlink | S1 §4.2.2.4; S4 `file.cc` | confirmed (field); naming content implementation only |
| LRIT-CLS-05 | Virtual channel and APID are transport attributes and are **not** a classification: the product is decided from the headers | goes-hrit.md O4; S3 | confirmed |
| LRIT-CLS-06 | Time sources: time stamp record (type 5) when present; otherwise the time embedded in the annotation text (the GOES-R text stream has no type 5 record); times are UTC | S4 `handler_text.cc`; S1 B.4 | implementation only |
| LRIT-CLS-07 | EMWIN products are carried in LRIT files of the EMWIN virtual channels (20–22); their format is in [emwin.md](emwin.md) (task 084) | S3 | confirmed (carriage) |
| LRIT-CLS-08 | GOES-R stream: NOAA `product_id` 9 marks EMWIN files and 8 DCS files; DCS files have `file_type_code` 130 (mission specific). On the recording of task 077 every file follows it: 30 EMWIN text files (file type 2, product 9, virtual channels 20 and 22; two with `noaa_specific_compression` 10, a ZIP archive of one member, [emwin.md](emwin.md) EMWIN-ID-06; corrected by task 084, which counted two) and 14 DCS files (file type 130, product 8, channel 32); no time stamp record (type 5) and no unknown record type | S4 `goesproc` handlers; recordings (task 083) | implementation only |

## Non-image, non-EMWIN products

Task 169. Every kind of file the broadcast carries that is neither an image (task 085) nor EMWIN
([emwin.md](emwin.md), task 084). The rows add **no new identifier**: they apply CLS-01, CLS-02,
CLS-05, CLS-06 and CLS-08 to the handlers of task 169 and state the content format and encoding of each
kind. They were reviewed on **2026-11-13** against the sources already recorded in
[goes-hrit.md#sources](goes-hrit.md#sources); no new source was consulted, and none of them could be
checked against a recording, because the reference recording of task 077 (30 EMWIN files, 14 DCS files)
carries no GTS, text or administrative file. Task 210 (2026-11-15) checked rows PRD-01 to -05 against the two captures of 2026-11-14
(40 and 39 minutes): one real administrative message and the EMWIN bulletins; no GTS or GOES-N text file.

| Id | Kind | Identifying header fields | Content format | Text encoding | Source | Status |
|---|---|---|---|---|---|---|
| LRIT-PRD-01 | Alphanumeric text (not EMWIN) | `file_type_code` 2 | The data field is the message, plain, not compressed (CMP-05); line ends are as sent | **UTF-8** (7-bit ASCII is its subset): a valid multi-octet sequence is decoded; an octet that does not form one is not decoded: it is replaced visibly and counted | S1 §4.2.3.3 (plain message); encoding: observed (task 210) | **confirmed on a real file** (task 210, 2026-11-15): the administrative message of 2026-11-14 22:32 UTC (1 817 octets) is UTF-8 — its 21 octets of 0x80 or more are 7 en dashes (U+2013, `E2 80 93`); line ends CR LF, no other control octet, no framing. Corrected from 7-bit ASCII (task 169), which replaced those octets; the rendition now decodes UTF-8. Observed 2026-11-14 on the 606 uncompressed EMWIN bulletins of the long capture (NWS text in WMO heading form, `product_id` 9, so outside this row): no octet of 0x80 or more; line ends are CR CR LF; the only control octet besides CR, LF and TAB is 0x1E, in 82 files (for example `SXMS50 KWAL`); no SOH or ETX framing; 241 more EMWIN text files are ZIP (`noaa_specific_compression` 10) |
| LRIT-PRD-02 | GTS message | `file_type_code` 1 | The data field is the message as transmitted, with any framing octets (not compressed, CMP-05); the framing is not interpreted | as PRD-01 | S1 §4.2.3.2 | content confirmed; framing not documented here, never interpreted. No file of type 1 in either capture of 2026-11-14 (40 min and 39 min, task 210): implementation only |
| LRIT-PRD-03 | NWS text product | `file_type_code` 2 and NOAA `product_id` 9 (EMWIN bulletins, confirmed task 210; the stage gives them to the EMWIN handler); or `product_id` 6 (GOES-R stream, implementation only); or `product_id` 1 (GOES-N) with an annotation that starts with `NWS` | text, as PRD-01 | as PRD-01 | S4 `goesproc` text handlers (CLS-02) | **contradicted for `file_type_code` 2 and `product_id` 6**: in the long capture of 2026-11-14 `product_id` 6 appears only on 6 NWS images (`file_type_code` 0, PRD-08); the NWS text on the GOES-19 stream (847 bulletins) is EMWIN (`file_type_code` 2, `product_id` 9), owned by task 084. The `product_id` 9 rule is confirmed on those 847 bulletins; the `product_id` 1 rule (GOES-N) has no file to check; open item O12 stays; the second capture (task 210) shows `product_id` 1 on GOES-R too, for the administrative message (annotation not beginning with `NWS`, so PRD-04); no `NWS` annotation was seen |
| LRIT-PRD-04 | Administrative message | `file_type_code` 2 that is neither EMWIN (`product_id` 9) nor PRD-03 | text, as PRD-01 | as PRD-01 | S4 `goesproc` handler `other`; observed (task 210) | **confirmed on a real file** (task 210, 2026-11-15): `GOES_EAST_Admin_message_updated_2025.04.07.lrit`, virtual channel 0, APID 0, one packet; `file_type_code` 2, NOAA `product_id` 1, `product_sub_id` 0, `parameter` 0, NOAA compression 0, no time stamp record; header 80 octets (primary, annotation, NOAA). It lists the virtual channels of the broadcast. One such file in 39 minutes of broadcast (the table of [goes-hrit.md](goes-hrit.md#virtual-channels-of-the-goes-r-hrit-broadcast) gives virtual channel 0 a 60-minute repeat). goesproc's `other` handler accepts the file but writes nothing: it takes the time from an annotation of the form `<prefix>_<yyddd>_<HHMMSS>.lrit` (CLS-06), which this annotation is not (a limitation of Goestools, [D-12](goes-hrit-compatibility.md#differences-found)) |
| LRIT-PRD-05 | Transmission time of a message | time stamp record (type 5) when present; the GOES-R text stream has none (CLS-06) | days since 1958-01-01 and milliseconds of the day, UTC (B.4, O9) | — | S1 B.4 | record layout confirmed; the leading octet is open item O9. The time embedded in the annotation text (CLS-06) has no documented format here and is **not decoded**. Observed: none of the 912 EMWIN files has a time stamp record (type 5); the time is only in the file name (EMWIN-NAME-05). Neither has the administrative message of task 210, whose annotation holds a date (`2025.04.07`, the date of the text, not of the transmission) in a form that CLS-06's rule does not parse. O9 stays open |
| LRIT-PRD-06 | DCS file | `file_type_code` 130 or NOAA `product_id` 8; header record 132 (DCS file name) | not documented in the sources obtained (S4 does not decode it; CLS-08) | — | S4 | **Not Implemented**: delivered raw as `unhandled-dcs` with its header metadata |
| LRIT-PRD-07 | Any other file type | `file_type_code` 3 (encryption key message), 4…127 (reserved), any other mission-specific value | not documented | — | S1 Table 4-2 | **Not Implemented**: delivered raw as `unhandled-other` with its header metadata |
| LRIT-PRD-08 | NWS image (chart) | `file_type_code` 0 and NOAA `product_id` 6 | an image file: the image family of CLS-01 and SEG-04 | — | S4 `goesproc` (CLS-02) | not text: classified `image`, owned by task 085 (the goestools inventory listed it under task 169 before the classification was fixed by task 083) |

Handlers deliver the data field as the product's original bytes and never decode a kind whose content
format is not in this table.

## Divergences and open items

| Id | Item | Official text | Implementation | Adopted value | Blocks |
|---|---|---|---|---|---|
| D6 | Navigation scaling fields sign | signed (S1) | unsigned in S4 | signed | 083, 085 |
| O8 | Header type 130 (header structure record) layout | not obtained | skipped by S4 | keep as unknown record | 083 |
| O9 | Time-stamp record: leading octet before the 6 octets of time | S1 Table 4-8 gives 7 octets and `header_length` 10; appendix B.4 describes 6 octets with the preamble not transmitted | S4 reads 7 octets | parse the leading octet as a preamble and read days/ms after it; verify on a recording | 083 |
| O10 | First `segment_number` value (0 or 1) | not obtained | S4 | **resolved by task 085**: 0, observed on every segmented image of the capture of task 200 (LRIT-IMG-01) | — |
| O11 | Meaning of the `flags` bits of the Rice record (S2 Table 19 was not legible in the copy obtained) | S2 Table 19 | libaec `szip` flags in S4: 1 allow K13, 2 chip, 4 entropy coding, 8 LSB, 16 MSB, 32 nearest-neighbour preprocessing, 128 raw; libaec applies only 16 (MSB) and 32 (preprocessing); defaults 49 | the libaec mapping (task 202): 32 → unit-delay preprocessing, 16 → most significant octet first, the other bits ignored; bit-exact with Goestools on the 34 reference files of task 200 (flags 177). The official table is still not recovered | 202 |
| O12 | Complete list of `product_id`, `product_sub_id` and `parameter` values | NOAA GOES-R product documentation not obtained | partial in S4 | per-satellite profile data (task 167); the parser reports unknown values, it does not drop the file | 167, 085, 169 |

Open items O1–O7 (physical layer, coding, virtual channels) are in
[goes-hrit.md](goes-hrit.md#divergences-and-open-items).

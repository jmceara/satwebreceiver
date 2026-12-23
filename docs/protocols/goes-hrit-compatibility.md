# GOES-R HRIT compatibility with Goestools

Result of task 086: what the GOES HRIT plugin produces compared with `goesrecv`, `goeslrit` and
`goesproc` on the same reference data, the compatibility matrix of every feature of the
[parity list](goestools-analysis.md#feature-parity-list), the classification of every difference
found, and the virtual channel inventory. Goal and validation classes:
[../requirements/goes-hrit.md](../requirements/goes-hrit.md). Reference data and how the Goestools
outputs were produced: [../../tests/data/goes-hrit/README.md](../../tests/data/goes-hrit/README.md).
Implementation and per-stage measurements: [../modules/swr-plugin-goes-hrit.md](../modules/swr-plugin-goes-hrit.md).

Reference: Goestools `80ece1a7ab8a93fb5dfa50d47387ae7c4a8f2a73` (BSD-2-Clause), built outside the
repository on Linux x86_64 (WSL2; Ubuntu 24.04 / gcc 13.3 for the sets of task 077, Ubuntu 26.04 /
gcc 15.2 for those of tasks 200 and 210), run with the configurations kept in
`tests/data/goes-hrit/tools/`. Goestools is never a dependency and never runs in CI: CI compares
with the stored outputs only. "Equivalent" is declared per class and only for comparisons executed.

## Results per validation class

Executed 2026-11-15 on Windows x86_64 (Intel Core i7-7700), release build, except the comparisons whose input is absent from that computer (soft bits, degraded and noise recordings), whose results are those recorded by tasks 078–080 on 2026-11-13 ([Regression suite](#regression-suite)).

| Class | Data (set) | Comparison | Result |
|---|---|---|---|
| IQ files | `goes19-hrit-iq-nominal` (60 s, real) | soft symbols with goesrecv's (tolerance written in task 078 before the run); frames, VCDUs and files with goesrecv/goeslrit | **Equivalent or better.** Hard decisions agree median 99.13 % (tolerance ≥ 98.5 %); 3 394 of 3 394 frames valid (goesrecv 3 371); every goesrecv VCDU bit-exact and in order; the 44 goeslrit files byte for byte, plus one complete DCS file from frames goesrecv lost (D-01, D-02) |
| IQ files | `goes19-hrit-iq-nominal-awgn25` (marginal, derived) | as above, against goesrecv on the nominal recording | **Better.** 1 131 frames valid (goesrecv 914 of 1 124); agreement median 96.63 % (tolerance ≥ 96 %) |
| IQ files, error case | `goes19-hrit-iq-degraded`, `goes19-hrit-iq-noise` | no frame in either program | **Equivalent.** Carrier `LockLost`, no frame, no product, no panic |
| Known packets | `goes19-hrit-vcdu-nominal` (in Git) | VCDU streams per virtual channel with `goespackets`; files with goeslrit | **Equivalent.** Channels 20 and 22 byte for byte; the 44 files byte for byte, goeslrit's names (D-05) |
| Known packets | `goes19-hrit-vcdu-long` (40 min, 135 782 VCDUs, real) | files with goeslrit | **Equivalent.** goeslrit's 1 721 files (196 images, 912 EMWIN, 613 DCS); one more file, cut by the end of the capture, discarded and counted (goeslrit wrote none for it) |
| LRIT/HRIT files | the 34 Rice-compressed image files of the three image sets | decompressed files with goeslrit's, by SHA-256 | **Equivalent** (bit-exact, task 202) |
| Reconstructed images | `goes19-hrit-image-mesoscale` (in Git), `goes19-hrit-image-fulldisk`, `goes18-hrit-image-fulldisk` | pixels with goesproc's PNG without map overlay | **Equivalent** after goesproc's fixed edge mapping, which this project does not apply (D-06): transmitted pixels identical by SHA-256 of the matrix |
| Reconstructed images | `goes19-hrit-vcdu-long` with the image handler | images from the VCDUs and from goeslrit's files | **Equivalent** for the four images of the sets; 30 images in all (28 complete, 2 incomplete, D-07) |
| EMWIN products | `goes19-hrit-lrit-nominal` (in Git, 30 files) | products with goesproc's `emwin` handler | **Equivalent.** 30 of 30 by name and byte for byte |
| EMWIN products | `goes19-hrit-emwin-long` (912 files) | products with goesproc's, by name and SHA-256 (`expected/emwin-products.sha256`, added by this task) | **Equivalent.** 912 of 912 (847 TXT, 47 GIF, 14 JPG, 4 PNG; 306 from ZIP archives), none extra |
| Message and text products | `goes19-hrit-text-admin` (task 210): the administrative message of 2026-11-14, its 3 VCDUs (in Git) | LRIT file with goeslrit's; original bytes with goesproc's `other` text output | **Equivalent or better** (D-12): the file byte for byte; the original bytes equal goesproc's text, which goesproc writes only from a copy whose annotation it can parse; the rendition is UTF-8, nothing replaced. GTS and GOES-N NWS text: **Not executed**, no real file in either capture (synthetic files only, task 169); the NWS bulletins of the broadcast are EMWIN, above |
| Error cases | `goes19-hrit-vcdu-corrupted` (40 bits flipped in 12 VCDUs), `goes19-hrit-vcdu-dropped` (12 VCDUs removed) | files with goeslrit | **Equivalent.** 34 and 35 files, all goeslrit's by SHA-256; no corrupt file delivered as complete |
| Error cases | fuzz targets of tasks 079–085 and 169 under libFuzzer | no crash, no leak, bounded memory | See [Fuzzing](#fuzzing) |
| Incomplete transmissions | `goes19-hrit-vcdu-truncated` (first 1 700 VCDUs) | files with goeslrit | **Equivalent.** 31 files, all goeslrit's |
| Incomplete transmissions | `goes19-hrit-image-incomplete` (14 of 16 segments) | image | **Different by design** (D-07): goesproc writes no image; this project delivers it `incomplete`, missing segments 5 and 6 (678 lines) as fill, the other lines identical to the transmitted ones |

### Fuzzing

Procedure of [testing.md](../development/testing.md#rust-test-conventions) (libFuzzer with
AddressSanitizer, Windows x86_64, nightly toolchain), 300 s per target from an empty corpus,
2026-11-15:

| Target (task) | Executions | Result |
|---|---|---|
| `frame_sync` (079) | 2 263 595 | Clean after the fix of D-11; the first run stopped on `frames <= max_frames` (D-11), no crash file written |
| `error_correction` (080) | 7 761 | Clean (each input runs the Viterbi and Reed-Solomon decoders over whole frames) |
| `frame_decoding` (081) | 5 084 204 | Clean |
| `packet_extraction` (082) | 2 221 202 | Clean |
| `lrit_file` (083) | 3 995 782 | Clean |
| `emwin` (084) | 509 150 | Clean |
| `image` (085) | 126 241 | Clean |
| `text` (169) | 290 652 | Clean |

Peak resident memory 331–662 MB per target (AddressSanitizer included). `rice` (202) was run by task 202
(778 661 executions, clean) and not repeated.

## Compatibility matrix

Every feature of the [parity list](goestools-analysis.md#feature-parity-list). Status:
**Equivalent** (compared, same result), **Equivalent or better**, **Different by design** (reason),
**Deferred** (owning task), **Not implemented**, **Not applicable**.

| Feature (program) | Status | Evidence or reason |
|---|---|---|
| HRIT demodulation, BPSK 927 kbaud (`goesrecv`) | Equivalent or better | IQ class above |
| LRIT downlink (`goesrecv` mode `lrit`) | Not applicable | GOES-R transmits HRIT |
| Airspy R2/Mini source with gain and Bias-T (`goesrecv`) | Implemented, not compared | Hardware feature (tasks 041, 042, 044, 056); real-hardware runs on Windows x86_64 without antenna ([airspy.md](../hardware/airspy.md#real-hardware-tests)); live reception not run (below) |
| RTL-SDR source (`goesrecv`) | Implemented, not compared | Task 040, Windows x86_64 ([rtl-sdr.md](../hardware/rtl-sdr.md#real-hardware-tests)) |
| Network sample input (nanomsg) (`goesrecv`) | Different by design | IQ playback (065); remote operation (M4) |
| AGC, Costas, RRC, timing recovery (`goesrecv`) | Equivalent or better | Same blocks; roll-off 0.3 instead of 0.5 (D-04) |
| Integer decimation option (`goesrecv`) | Different by design | Rate planner (063) |
| Frame sync with phase ambiguity, Viterbi, NRZ-M, de-randomization, RS (`goesrecv`) | Equivalent or better | Every goesrecv VCDU bit-exact; more frames decoded (D-01, D-03) |
| Demodulator statistics: gain, frequency, omega (`goesrecv`) | Different by design | Signal level, carrier offset and channel error rate estimates (078, 168); the signal quality indicators are task 055 |
| Decoder statistics: skipped symbols, Viterbi and RS corrections, ok (`goesrecv`) | Equivalent | Sync counters (079), correction statistics (080), dashboard measurements (168) |
| statsd export (`goesrecv`) | Deferred | No external metrics system in scope; the API exposes the metrics |
| Sample and soft-bit debug publishers (`goesrecv`) | Different by design | Taps (048) and IQ recording (064) |
| `benchmark` and `packetdump` tools | Different by design | Benches per DSP block; packet tests (081) |
| VCID demultiplexing (`goeslrit`, `goespackets`) | Equivalent | Per-channel streams byte for byte |
| VCID filter (`goespackets --vcid`) | Different by design | Every virtual channel is kept ([requirements](../requirements/goes-hrit.md#every-channel-of-the-broadcast)); inventory below |
| Transport/session PDU assembly with CRC (`goeslrit`) | Equivalent | LRIT/HRIT file class |
| Rice decompression (`goeslrit`) | Equivalent | Bit-exact on 34 image files |
| Recovery of incomplete line-by-line images (`goeslrit`) | Different by design | Off by default (`fill_missing`); with it off the dropped and truncated sets give goeslrit's files |
| Product selection: images, messages, text, DCS, EMWIN (`goeslrit`) | Different by design | Everything is stored; `plugins.goesHritStoreLritFiles` keeps or drops the original LRIT files beside the decoded products |
| Raw `.lrit` file output (`goeslrit`) | Equivalent | Same bytes; names without goeslrit's `_<segment>` suffix (D-05) |
| Dry run (`goeslrit`) | Not applicable | Configuration validation (028) |
| Record/forward VCDUs (`goespackets`) | Deferred | IQ recording (064) is the replay format; VCDU recording reconsidered when a task needs it |
| EMWIN from the QBT stream (`goesemwin`) | Not applicable | GOES-N broadcast |
| GOES-R image products: segments, regions, channels (`goesproc`) | Equivalent | Image class; incomplete images delivered (D-07) |
| Image data function, LUT, gradients (`goesproc`) | Deferred | The image data function is stored verbatim; applying it: M6 (tasks 096–105) |
| False color composite (`goesproc`) | Deferred | M6 (tasks 096–105) |
| Crop and remap (`goesproc`) | Deferred | M6 |
| Map overlays (`goesproc`) | Deferred | M6 |
| PNG/JPEG output, JSON side file (`goesproc`) | Different by design | Lossless PNG at the transmitted bit depth and the product record (D-06, D-09) |
| NWS text with AWIPS names (`goesproc`) | Equivalent for the broadcast's NWS text | The NWS text of GOES-R HRIT is EMWIN (912 of 912 products equal); the GOES-N text rule (`product_id` 1 with `NWS`) has no real file |
| Administrative messages (`goesproc` `other`) | Equivalent or better | One real message (task 210): same bytes; goesproc skips it as transmitted (D-12) |
| EMWIN products (`goesproc`) | Equivalent | 30 and 912 products byte for byte (D-08 for malformed files) |
| GOES-18 imagery relayed in the GOES-19 stream (`goesproc` handler `goes18`) | Equivalent | Pixels equal goesproc's on the one full disk of the capture (image class); stored and listed under GOES-18 (D-15) |
| Himawari-9 relayed imagery (`goesproc`) | Implemented, **not verified on a received relay** (task 344) | Identified by `product_id` 43, named, assembled and navigated by the rules of goestools, SatDump and JMA ([LRIT-IMG-16 to -19](lrit.md#image-products)); synthetic files only. GOES-19 does not relay it: a station of GOES-18 is needed |
| GOES-N relayed imagery (`goesproc`) | Not Implemented | No longer on the air; a file of this kind would be stored as `image-other` with no satellite, checked with a synthetic file only |
| DCS (Goestools TODO upstream; the fork by Carl Reinemann parses; SatDump parses) | Implemented (task 377), **verified on 312 real files** of the owner's reception | Decoded message by message into the search database, and still delivered raw as `unhandled-dcs` ([goes-dcs.md](goes-dcs.md)) |
| Naming templates (`goesproc`) | Not implemented | goesproc's default names in the fixed layout of `swr-storage`; templates: Storage Manager (087) if needed |
| `--force` overwrite (`goesproc`) | Different by design | Storage policy (087) |
| `lrit` mode: process a directory of LRIT files (`goesproc`) | Not implemented | No task holds it; the tests feed LRIT files to the handlers directly |

## Differences found

| Id | Difference | Classification | Evidence |
|---|---|---|---|
| D-01 | This chain decodes frames goesrecv loses (23 at the start of the nominal recording; 217 more on the marginal one) | Limitation of Goestools (loop acquisition) — result better here | IQ class |
| D-02 | One more complete file (`pH-26315233952-A.lrit`, DCS) from the nominal recording | Consequence of D-01 | IQ class |
| D-03 | Reed-Solomon corrects far fewer octets here on the frames both decode (475 against 22 794) | Implementation difference: goesrecv's Viterbi output carries more residual errors; the VCDUs are identical | Task 080 |
| D-04 | Matched filter roll-off 0.3 (official) instead of goesrecv's 0.5 | Intentional (divergence D1 of [goes-hrit.md](goes-hrit.md#divergences-and-open-items)): lower channel error rate measured | Task 080 |
| D-05 | goeslrit appends `_<segment>` to the name of a segmented image file; the file stage keeps the annotation | Intentional: the image handler identifies segments from the headers; content identical | Task 083 |
| D-06 | goesproc maps runs of 255 at the image edges to 0 (fixed mapping) and can apply LUTs; this project stores the transmitted pixels | Intentional; enhancement is M6. Pixel equality is checked after applying goesproc's mapping on this side | Task 085 |
| D-07 | goesproc writes no image when a segment is missing; this project delivers the image `incomplete` with fill and the missing lines listed. Since task 256 the option `images.discardIncomplete` (default off, so the behaviour above is unchanged) discards such an image, or keeps it only when at least `images.minimumCompletePercent` of its segments arrived; with it on this project behaves like goesproc for the images below the floor | Intentional (recovery of incomplete files, [requirements](../requirements/goes-hrit.md#features-progressive-implementation-individually-documented)); the option is [documented here](../modules/swr-plugin-goes-hrit.md#discarding-incomplete-images-task-256) | Image classes |
| D-08 | Goestools ignores EMWIN files whose type is not 2, whose name does not parse or whose archive has not exactly one entry, and does not check the CRC-32; this project delivers and counts each case | Intentional (EMWIN-OPEN-05, [emwin.md](emwin.md)) | Task 084 |
| D-09 | No JPEG and no JSON side file | Intentional: lossless output and the product record | Task 085 |
| D-10 | The record of an NWS image delivered as GIF had no transport identifiers (`source.channel`, `source.apid`), unlike every other product record | **Defect in this project, fixed by this task** (regression assertion in `tests/image.rs`, `an_nws_gif_image_is_delivered_as_received`) | Found by the inventory test |
| D-11 | The frame synchronizer's bound on the frames one push delivers (`FrameSync::max_frames`, which sizes the output of `goes-hrit.frame_sync`) assumed frames `frame_symbols` apart; a marker found early in the slip window brings them as close as `frame_symbols - slip_window`, so a hostile stream could exceed it | **Defect in this project, fixed by this task**: the bound divides by `frame_symbols - slip_window` (regression test `frames_brought_closer_by_slips_stay_within_max_frames` in `crates/swr-decoder/tests/sync.rs`; 142 frames against a bound of 106 before the fix). With the GOES defaults the bound grows by at most one frame | Found by the `frame_sync` fuzz target |

| D-12 | goesproc's `other` text handler skips the GOES-R administrative message: it takes the time from an annotation `<prefix>_<yyddd>_<HHMMSS>.lrit`, which `GOES_EAST_Admin_message_updated_2025.04.07.lrit` is not, and writes nothing without a time; this project delivers it (`text-admin`, original bytes and a UTF-8 rendition) | Limitation of Goestools — result better here. On a copy with a parseable annotation goesproc writes the data field, equal to this project's original bytes | Task 210 |
| D-13 | The Level 2+ products of virtual channel 25 (`ACHTF` cloud top temperature, `TPWF`) carry `Channel = N/A`; this project stored `N/A` as their channel and the interface showed it as one | **Defect in this project, fixed by task 242**: such a product has no channel (record without `image.channel`; the index reads an old `N/A` as none, a re-indexing corrects stored products); regression tests `a_level_2_product_has_no_channel_and_keeps_its_product_code` (`tests/image.rs`) and `a_not_applicable_channel_is_no_channel` (`swr-image`). Reproduced on `goes19-hrit-text-admin` (the 5 424 × 5 424 `ACHTF` of 2026-11-14 22:00:20.8 UTC, 9 of 16 segments) |
| D-14 | The grey full disk of a CMI channel looks dark on land and lighter at sea (and clouds white) | **Not a difference**: the data function of the brightness-temperature channels is inverted (255 coldest, 0 warmest, [LRIT-IMG-12](lrit.md#image-products)) and goesproc writes the same transmitted values; the pixels of this project equal goesproc's on the reference images (D-06). No goesproc output of an `ACHT` file exists in the reference data: the same code path stores it, not compared | Task 242 |
| D-15 | The GOES-18 full disk relayed in the GOES-19 stream (virtual channel 17, `product_id` 18) was decoded and stored correctly (`image.satellite` `GOES-18`, name `GOES18_FD_CH13_20261114T165021Z.png`, pixels equal goesproc's) but **listed under GOES-19**: the image index took the satellite of the reception before the satellite of the image, so the gallery never offered GOES-18. goesproc's `goes18` handler keys on the satellite of the file | **Defect in this project, fixed by task 243** in the extraction of the index (no schema change; a re-indexing corrects stored products); the API adds `relayedVia`. Regression tests: `a_relayed_image_is_listed_under_its_own_satellite_and_says_who_relayed_it` (`swr-image`), `a_relayed_image_is_listed_under_its_own_satellite_and_says_it_was_relayed` (`swr-api`) and, on the real capture, `ext_relayed_images_of_the_long_capture_are_listed_under_their_own_satellite` (`crates/app/tests/goes_hrit_inventory.rs`: before the fix the facet of the 1 751 indexed products was `goes-19` alone, after it `goes-19` 1 750 and `goes-18` 1). Himawari-9 (virtual channel 60): absent from every recording, **Not Implemented**; the stored form of an unnamed image origin is checked with a synthetic file |

No difference remains undetermined.

## Virtual channel inventory

`crates/app/tests/goes_hrit_inventory.rs`: the VCDUs through the plugin's frame, packet and file
stages (every handler of the composition root), the product sink and the product store; every
virtual channel present must end as at least one stored product with a type (`type` and
`source.channel` of the stored record). The original LRIT files a handler forwards beside its
product are not counted. In CI: `goes19-hrit-vcdu-nominal` (channels 20, 22, 32) and a synthetic
stream on channel 45, which no table lists, carrying a file of unknown type: stored as received
(`unhandled-other`, the file byte for byte). External: the 40-minute capture of task 200.

The inventory runs with every kind stored (`storage.keepOnlyImages` off). With the default, images only (task 255),
channels 0, 20, 21, 22 and 32 are not reassembled and only the `image-*` rows are stored
(`crates/app/tests/goes_hrit_images_only.rs`; [the drop](../modules/swr-plugin-goes-hrit.md#images-only-reception)).

Task 210 added the 10 minutes of VCDUs kept by the text capture (`goes19-hrit-text-admin`, external; channels 0, 1,
14, 15, 20, 21, 22, 25, 32, every one stored): the rows of channels 0 and 25 come from it.

| Virtual channel (table of [goes-hrit.md](goes-hrit.md#virtual-channels-of-the-goes-r-hrit-broadcast)) | VCDUs in the 40-minute capture | Stored products | Status |
|---|---|---|---|
| 0 Administrative text | 0 (3 in the text capture) | `text-admin` 1, `text-rendition` 1 (text capture) | decoded |
| 1 Mesoscale | 10 610 | `image-abi` 12 | decoded |
| 2 CMI band 2 | 29 936 | `image-abi` 2 | decoded |
| 7 CMI band 7 | 9 269 | `image-abi` 1 | decoded |
| 8 CMI band 8 | 10 415 | `image-abi` 2 | decoded |
| 9 CMI band 9 | 11 670 | `image-abi` 2 | decoded |
| 13 CMI band 13 | 9 200 | `image-abi` 1 | decoded |
| 14 CMI band 14 | 13 493 | `image-abi` 2 | decoded |
| 15 CMI band 15 | 8 956 | `image-abi` 1 | decoded |
| 16 GOES-19 band 13, 4 km | 0 | — | absent from the reference data: only GOES-18 transmits it |
| 17 GOES-18 band 13, 4 km | 2 921 | `image-abi` 1 (`product_id` 18, full disk, channel 13, 16:50:21.3 UTC, complete; indexed under `goes-18`, task 243) | decoded |
| 20 EMWIN high priority | 941 | `emwin-text` 482 | decoded |
| 21 EMWIN graphics | 10 767 | `emwin-graphic` 65 | decoded |
| 22 EMWIN low priority | 1 608 | `emwin-text` 365 | decoded |
| 24 NHC maritime graphics | 647 | `image-nws` 6 | decoded (GIF delivered as received) |
| 25 Level 2+ products | 0 (9 929 in the text capture) | `image-abi` 2 (text capture: `ACHTF` cloud top temperature 5 424 × 5 424, `TPWF` 1 086 × 1 086; no channel, [LRIT-IMG-11](lrit.md#image-products)) | decoded |
| 32 DCS data | 5 919 | `unhandled-dcs` 613 | stored as received; decoded into the search database since task 377 |
| 60 Himawari-9 relay | 0 | — | absent from the reference data: only GOES-18 transmits it; implemented, not verified (task 344) |
| 45 (synthetic, no table lists it) | 4 | `unhandled-other` 1 | stored as received |

**Live reception of 2026-12-23 (task 344).** Every data VCDU of the GOES-19 broadcast from 14:55 to 18:01 UTC (596 848
VCDUs, two counter gaps, one on channel 1 and one on channel 2), taken after the error correction of the station on the
Raspberry Pi 4. Its purpose is the relays: what is on the air, not how it is stored.

| Virtual channel | VCDUs | What it carried |
|---|---|---|
| 0 | 9 | the administrative message dated 2025-04-07, three times, one per hour |
| 1, 2, 7, 8, 9, 13, 14, 15 | 434 043 | GOES-19 CMI (`product_id` 19) |
| **16** | **0** | nothing: GOES-18 transmits it |
| **17** | 8 780 | **GOES-18**, three full disks, one per hour (scans of 14:40, 15:40 and 16:50 UTC), received whole |
| 20, 21, 22 | 69 015 | EMWIN |
| 24 | 2 732 | NHC graphics (`product_id` 6) |
| 25 | 55 116 | GOES-19 Level 2+: `ACHAF`, `ACHTF`, `DSIF`, `LSTF`, `SSTF`; no relay |
| 30 | 0 | nothing |
| 32 | 27 153 | DCS |
| **60** | **0** | nothing in three nominal repeats: GOES-18 transmits it |

No other channel appeared, so **the GOES-18 full disk is the only relayed satellite of the GOES-19 broadcast**. Its files:
`OR_ABI-L2-CMIPF-M6C13_G18_…`, 2 712 × 2 712 samples of 8 bits in 16 segments numbered from 0 (15 of 169 lines and one of
177), APID 552, Rice, header records 0, 130, 1, 2, 3, 4, 5, 6, 128, 129 and 131, `product_id` 18 and `product_sub_id` 13 (the
band), projection `geos(-137.0)` with CFAC 10 212 669 and LOFF counted from the segment. Nothing in it differs from the
GOES-19 images: it is decoded, navigated and listed under `goes-18` (eight images were in the index of the station).

## Regression suite

In every CI run (`cargo test --workspace`), against stored Goestools outputs kept in Git: known
VCDUs to goeslrit's files (`swr-plugin-goes-hrit/tests/file_reconstruction.rs`), EMWIN products
(`tests/emwin.rs`), mesoscale image pixels (`tests/image.rs`), stored products end to end
(`crates/app/tests/goes_hrit_plugin.rs`), the inventory (`crates/app/tests/goes_hrit_inventory.rs`),
the frame and correction vectors of the soft-bit slice, and the text handler on synthetic files.
With the external files (ignored in CI; "Not executed" when a file is absent), every comparison of
this page:

```
cargo test -p satwebreceiver --release --test goes_hrit_demodulation --test goes_hrit_synchronization --test goes_hrit_error_correction --test goes_hrit_transport --test goes_hrit_plugin --test goes_hrit_inventory -- --include-ignored --test-threads 1
cargo test -p swr-plugin-goes-hrit --release -- --include-ignored
```

Run of 2026-11-15 (Windows x86_64, release): every comparison whose input is on the development computer
passed — the nominal IQ recording through demodulation, synchronization, error correction, files and stored
products; the marginal recording (regenerated with `tools/build-sets.sh` step 2, same SHA-256) through
synchronization and error correction; the corrupted, dropped and truncated VCDU sets (regenerated with
`tools/derive.py`, same SHA-256); the 40-minute capture (files, images, inventory); the 912 EMWIN products; every
in-repository test. **Not executed** on that run, inputs absent from the computer: goesrecv's soft bits
(`goes19-hrit-softbits-nominal/external/softbits.s8`, regenerated only by a goesrecv replay) and the degraded
and noise recordings (not hosted). Their comparisons — soft-symbol agreement, frames from goesrecv's soft bits,
no lock on degraded and noise — keep the results recorded by tasks 078–080 on 2026-11-13 (quoted in the table
above), not re-run here.

## Real reception test

**Not executed — requires real hardware.** Continuous reception of a transmitting GOES satellite
through SatWebReceiver needs a supported receiver connected to an L-band antenna and front end. The
station's dish (São Paulo state) feeds a Raspberry Pi 4 running Goestools, where every reference
recording was made; the development computer's receivers have no antenna, and SatWebReceiver on
ARM64 has no recorded run. Reception through SatWebReceiver is therefore **not declared**; the
recorded IQ of the station replays through the whole chain (IQ class). Recorded in
[airspy.md](../hardware/airspy.md#real-hardware-tests). The item stays open in the release notes
below.

## Input for the release notes (0.8)

Known compatibility:

- From IQ to files, the chain reproduces goesrecv and goeslrit on the recorded reference data:
  every VCDU goesrecv decoded is bit-exact, every LRIT/HRIT file byte-identical (Rice included),
  with more frames decoded at the start of a recording and on a marginal signal.
- GOES-R ABI images (GOES-19, and GOES-18 relayed) are pixel-identical to goesproc's before its
  fixed edge mapping; EMWIN products are byte-identical to goesproc's (942 compared).
- Every virtual channel of the reference data ends as a stored product; an unknown channel is
  stored as received.

Known limitations:

- Reception from a live antenna runs on the test board (2026-12-23, task 344) but was not compared with Goestools; ARM64 is not declared.
- Administrative messages are verified on one real message (UTF-8 text); GTS messages and GOES-N NWS
  text are verified on synthetic files only: no real file was received.
- No image enhancement (goesproc's edge mapping, LUTs, false color, map overlays): M6.
- DCS files are stored raw and, since task 377, decoded into the search database (the capture's files are not in Git; the decoder was verified on 312 real files of the owner's later reception, [goes-dcs.md](goes-dcs.md#verification)). The Himawari-9 relay of GOES-18 is implemented from public sources and synthetic files only; an
  image file of an origin the plugin does not name is stored as `image-other` with no satellite, not listed under the satellite received (synthetic test only).
- GOES-18 images relayed in the GOES-19 stream are decoded, stored and listed under GOES-18, with the reception satellite
  shown as the one that relayed them. The reference recording holds one (16 segments, channel 13, 4 km): it is not a measure of
  how many a station receives (the nominal repeat is one per hour).
- Incomplete images are delivered with fill where goesproc writes none.

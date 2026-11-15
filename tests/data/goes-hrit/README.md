# GOES HRIT reference data

Catalogue of the reference data sets of the GOES-R HRIT chain (task 077). Format of the manifests:
[reference-data.md](../../../docs/development/reference-data.md). Stage boundaries:
[goes-hrit.md](../../../docs/protocols/goes-hrit.md#reception-chain-summary). Checked by
`crates/app/tests/reference_data.rs`: every manifest follows the format, every file kept here
matches its size and SHA-256, and this table lists every set.

License of every set: **CC-BY-4.0**, attribution "SatWebReceiver project, GOES-19 HRIT reference
recordings, 2026-11-11". The IQ recordings are never committed; they and the large derived files
stay under `<set>/external/` (ignored by Git) or `$SWR_REFERENCE_DATA/<set>/external/`.

## Sets

| Set | Class | Category | In Git | External | Used by |
|---|---|---|---|---|---|
| [goes19-hrit-iq-nominal](goes19-hrit-iq-nominal/manifest.json) | IQ file | nominal | 4 KB | 720 000 000 B | 078, 079, 080, 168, 086 |
| [goes19-hrit-iq-degraded](goes19-hrit-iq-degraded/manifest.json) | IQ file | degraded | 4 KB | 360 000 000 B | 078, 079, 080 |
| [goes19-hrit-iq-noise](goes19-hrit-iq-noise/manifest.json) | IQ file, error case | error-case | 4 KB | 120 000 000 B | 078, 079, 080 |
| [goes19-hrit-iq-nominal-awgn25](goes19-hrit-iq-nominal-awgn25/manifest.json) | IQ file (derived) | degraded | 4 KB | 240 000 000 B | 078, 079, 080 |
| [goes19-hrit-softbits-nominal](goes19-hrit-softbits-nominal/manifest.json) | Intermediate vectors: soft symbols, frame positions | nominal | 790 KB | 55 620 018 B | 079, 080 |
| [goes19-hrit-vcdu-nominal](goes19-hrit-vcdu-nominal/manifest.json) | Known packets: VCDUs, per virtual channel | nominal | 3.2 MB | — | 081, 082, 083, 168 |
| [goes19-hrit-lrit-nominal](goes19-hrit-lrit-nominal/manifest.json) | LRIT/HRIT files and products (EMWIN text; no GTS, text or administrative file) | nominal | 289 KB | — | 083, 084, 168, 169 |
| [goes19-hrit-vcdu-corrupted](goes19-hrit-vcdu-corrupted/manifest.json) | Error case (derived) | error-case | 8 KB | 3 006 932 B | 081, 082, 083 |
| [goes19-hrit-vcdu-dropped](goes19-hrit-vcdu-dropped/manifest.json) | Error case (derived) | error-case | 8 KB | 2 996 228 B | 081, 082, 083 |
| [goes19-hrit-vcdu-truncated](goes19-hrit-vcdu-truncated/manifest.json) | Incomplete transmission (derived) | incomplete | 8 KB | 1 516 400 B | 082, 083 |
| [goes19-hrit-vcdu-long](goes19-hrit-vcdu-long/manifest.json) | Known packets: 40-minute VCDU capture, 15 virtual channels | nominal | 12 KB | 121 117 544 B | 081, 082, 083, 085, 200, 202, 210 |
| [goes19-hrit-image-mesoscale](goes19-hrit-image-mesoscale/manifest.json) | Reconstructed images: mesoscale 1, channels 7 and 13 (LRIT files and JPEG) | nominal | 660 KB | — | 085, 200, 202 |
| [goes19-hrit-image-fulldisk](goes19-hrit-image-fulldisk/manifest.json) | Reconstructed images: GOES-19 full disk channel 13 (16 segments) | nominal | 8 KB | 29 503 968 B | 085, 200, 202 |
| [goes18-hrit-image-fulldisk](goes18-hrit-image-fulldisk/manifest.json) | Reconstructed images: GOES-18 full disk channel 13 (16 segments, relayed in the GOES-19 stream) | nominal | 8 KB | 7 439 152 B | 085, 200, 202 |
| [goes19-hrit-image-incomplete](goes19-hrit-image-incomplete/manifest.json) | Incomplete image (derived): 14 of 16 segments | incomplete | 8 KB | 25 815 972 B | 085, 200 |
| [goes19-hrit-emwin-long](goes19-hrit-emwin-long/manifest.json) | EMWIN: 912 LRIT files and the 912 products (847 TXT) goesproc writes (name and SHA-256 of each in Git) | nominal | 122 KB | 11 520 000 B | 084, 086, 200, 210 |
| [goes19-hrit-text-admin](goes19-hrit-text-admin/manifest.json) | LRIT/HRIT files and products: the administrative text message (3 VCDUs, its LRIT file, goesproc's text) and 10 minutes of VCDUs around it | nominal | 9 KB | 25 848 376 B | 086, 210 |

Classes required by [goes-hrit.md](../../../docs/requirements/goes-hrit.md#validation): IQ files,
known packets, LRIT/HRIT files, reconstructed images, error cases and incomplete transmissions
exist. The image class comes from the 40-minute capture of 2026-11-14 (task 200): complete GOES-19
mesoscale and full-disk images, a GOES-18 full disk relayed in the same stream, and a full disk with
two segments removed, for which Goestools writes no image.

In the 40-minute capture there is no GTS, NWS text or administrative LRIT file: every file of
type 2 is EMWIN (product id 9, 912 files); the others are DCS (type 130, product id 8, 613 files),
NWS images (type 0, product id 6, 6 files) and ABI images (190 files). A third session (task 210,
`capture-text-watch.sh`, 2026-11-14 21:55:54 to 22:35:17 UTC, same station) watched for such files
and kept the one it found, the administrative message of virtual channel 0, with the VCDUs around
it (`goes19-hrit-text-admin`); still no GTS file and no NWS text outside EMWIN.

## Recordings

One session, 2026-11-11, GOES-19 at 1694.1 MHz, 3 MS/s `ci16_le` (`airspy_rx -t 2`), Airspy Mini
serial `…940B`, firmware rc9, libairspy 1.0.11, recorded live on the station's Raspberry Pi 4 in
São Paulo state, Brazil. Antenna: Discovery Dish (KrakenRF) with its L-band feed, which
integrates the LNA and the filter. Weather was not recorded. Script: `capture-goes19.sh` as of
commit `d02e5a3`; the current version (task 200) captures VCDUs and IQ unattended
(`./capture-goes19.sh --help`). Session log:
[airspy.md](../../../docs/hardware/airspy.md#real-hardware-tests).

| Recording | Start (UTC) | Duration | Gain | Bias-T | Result of goesrecv |
|---|---|---|---|---|---|
| `goes19-nominal` | 23:39:53 | 60 s | linearity 15 | on | 3 371 of 3 394 frames decoded; Viterbi corrections median 436 per frame, Reed-Solomon median 6 |
| `goes19-degraded` | 23:40:54 | 30 s | linearity 5 | on | no frame: the soft bits are indistinguishable from noise |
| `goes19-noise` | 23:41:25 | 10 s | linearity 15 | off | no frame (LNA unpowered) |

The live goesrecv of the station, just before and after the recordings, reported Viterbi median
441 and 453 and Reed-Solomon median 6 (statsd capture of the script): the replay through the
nanomsg source reproduces the live reception.

The marginal-signal set is derived because the low-gain recording has no usable signal: the first
20 s of `goes19-nominal` with Gaussian noise of sigma 25 (seed 77) leave 914 of 1 124 frames
decodable (Reed-Solomon median 34 of 64 correctable octets). Sigma 20 gives 1 106 and sigma 30
gives 126 frames.

Second session, 2026-11-14 (task 200): GOES-19, Airspy Mini serial `…940B` (firmware rc10),
libairspy 1.0.11, same station and antenna, `capture-goes19.sh`: 40 minutes of VCDUs (16:48:03 to
17:28:04 UTC, goesrecv gain 21, Bias-T on, 135 782 VCDUs, no counter gap, Reed-Solomon median 0,
Viterbi median 216) followed by IQ files that are not catalogued yet. The VCDU `spacecraft_id` is
0 in every frame; the relayed GOES-18 images are identified by the `G18` of the LRIT file names.
Archive SHA-256 `f3016371f8d0326eba9798b40539b320986aa627cb22ba56dc62416d2ce033f2`.

Task 200 results: [tools/build-image-sets.py](tools/build-image-sets.py) builds the six sets from
the capture (VCDUs, goeslrit, goesproc with
[tools/goesproc-capture200.conf](tools/goesproc-capture200.conf)) and stops when an image from the
VCDUs differs from the image from the LRIT files alone. Goestools at the same commit and the stock
`goesproc-goesr.conf` handlers, with GOES-18 and GOES-19 handlers added: that commit's code accepts
the `goes18` and `goes19` origins, only the stock file lacks the handlers. Linux x86_64 (WSL2,
Ubuntu 26.04, gcc 15.2), built with `-DCMAKE_POLICY_VERSION_MINIMUM=3.5`.

## How the expected results were produced

Independent reference: Goestools `80ece1a7ab8a93fb5dfa50d47387ae7c4a8f2a73` (BSD-2-Clause, built
outside the repository, never a dependency), Linux x86_64 (WSL2, Ubuntu 24.04, gcc 13.3.0),
2026-11-13. [tools/build-sets.sh](tools/build-sets.sh) regenerates everything in order; a second
complete run gave identical soft bits, VCDUs and statistics for the four IQ sets.

| Tool | Role |
|---|---|
| [tools/goestools-reference.sh](tools/goestools-reference.sh) | goesrecv (HRIT mode, nanomsg sample source at 3 MS/s, default loops) with its soft-bit, packet and statistics publishers recorded; then goeslrit and goesproc on the VCDUs |
| [tools/swr-iqfeed.c](tools/swr-iqfeed.c) | Feeds a `ci16_le` recording to the nanomsg source, converted to int8 (scale 0.5 / 1.5 / 1.0 / 0.423, so the 8-bit RMS is about 25; under 0.0005 % of values clip), paced in real time |
| [tools/swr-nnsub.c](tools/swr-nnsub.c) | Records a goesrecv publisher to a file |
| [tools/swr-iqderive.c](tools/swr-iqderive.c) | Adds seeded Gaussian noise to a recording |
| capture-text-watch.sh | Task 210: runs on the receiving machine next to a live goesrecv, keeps only GTS, non-EMWIN text and other uncatalogued LRIT files (everything else is counted and deleted), stops by itself and packs them with the surrounding VCDUs, the goesproc text output and the inventory of file types |
| [tools/derive.py](tools/derive.py) | Frame positions in the soft bits, the soft-bit slice, corrupted, dropped and truncated VCDU streams, virtual channel summary |
| [tools/image-pixel-reference.py](tools/image-pixel-reference.py) | Task 085: the pixel reference of the image sets. Assembles the transmitted pixel matrix from goeslrit's files (missing segments as lines of 0), runs goesproc with [tools/goesproc-pixels085.conf](tools/goesproc-pixels085.conf) (PNG, no map overlay), decodes its PNG and stops unless it equals the transmitted matrix after goesproc's fixed edge mapping; writes both SHA-256 values (`output/<image>.pixels`, `output/<image>.goesproc.pixels`) and the image size into the manifests. Standard library only; run after `build-image-sets.py` |

Checks of the replay: every 16 384-sample block reached the demodulator (10 987, 5 494, 1 832
and 3 663 blocks); the soft-bit count is within 0.03 % of 927 000 symbols/s; every decoded frame
has the coded sync marker at its computed position (largest distance 12 of 52 symbols).

What Goestools exposes, per stage boundary of the protocol document:

| Boundary | Reference | Set |
|---|---|---|
| Soft symbols | goesrecv soft-bit publisher | goes19-hrit-softbits-nominal |
| Synchronized frames | frame offsets rebuilt from the packetizer statistics (`frames.csv`) | goes19-hrit-softbits-nominal |
| Corrected frames (CVCDU before Reed-Solomon) | not published by goesrecv; per-frame Viterbi and Reed-Solomon correction counts instead | goes19-hrit-softbits-nominal |
| VCDUs, per virtual channel | goesrecv packet publisher; goespackets `--vcid` | goes19-hrit-vcdu-nominal |
| Source packets | not published by goeslrit; validated through the transport files they form | goes19-hrit-lrit-nominal |
| LRIT/HRIT files | goeslrit `--all` | goes19-hrit-lrit-nominal |
| Products | goesproc (EMWIN text; no DCS handler at this commit; no image in the window) | goes19-hrit-lrit-nominal |

Facts observed in the data, for the decoder tasks: the VCDU `spacecraft_id` field is 0 in every
frame; VCDU counters have no gap on data channels; the fill channel shows the 23 lost frames as 15
gaps.

## Using the sets

- Small files are read from `<set>/input/` and `<set>/expected/`; `output/…` names in a manifest
  are results identified only by their SHA-256.
- External files: place them as `<set>/external/<name>` (a hard link to the recording is enough)
  or point `SWR_REFERENCE_DATA` at a folder with the same `<set>/external/` layout. The
  `.sigmf-meta` of each IQ set is kept in `input/`; the replay test copies it next to the data.
- The IQ files are not hosted yet: ask the project owner. Derived external files are regenerated
  with `tools/build-sets.sh`; their SHA-256 in the manifest tells whether the bytes are identical.
- Replay of the IQ sets: `cargo test -p satwebreceiver --release --test reference_data -- --ignored ext_`.
- Demodulation of the IQ sets compared with the goesrecv soft bits (task 078, tolerance in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#validation-with-the-reference-recordings)):
  `cargo test -p satwebreceiver --release --test goes_hrit_demodulation -- --ignored`.
- Frame synchronization on the soft bits and the IQ sets (task 079, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#frame-synchronization)):
  `cargo test -p satwebreceiver --release --test goes_hrit_synchronization -- --ignored`.
- Error correction on the soft bits and the IQ sets, VCDUs compared with goesrecv's (task 080, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#error-correction)):
  `cargo test -p satwebreceiver --release --test goes_hrit_error_correction -- --ignored --test-threads 1`.
- Frames, packets and files (tasks 081–083, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#file-reconstruction)): the sets kept in
  the repository run in `cargo test -p swr-plugin-goes-hrit`; the external derived VCDU sets and the nominal IQ
  recording through the whole chain:
  `cargo test -p satwebreceiver --release --test goes_hrit_transport -- --ignored --test-threads 1`.
- The plugin end to end (task 168, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#plugin-and-pipeline)): the known VCDUs
  to stored products in `cargo test -p satwebreceiver --test goes_hrit_plugin`; the nominal IQ recording
  through the instance manager, the file source and the product store:
  `cargo test -p satwebreceiver --release --test goes_hrit_plugin -- --ignored --nocapture`.
- Rice decompression (task 202, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#file-reconstruction)): the 40-minute VCDU
  capture through the frame, packet and file stages; the decompressed images equal to goeslrit's files of
  `goes19-hrit-image-mesoscale`, `goes19-hrit-image-fulldisk` and `goes18-hrit-image-fulldisk` by SHA-256 (only the
  capture is needed; the image files themselves are not read):
  `cargo test -p satwebreceiver --release --test goes_hrit_transport -- --ignored --nocapture ext_long`.
- EMWIN products (task 084, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#emwin-processing)): the 30 EMWIN files
  of `goes19-hrit-lrit-nominal` against goesproc's products, and the known VCDUs through the file stage with the
  EMWIN handler: `cargo test -p swr-plugin-goes-hrit --test emwin`.
- Images (task 085, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#image-processing)): the image sets through
  the image handler, every image compared with the pixel hashes of its manifest (the mesoscale set in every run of
  `cargo test -p swr-plugin-goes-hrit --test image`; the full-disk sets and the peak memory with
  `cargo test -p swr-plugin-goes-hrit --release --test image --test image_memory -- --ignored --nocapture`); the
  40-minute capture through the frame, packet and file stages with the handler:
  `cargo test -p satwebreceiver --release --test goes_hrit_transport -- --ignored --nocapture ext_long_capture_gives`.
  The JPEG files of the sets carry goesproc's map overlay and are not compared pixel for pixel.
- Administrative text (task 210, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#message-and-text-processing)): the real
  message through the text handler and its three VCDUs through the frame, packet and file stages, against goeslrit's
  file and goesproc's text: `cargo test -p swr-plugin-goes-hrit --test text_admin`. goesproc skips this file as
  transmitted (its annotation holds no time it can parse); [tools/build-text-admin-set.py](tools/build-text-admin-set.py)
  builds the set and obtains goesproc's output from a copy with a parseable annotation, data field unchanged.
- Compatibility with Goestools (task 086, report in
  [goes-hrit-compatibility.md](../../../docs/protocols/goes-hrit-compatibility.md)): the 912 EMWIN products of
  `goes19-hrit-emwin-long` against goesproc's list `expected/emwin-products.sha256`:
  `cargo test -p swr-plugin-goes-hrit --release --test emwin_long -- --ignored`; the virtual channel inventory
  (known VCDUs and a synthetic unknown channel in every run; the 40-minute capture with `--include-ignored`):
  `cargo test -p satwebreceiver --release --test goes_hrit_inventory -- --include-ignored --nocapture`.

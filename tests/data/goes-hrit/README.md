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

Classes required by [goes-hrit.md](../../../docs/requirements/goes-hrit.md#validation): IQ files,
known packets, LRIT/HRIT files, error cases and incomplete transmissions exist. **Reconstructed
images: Blocked** — the recording window (2026-11-11 23:39:53–23:41:36 UTC) carried no image
virtual channel (only EMWIN 20 and 22, DCS 32 and fill 63), so there is no image product with its
input. Needed: a VCDU capture of at least 30 minutes at the station (task 200). The JPEG images the
station's goesproc wrote around that time are not added: their input was not recorded, so they
cannot validate anything.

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
| [tools/derive.py](tools/derive.py) | Frame positions in the soft bits, the soft-bit slice, corrupted, dropped and truncated VCDU streams, virtual channel summary |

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
- EMWIN products (task 084, results in
  [swr-plugin-goes-hrit.md](../../../docs/modules/swr-plugin-goes-hrit.md#emwin-processing)): the 30 EMWIN files
  of `goes19-hrit-lrit-nominal` against goesproc's products, and the known VCDUs through the file stage with the
  EMWIN handler: `cargo test -p swr-plugin-goes-hrit --test emwin`.

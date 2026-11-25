# Meteor-M LRPT

Feasibility, link layer and image format of the LRPT (Low Rate Picture Transmission) downlink of the
Meteor-M satellites. Task 288 (epic 182); consumers: tasks 289 (demodulation, synchronization, error
correction), 290 (packets, decompression, channel images) and 291 (plugin, profiles, pass-based
reception). Requirement: [../requirements/plugins-satellites.md](../requirements/plugins-satellites.md).

This document is **normative for the code**: tasks 289–291 define their constants from the rows below
and cite the row id; per-satellite values go to the satellite profiles (task 291), never into code.

Status values: **official** (stated by the operator or by the WMO), **observed** (seen in dated
reception results of third parties), **implementation only** (used by SatDump at the commit given and not
found in an official text that was obtained; never to be presented as confirmed), **divergent** (sources
differ; see [Open items](#open-items)), **computed** (derived here from the rows cited), **measured**
(verified by decoding the reference recording, task 289, 2026-11-25: 922 frames that pass the Reed-Solomon
check prove every row of the chain at once; task 290, 2026-11-25: the 3 604 packets and 3 520 image segments
of those frames). Verification date of every other row: **2026-11-22**, the date
the sources below were retrieved and read.

## Sources

| Id | Issuer, title, revision | Obtained from | Retrieved |
|---|---|---|---|
| S1 | WMO OSCAR, *Satellite: Meteor-M N2-3*, last update 2026-01-23 | `space.oscar.wmo.int/satellites/view/meteor_m_n2_3` | 2026-11-22 |
| S2 | WMO OSCAR, *Satellite: Meteor-M N2-4*, last update 2026-01-23 | `space.oscar.wmo.int/satellites/view/meteor_m_n2_4` | 2026-11-22 |
| S3 | SatNOGS Network, observations API, status `good`, observations of 2026-11-22 (Meteor-M2 3: 15509472, 15502416, 15506596, 15508088; Meteor-M2 4: 15501377, 15509219, 15507347, 15506595). Data under CC BY-SA 4.0 (`network.satnogs.org/about`) | `network.satnogs.org/api/observations/?norad_cat_id=57166` and `=59051` | 2026-11-22 |
| S4 | SatDump (`SatDump/SatDump`, `master`), commit `9fee0793c7d42bea2d401d330422e18c33c126fa` (2026-10-22), GPL-3.0: `resources/pipelines/Meteor-M.json`; `plugins/meteor_support/meteor/` (`module_meteor_lrpt_decoder.cpp`, `ccsds.h`, `deint.h`, `deint.cpp`, `instruments/msumr/lrpt_msumr_reader.cpp`, `instruments/msumr/lrpt/segment.cpp`); `src-core/common/codings/viterbi/viterbi27.h` | GitHub | 2026-11-22 |
| S5 | usradioguy.com, *METEOR M2- Series* (status table and update log; newest entry 2025-09-08) | `usradioguy.com/meteor-satellite/` | 2026-11-22 |
| S6 | a-centauri.com, *METEOR-M (METEOR-M N2-3, METEOR-M N2-4) satellites reception* (no article date; footer © 2026) | `a-centauri.com/articoli/meteor-satellite-reception` | 2026-11-22 |
| S7 | Signal Identification Wiki, *Low Rate Picture Transmission (LRPT)*, last modified 2026-10-06 | `sigidwiki.com` | 2026-11-22 |
| S8 | CelesTrak, GP elements of NORAD 57166 (epoch 2026-11-22T12:56Z) and 59051 (epoch 2026-11-22T12:32Z) | `celestrak.org/NORAD/elements/gp.php` | 2026-11-22 |
| S9 | Wikipedia, *Meteor-M No.2-4* (launch 2024-02-29), last edited 2026-09-18 | `en.wikipedia.org` | 2026-11-22 |
| S10 | ITU-T T.81 (09/92), *Digital compression and coding of continuous-tone still images*, Annex K tables K.1, K.3 and K.5, as libjpeg 8.0 (through Pillow 12.3.0) writes them into a baseline JPEG, and libjpeg's quality scaling; read from its output by `tests/data/meteor-lrpt/tools/make-msumr-vectors.py` (the T.81 text itself was not obtained) | local libjpeg | 2026-11-25 |

Not obtained: the operator's LRPT format description (the Space Research Institute host
`planet.iki.rssi.ru` did not resolve on 2026-11-22) and CCSDS 131.0-B / 101.0-B. Every link-layer and
image-format row therefore rests on S4 and is "implementation only"; task 289 validates each one on real
signal, as task 080 did for GOES-R HRIT.

## Feasibility

### Satellites

| Row | Satellite | NORAD | Launched | LRPT now | Status |
|---|---|---|---|---|---|
| LRPT-SAT-01 | Meteor-M N2-3 | 57166 | 2023-06-27 (S1) | Transmitting on 137.9 MHz, images decoded by several stations on 2026-11-22 (S3). OSCAR: satellite operational "working with limitations" (X-band link failed; LRPT not affected), MSU-MR active (S1). The LRPT antenna did not deploy properly, so the signal fades during a pass (S6; also S7) | official (S1), observed (S3) |
| LRPT-SAT-02 | Meteor-M N2-4 | 59051 | 2024-02-29 (S2, S9) | Transmitting on 137.9 MHz, images decoded on 2026-11-22 (S3). OSCAR: operational, MSU-MR active (S2) | official (S2), observed (S3) |
| LRPT-SAT-03 | Meteor-M N2, N2-2 | — | — | Not supported: not listed as LRPT-active by S7, which states no LRPT broadcast from N2-2 | not supported |

**Conclusion:** two satellites transmit LRPT today, both in the same mode (variation table below). The
protocol is feasible.

### Per-satellite variation

Values the satellite profile carries (task 291). Both satellites share one mode today; the profile must
still allow every column to change, as the operators have changed them before (S5 log: both switched to
channels 1-2-3 on 2025-03-26, N2-3 to 1-2-4 on 2025-09-08).

| Satellite | Frequency (primary / backup) | Modulation | Symbol rate | Interleaving | Channels transmitted (APIDs) | Status of the row |
|---|---|---|---|---|---|---|
| Meteor-M N2-3 | 137.9 MHz / 137.1 MHz | OQPSK | 72 000 sym/s | none (72k mode) | 1, 2, 4 (APIDs 64, 65, 67) — "124" mode since 2025-09-08 (S5), still on 2026-11-22 (S3: products `MSU-MR_124`) | observed |
| Meteor-M N2-4 | 137.9 MHz / 137.1 MHz | OQPSK | 72 000 sym/s | none (72k mode) | 1, 2, 4 (APIDs 64, 65, 67) on 2026-11-22 (S3: products `MSU-MR_124`; S5 table) | observed |

The 80k interleaved mode (LRPT-ILV rows) is implemented by S4 for the M2-x family but no source shows it in
use on 2026-11-22; it is a profile option, not a default.

### Reception requirements

| Row | Parameter | Value | Source | Status |
|---|---|---|---|---|
| LRPT-RX-01 | `downlink_frequencies_hz` | 137 100 000, 137 900 000, 137 912 500 (all three filed for both satellites; 137.9 MHz in use) | S1, S2; use S3 | official |
| LRPT-RX-02 | `polarization` | right-hand circular | S1, S2 | official |
| LRPT-RX-03 | `occupied_bandwidth_hz` | OSCAR 150 kHz (allocation); S6 100 kHz; S7 120 kHz. Computed for 72 000 sym/s and roll-off 0.5: 108 kHz | S1, S6, S7; LRPT-MOD-03 | divergent (allocation vs measured); 150 kHz is the safe channel width |
| LRPT-RX-04 | `doppler_max_hz` | ±3.04 kHz (N2-3, 811.7 km) and ±3.03 kHz (N2-4, 817.1 km) at 137.9 MHz from the orbital velocity alone (`f·v·R/(R+h)/c`); Earth rotation adds at most ±0.2 kHz. Third-party report: ±3.5 kHz | S8 (mean motion), computed | computed |
| LRPT-RX-05 | `doppler_rate_max_hz_s` | about 31 Hz/s at the highest point of an overhead pass (`f·v²/(c·h)`) | S8, computed | computed |
| LRPT-RX-06 | Antenna | an omnidirectional RHCP antenna for 137 MHz (quadrifilar helix, turnstile or V-dipole); the GOES dish of the station does not serve. No rotator needed | S1, S2 (polarization); S6 | practice (not a specification) |
| LRPT-RX-07 | SDR | both supported receivers tune 137 MHz: RTL-SDR Blog V3 (24 MHz–1.7 GHz) and Airspy Mini (24 MHz–1.7 GHz); any sample rate ≥ 250 kS/s holds the 150 kHz channel plus Doppler. A 137 MHz band-pass filter and LNA are usual near FM broadcast | vendor ranges; computed | practice; not tested |
| LRPT-RX-08 | Processing load | 144 000 coded soft symbols/s (72 000 QPSK symbols × 2) — about 1/6 of GOES-R HRIT (927 000). The Viterbi decoder of `swr-decoder` uses 2.4 % of a Raspberry Pi 4 core at 927 000 symbols/s, so LRPT fits every hardware profile | [swr-decoder](../modules/swr-decoder.md#error-correction) benchmark; computed | computed; Pi 3 not measured |

**Feasibility verdict:** feasible on all hardware profiles with an additional 137 MHz antenna; no new
hardware class is needed. Live reception stays unverified until such an antenna is installed.

## Modulation

| Row | Parameter | Value | Source | Status |
|---|---|---|---|---|
| LRPT-MOD-01 | `modulation` | OQPSK (offset QPSK: Q delayed by half a symbol) for M2-x; plain QPSK was used by Meteor-M N2 only | S4 (`constellation: "oqpsk"`), S6 | implementation only, consistent with S6 |
| LRPT-MOD-02 | `symbol_rate` | 72 000 sym/s (80 000 in the interleaved mode) | S4, S5, S6, S7; S3 transmitter "72 kbps" | implementation only, consistent with all others (OSCAR's "80 kbps" is the allocation of S1/S2, see O1) |
| LRPT-MOD-03 | `rrc_rolloff` | 0.5 | S4 (`rrc_alpha: 0.5`) | implementation only |
| LRPT-MOD-04 | Phase ambiguity | 4 phases (0°, 90°, 180°, 270°); the decoder must resolve them. The carrier loop may also slip by 90° during a pass: on the reference recording it did once, at 78 s. In OQPSK, after the components are re-aligned, a 90° phase leaves them a whole symbol apart: the decoder re-pairs them (task 305) | S4 (Viterbi tried at `PHASE_0` and `PHASE_90`, inversion by sync) | measured |
| LRPT-MODE-01 | Transmission modes | `QPSK_72K`: QPSK, 72 000 sym/s, no NRZ-M (Meteor-M N2, retired; the reference recording). `OQPSK_72K`: OQPSK, 72 000 sym/s, NRZ-M (Meteor-M N2-3 and N2-4). The profile of a satellite names its mode in its transmission's `modeReference`, `qpsk-72k` or `oqpsk-72k` (task 291); the 80k mode is not implemented | LRPT-MOD-01, LRPT-FEC-02 | measured (`QPSK_72K`); implementation only (`OQPSK_72K`, synthetic tests only) |

## Channel coding and frames

Order on reception (S4, `ccsds_conv_concat_decoder` of the 72k M2-x pipeline): soft symbols → frame
synchronization on the coded marker → Viterbi → NRZ-M decoding → de-randomization → Reed-Solomon.

| Row | Parameter | Value | Source | Status |
|---|---|---|---|---|
| LRPT-FEC-01 | `conv_code` | rate 1/2, K = 7, polynomials 79 and 109 (0x4F, 0x6D): the same code as GOES-R HRIT ([HRIT-FEC-05](goes-hrit.md)) | S4 `viterbi27.h` (`CCSDS_R2_K7_POLYS`) | measured |
| LRPT-FEC-02 | `differential_coding` | NRZ-M decoding after Viterbi in the 72k M2-x mode (`nrzm: true`) and in the 80k mode (`diff_decode: true`); not used by Meteor-M N2 | S4 | implementation only |
| LRPT-FEC-03 | Second coded output inverted | yes: the marker is found only with the output of the second polynomial inverted (with it not inverted, no lock on the reference recording); GOES-R HRIT has no inversion (HRIT-SYNC-04) | reference recording | measured |
| LRPT-SYNC-01 | `sync_marker` | `0x1ACFFC1D` (32 bits), inverted `0xE53003E2` | S4 `ccsds.h` | measured (the CCSDS marker, as HRIT-SYNC-01) |
| LRPT-SYNC-02 | Coded marker as matched | the marker (NRZ-M encoded from state 0 in the differential modes) through the code of LRPT-FEC-01/03 from state 0, without its first 12 symbols, which depend on the previous frame: 52 symbols at offset 12 of the 16 384 symbols of a frame | LRPT-FEC-01, LRPT-FEC-03 | computed |
| LRPT-FRM-01 | `cadu_octets` | 1024: marker 4 + coded block 1020 | S4 `ccsds.h` (`CADU_SIZE`) | measured |
| LRPT-RAND-01 | `pn_span` | the 1020 octets after the marker; the CCSDS sequence, h(x) = x⁸ + x⁷ + x⁵ + x³ + 1 from all ones, restarted on every frame (as HRIT-RAND-01) | S4 `derand_ccsds` | measured (O2 closed) |
| LRPT-RS-01 | `rs_code` | RS(255,223), interleaving depth 4 | S4 (`rs_i: 4`, `rs_type: "rs223"`) | measured |
| LRPT-RS-02 | `rs_symbol_basis` | conventional basis (`rs_dualbasis: false`) — **differs** from GOES-R HRIT (dual basis) | S4 | measured (O3 closed) |
| LRPT-RS-03 | Field and roots | field polynomial x⁸ + x⁷ + x² + x + 1, first consecutive root 112, spacing 11: the CCSDS code (as HRIT-RS-05/06/09) | reference recording | measured |
| LRPT-VCDU-01 | Transfer frame header seen | 892 octets after Reed-Solomon; AOS version field 1, spacecraft identifier 0, virtual channel 5 for every frame of the reference recording, its 24-bit counter contiguous (638 822 to 639 745 with 2 frames lost). No other virtual channel and no fill frame seen | reference recording (Meteor-M N2) | measured for that satellite only |
| LRPT-VCDU-02 | Data zone | after the 6-octet primary header: a 2-octet **insert zone** (zero on every frame), then the `M_PDU`: 5 spare bits, an 11-bit first-header pointer, 882 octets of packet zone (6 + 2 + 2 + 882 = 892). Differs from GOES-R HRIT (no insert zone, 884-octet zone). Pointer 0x7FF ("no header") not seen | reference recording | measured for Meteor-M N2 |
| LRPT-VCDU-03 | Largest frame rate | 72 000 data bits/s over 8 192-bit frames (marker included): 8.79 frames/s, the bound of the demultiplexer's counter-reset rule | LRPT-MOD-02, LRPT-FRM-01 | computed |
| LRPT-ILV-01 | 80k interleaver | convolutional, 36 branches, delay 2048 symbols per branch; an 8-symbol marker (`0x27`) every 72 data symbols (stride 80, size `x·10/9 + 8`) | S4 `deint.h` | implementation only; mode not in use (LRPT-SAT rows) |

## Packets and image

| Row | Parameter | Value | Source | Status |
|---|---|---|---|---|
| LRPT-PKT-01 | Image APIDs | 64–69 for MSU-MR channels 1–6; others ignored by the image decoder. The reference recording carries 64, 65 and 68 (channels 1, 2 and 5) and 70 (telemetry, one 64-octet packet per line block, table fields not those of an image) | S4 `lrpt_msumr_reader.cpp`; reference recording | measured for 64, 65, 68 and 70 (Meteor-M N2) |
| LRPT-PKT-02 | Packet sequence | 43 packets per line block with 3 channels (14 segments of each channel in APID order, then the telemetry packet); sequence counter modulo 16 384 | S4; reference recording | measured (Meteor-M N2; the count follows the number of channels) |
| LRPT-PKT-03 | Packet header | CCSDS space packets, version 0, type 0, secondary-header flag set; **one sequence counter shared by every APID** (it steps by one from packet to packet whatever the APID), so losses are counted on it, not per APID. Idle APID 2047 (CCSDS) not seen. Largest packet: a segment is under 3 040 octets (14 blocks × 64 coefficients × at most 27 bits, plus headers); 4 096 accepted | reference recording; computed | measured (Meteor-M N2); idle APID implementation only |
| LRPT-IMG-01 | `image_width` | 1568 pixels: 14 segments per line × 14 MCUs per segment × 8 pixels | S4; reference recording | measured |
| LRPT-IMG-02 | Segment header (octets) | 0–1 day, 2–5 ms of day, 6–7 µs, 8 MCU number (0, 14, …, 182), 9 QT, 10 DC/AC table nibbles, 11–12 QFM, 13 quality factor; compressed data from octet 14 of the packet's user data (after the 6-octet primary header). Day and µs are 0 on Meteor-M N2 | S4 `segment.cpp`; reference recording | measured (Meteor-M N2) |
| LRPT-IMG-03 | Segment validity | QT = 0, DC = 0, AC = 0, QFM = 0xFFF0 | S4; reference recording (all 3 520 segments) | measured |
| LRPT-IMG-04 | `compression` | baseline JPEG entropy coding of one grayscale strip, without markers or byte stuffing: per block a Huffman-coded DC difference (chained over the 14 blocks of the segment, from 0) and the AC coefficients in zig-zag order (end of block, runs of 16 zeros), dequantized by the table of LRPT-IMG-07, an 8 × 8 inverse DCT and a +128 level shift; one segment = 8 lines × 112 pixels | S4 `segment.cpp`; S10; reference recording | measured (every segment of the recording decodes; images inspected) |
| LRPT-IMG-05 | Missing data | a missing segment leaves a marked gap of 8 × 112 pixels: pixels 0 and its bit clear in the coverage of its line block (S4 fills 0 and may interpolate up to 50 lines; the project marks gaps instead, epic 182 scope 5) | S4 | project rule |
| LRPT-IMG-06 | Line blocks | every segment of a line block, **of every channel**, carries the same time (octets 2–5); successive line blocks are 1 232 or 1 228 ms apart (mean 1 231.1 ms over 84 steps, about 6.5 lines/s). The decoder places a segment by its time: the block of the latest new time plus the elapsed time in 1 231-ms periods, rounded, so the channels share one line grid and a block never sent leaves a gap. The time of day wraps at 86 400 000 ms | reference recording | measured for Meteor-M N2 only (same instrument on N2-3/N2-4, not verified) |
| LRPT-IMG-07 | Quality scaling | quantization table = table K.1 scaled by the segment's quality factor `q` as libjpeg does: scale `5000 / q` (integer) below 50, `200 − 2q` from 50; entry `(K.1 × scale + 50) / 100`, within 1…255; `q` outside 1…100 is invalid. The recording uses 71 to 100 | S10; reference recording | measured for 71–100; below 50 not observed (unverified) |
| LRPT-IMG-08 | Huffman and quantization tables | tables K.1 (luminance quantization), K.3 (luminance DC) and K.5 (luminance AC) of T.81 Annex K, written in `src/protocol.rs` | S10 | measured (libjpeg vectors and the recording) |

## Comparison with `swr-decoder`

Stages of [swr-decoder](../modules/swr-decoder.md) against the rows above.

| Stage | Verdict | Notes |
|---|---|---|
| Frame synchronization (`sync::FrameSync`) | parameterized | The coded marker of LRPT-SYNC-02 is a new `SyncPattern`; the 180° ambiguity is already handled, the 90° one (LRPT-MOD-04) by a second synchronizer on the stream with the rotation undone (task 289, plugin) |
| Viterbi (`viterbi::ViterbiDecoder`, vector form) | reused as is | Same code as GOES-R HRIT, so the vector form of task 239 applies |
| NRZ-M (`code::nrzm_decode_packed`) | reused as is | Same position (after Viterbi) |
| De-randomization (`randomizer::PnSequence`) | reused, parameterized | Polynomial and span given by the plugin (O2) |
| Reed-Solomon (`reed_solomon::InterleavedRs`) | reused, parameterized | Depth 4; `dual_basis: None` if O3 confirms the conventional basis |
| Concatenated chain (`correction::ConcatenatedDecoder`) | reused, parameterized | `CorrectionConfig` already holds every value |
| Transfer frames (`frame`) and packets (`packet`) | reused, parameterized | AOS header and CCSDS space packets (task 290, no change to `swr-decoder`): the 2-octet insert zone (LRPT-VCDU-02) is skipped by the plugin before the `M_PDU`; packet losses are counted by the plugin on the shared counter (LRPT-PKT-03), not from the extractor's per-stream figures |
| Rice decoding, LRIT file assembly | not used | LRPT carries no LRIT files |
| OQPSK demodulation | new (`swr-dsp`, task 289) | `QpskCostasLoop` (order 4, on the matched-filter output, ±3.3 kHz acquired within 0.5 s) and `InPhaseDelay` (half a symbol, re-aligns OQPSK); Doppler tracked by the loop, no pre-correction |
| 80k deinterleaver | new, deferred | Only if a satellite returns to that mode |
| MSU-MR JPEG-like decoder | new (task 290) | Own Rust implementation from T.81 and the rows (`msumr`); tables from S10, checked against libjpeg's output; S4 was not copied |

## Open items

| Id | Subject | Sources | Action |
|---|---|---|---|
| O1 | Data rate | S1/S2 give 80 kbps ("selected data"); S4–S7 and S3 give 72 000 sym/s | OSCAR lists the filed rate; decode at 72k and try 80k when no lock (task 289) |
| O2 | De-randomizer polynomial | S4 only | **Closed** 2026-11-25 (task 289): the CCSDS sequence, verified on the reference recording (LRPT-RAND-01) |
| O3 | Reed-Solomon basis | S4 `rs_dualbasis: false` | **Closed** 2026-11-25 (task 289): conventional basis, verified on the reference recording (LRPT-RS-02) |
| O4 | Official LRPT description | IKI host unreachable | Retry; until read, every link row stays "implementation only" |

## Reference data

Catalogue: [../../tests/data/meteor-lrpt/README.md](../../tests/data/meteor-lrpt/README.md). One set:
`meteor-m2-lrpt-iq-72k-third-party`, a third-party recording of the **Meteor-M N2 mode** (plain QPSK
72 000 sym/s, measured on 2026-11-22: a single 4th-power line, symbol-rate line at 71 999 Hz), used by
decision of the project owner. It exercises every stage after demodulation; the OQPSK mode of N2-3 and
N2-4 has no recording yet (needs the station's own 137 MHz antenna). Decoded by task 289: 924 frames, 922
valid, 2 uncorrectable at the 90° slip, 2 lost; by task 290: 3 604 packets, three channel images of
1568 × 680 pixels with their gaps (figures:
[swr-plugin-meteor-lrpt](../modules/swr-plugin-meteor-lrpt.md#reference-recording)); no independent decoder
was run on it (the decompression is checked against libjpeg on synthetic vectors).

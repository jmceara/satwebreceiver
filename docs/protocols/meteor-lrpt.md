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
differ; see [Open items](#open-items)), **computed** (derived here from the rows cited). Verification date
of every row: **2026-11-22**, the date the sources below were retrieved and read.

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
| LRPT-MOD-04 | Phase ambiguity | 4 phases (0°, 90°, 180°, 270°); the decoder must resolve them | S4 (Viterbi tried at `PHASE_0` and `PHASE_90`, inversion by sync) | implementation only |

## Channel coding and frames

Order on reception (S4, `ccsds_conv_concat_decoder` of the 72k M2-x pipeline): soft symbols → frame
synchronization on the coded marker → Viterbi → NRZ-M decoding → de-randomization → Reed-Solomon.

| Row | Parameter | Value | Source | Status |
|---|---|---|---|---|
| LRPT-FEC-01 | `conv_code` | rate 1/2, K = 7, polynomials 79 and 109 (0x4F, 0x6D): the same code as GOES-R HRIT ([HRIT-FEC-05](goes-hrit.md)) | S4 `viterbi27.h` (`CCSDS_R2_K7_POLYS`) | implementation only |
| LRPT-FEC-02 | `differential_coding` | NRZ-M decoding after Viterbi in the 72k M2-x mode (`nrzm: true`) and in the 80k mode (`diff_decode: true`); not used by Meteor-M N2 | S4 | implementation only |
| LRPT-SYNC-01 | `sync_marker` | `0x1ACFFC1D` (32 bits), inverted `0xE53003E2` | S4 `ccsds.h` | implementation only (the CCSDS marker, as HRIT-SYNC-01) |
| LRPT-FRM-01 | `cadu_octets` | 1024: marker 4 + coded block 1020 | S4 `ccsds.h` (`CADU_SIZE`) | implementation only |
| LRPT-RAND-01 | `pn_span` | the 1020 octets after the marker; S4 calls the CCSDS de-randomizer (`derand_ccsds`) | S4 | implementation only; polynomial assumed equal to HRIT-RAND-01, to verify in task 289 (O2) |
| LRPT-RS-01 | `rs_code` | RS(255,223), interleaving depth 4 | S4 (`rs_i: 4`, `rs_type: "rs223"`) | implementation only |
| LRPT-RS-02 | `rs_symbol_basis` | conventional basis (`rs_dualbasis: false`) — **differs** from GOES-R HRIT (dual basis) | S4 | implementation only; to verify in task 289 (O3) |
| LRPT-ILV-01 | 80k interleaver | convolutional, 36 branches, delay 2048 symbols per branch; an 8-symbol marker (`0x27`) every 72 data symbols (stride 80, size `x·10/9 + 8`) | S4 `deint.h` | implementation only; mode not in use (LRPT-SAT rows) |

## Packets and image

| Row | Parameter | Value | Source | Status |
|---|---|---|---|---|
| LRPT-PKT-01 | Image APIDs | 64–69 for MSU-MR channels 1–6; others ignored by the image decoder | S4 `lrpt_msumr_reader.cpp` | implementation only |
| LRPT-PKT-02 | Packet sequence | 43 packets per cycle (14 segments × 3 channels + 1 telemetry); sequence counter modulo 16 384 | S4 | implementation only |
| LRPT-IMG-01 | `image_width` | 1568 pixels: 14 segments per line × 14 MCUs per segment × 8 pixels | S4 | implementation only |
| LRPT-IMG-02 | Segment header (octets) | 0–1 day, 2–5 ms of day, 6–7 µs, 8 MCU number, 9 QT, 10 DC/AC table nibbles, 11–12 QFM, 13 quality factor; compressed data from octet 14 | S4 `segment.cpp` | implementation only |
| LRPT-IMG-03 | Segment validity | QT = 0, DC = 0, AC = 0, QFM = 0xFFF0 | S4 | implementation only |
| LRPT-IMG-04 | `compression` | JPEG-like baseline: 8 × 8 DCT, quantization table scaled by the segment's quality factor, fixed Huffman tables (DC and AC), zig-zag order, +128 level shift; one segment = 8 lines × 112 pixels | S4 `segment.cpp` | implementation only; tables to be derived in task 290 |
| LRPT-IMG-05 | Missing data | a missing segment leaves a marked gap of 8 × 112 pixels (S4 fills 0 and may interpolate up to 50 lines; the project marks gaps instead, epic 182 scope 5) | S4 | implementation only |

## Comparison with `swr-decoder`

Stages of [swr-decoder](../modules/swr-decoder.md) against the rows above.

| Stage | Verdict | Notes |
|---|---|---|
| Frame synchronization (`sync::FrameSync`) | parameterized | The coded marker of LRPT-SYNC-01 with LRPT-FEC-01/02 is a new `SyncPattern`; the 180° ambiguity is already handled, the 90° one (LRPT-MOD-04) is new: a second synchronizer on the I/Q-swapped stream, or a demodulator option |
| Viterbi (`viterbi::ViterbiDecoder`, vector form) | reused as is | Same code as GOES-R HRIT, so the vector form of task 239 applies |
| NRZ-M (`code::nrzm_decode_packed`) | reused as is | Same position (after Viterbi) |
| De-randomization (`randomizer::PnSequence`) | reused, parameterized | Polynomial and span given by the plugin (O2) |
| Reed-Solomon (`reed_solomon::InterleavedRs`) | reused, parameterized | Depth 4; `dual_basis: None` if O3 confirms the conventional basis |
| Concatenated chain (`correction::ConcatenatedDecoder`) | reused, parameterized | `CorrectionConfig` already holds every value |
| Transfer frames (`frame`) and packets (`packets`) | reused, parameterized | AOS header and CCSDS space packets; LRPT spacecraft and channel identifiers come from the profile (task 290) |
| Rice decoding, LRIT file assembly | not used | LRPT carries no LRIT files |
| OQPSK demodulation | new (`swr-dsp`) | The Costas loop of task 078 is BPSK; a QPSK/OQPSK loop with ±3.3 kHz pull-in (LRPT-RX-04), or Doppler pre-correction from task 208 |
| 80k deinterleaver | new, deferred | Only if a satellite returns to that mode |
| MSU-MR JPEG-like decoder | new (task 290) | Own Rust implementation from the rows; S4 is GPL-3.0 and may be read, but tables are derived and tested, not copied without the licensing procedure |

## Open items

| Id | Subject | Sources | Action |
|---|---|---|---|
| O1 | Data rate | S1/S2 give 80 kbps ("selected data"); S4–S7 and S3 give 72 000 sym/s | OSCAR lists the filed rate; decode at 72k and try 80k when no lock (task 289) |
| O2 | De-randomizer polynomial | S4 only | Verify on a real recording (task 289) |
| O3 | Reed-Solomon basis | S4 `rs_dualbasis: false` | Verify on a real recording: zero syndromes in the conventional basis (task 289) |
| O4 | Official LRPT description | IKI host unreachable | Retry; until read, every link row stays "implementation only" |

## Reference data

Catalogue: [../../tests/data/meteor-lrpt/README.md](../../tests/data/meteor-lrpt/README.md). One set:
`meteor-m2-lrpt-iq-72k-third-party`, a third-party recording of the **Meteor-M N2 mode** (plain QPSK
72 000 sym/s, measured on 2026-11-22: a single 4th-power line, symbol-rate line at 71 999 Hz), used by
decision of the project owner. It exercises every stage after demodulation; the OQPSK mode of N2-3 and
N2-4 has no recording yet (needs the station's own 137 MHz antenna).

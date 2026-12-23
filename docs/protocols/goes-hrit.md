# GOES-R HRIT link layer

From the signal to source packets. Task 076; requirement:
[../requirements/goes-hrit.md](../requirements/goes-hrit.md). File format above the packets:
[lrit.md](lrit.md). Algorithms and the Goestools flow: [goestools-analysis.md](goestools-analysis.md).

This document is **normative for the code**: tasks 078–083 define their constants from the rows
below and cite the row id. Parameter names are written to be used as identifiers. Nothing here is
specific to one of GOES-16, GOES-18 or GOES-19 unless marked; per-satellite values belong to the
satellite profiles (task 167).

Status values: **confirmed** (stated by an official document of the Sources list),
**implementation only** (used by Goestools at the commit given and not found in an official text
that was obtained; never to be presented as confirmed), **divergent** (official text and
implementation differ; see [Divergences and open items](#divergences-and-open-items)). Verification
date of every row: **2026-11-12**, the date the sources below were retrieved and read.

## Sources

| Id | Issuer, title, revision | Obtained from | Retrieved |
|---|---|---|---|
| S1 | CGMS, *LRIT/HRIT Global Specification*, CGMS/DOC/12/0017, Issue 2.8, 30 October 2013 | `cgms-info.org` (link from S3) | 2026-11-12 |
| S2 | NOAA, *NOAA GOES LRIT Mission Specific Data* (describes the GOES implementation of CGMS 03 Issue 2.6 of 12 August 1999; written for LRIT, whose layers above the physical layer are shared with HRIT) | Mirror in the Goestools documentation (`pietern.github.io/goestools`, `5_LRIT_Mission-data.pdf`); the NOAA original was not obtained | 2026-11-12 |
| S3 | NOAA NESDIS OSPO, *High Rate Information Transmission / Emergency Managers Weather Information Network* web page, tables "Updated 03/11/2026" | `ospo.noaa.gov/operations/goes/hrit/index.html` | 2026-11-12 |
| S4 | Goestools (`pietern/goestools` and `lxdengar/goestools`, `main`), commit `80ece1a7ab8a93fb5dfa50d47387ae7c4a8f2a73`, 2024-02-10 | GitHub | 2026-11-12 |
| S5 | SatDump pipeline `GOES.json`, commit `9fee0793c7d42bea2d401d330422e18c33c126fa` | GitHub (read for [goestools-analysis.md](goestools-analysis.md)) | 2026-11-12 |

Not obtained (hence no row cites them as confirming): the NOAA *GOES-R HRIT/EMWIN Interface
Specification* (the former `goes-r.gov` documents page now redirects to the NESDIS site), the CCSDS
documents 131.0-B (TM synchronization and channel coding) and 101.0-B / 102.0-B (Reed-Solomon
Annex, dual basis). Rows that depend on them are "implementation only" and listed as open items.

## Reception chain summary

```
IQ (Airspy, cf32)
  │  rate planner to a bounded samples-per-symbol                        task 063 (done), 078
  ▼
[ AGC → carrier recovery (BPSK) → root-raised-cosine matched filter → symbol timing ]   task 078
  │  soft symbols (real part), quantized soft bits
  ▼
[ frame synchronization on the coded sync marker, 0°/180° ambiguity ]                    task 079
  │  aligned soft-bit frames
  ▼
[ Viterbi r=1/2 K=7 → NRZ-M decoding → sync-marker strip → de-randomization ]      tasks 079/080
  │  1020-octet CVCDU
  ▼
[ Reed-Solomon (255,223) depth 4 (dual basis) ]                                          task 080
  │  892-octet VCDU (6 header + 886 M_PDU)
  ▼
[ VCDU header, virtual channel, counter ]                                                task 081
  │  M_PDUs per virtual channel
  ▼
[ first header pointer, source packets, fill packets (APID 2047) dropped ]              task 082
  │  source packets per APID
  ▼
[ segment CRC-16, sequence flags → transport file (10-octet transport header + file) ]   task 082/083
  │  LRIT/HRIT file (lrit.md)
  ▼
[ Rice decompression, header parsing, products ]                     tasks 083, 202, 084, 085, 169
```

Stage boundaries (the data unit that crosses each): soft symbols → soft-bit frames (8192 bits
before decoding) → CVCDU 1020 octets → VCDU 892 octets → source packet → transport file → LRIT file.
Operation order on reception is the order of the diagram; the position of NRZ-M is an
[open item](#divergences-and-open-items).

## Physical layer and modulation

| Id | Parameter | Value | Unit | Source | Status |
|---|---|---|---|---|---|
| HRIT-PHY-01 | `center_frequency` | 1694.1 | MHz | S3 | confirmed (informative; see [Downlink note](#downlink-note)) |
| HRIT-PHY-02 | `necessary_bandwidth` | 1.205 | MHz | S3 | confirmed |
| HRIT-PHY-03 | `polarization` | linear, vertical offset | — | S3 | confirmed |
| HRIT-MOD-01 | `modulation` | BPSK | — | S3 | confirmed |
| HRIT-MOD-02 | `symbol_rate` | 927 000 | symbols/s | S3 ("927 ksps"); S4 `goesrecv` constant 927 000 | confirmed |
| HRIT-MOD-03 | `data_rate_nominal` | 400 | kbit/s | S3 | confirmed (nominal; consistent with 927 000 × ½ × 892/1024 = 403.8 kbit/s of VCDU data) |
| HRIT-MOD-04 | `pulse_shaping` | square-root raised cosine | — | S3 | confirmed |
| HRIT-MOD-05 | `rolloff_alpha` | **0.3** official; 0.5 in S4 and S5 | — | S3 (0.3); S4 `rrc.cc`, S5 (0.5) | **divergent** (D1) |
| HRIT-MOD-06 | `symbol_rate_tolerance` | not stated | ppm | — | open item O1 |
| HRIT-MOD-07 | `min_sample_rate` | 2 × `symbol_rate` = 1 854 000 for the matched filter and timing loop (the project's planner targets 2–3 samples per symbol, [swr-dsp](../modules/swr-dsp.md#resampling)); the occupied bandwidth of an α = 0.3 signal is `symbol_rate × 1.3` = 1.205 MHz, which agrees with HRIT-PHY-02 | samples/s | computed from HRIT-MOD-02/05 | derived |
| HRIT-MOD-08 | `soft_bit_source` | real part of the symbol after carrier and timing recovery | — | S4 `quantize.cc` | implementation only |

## Channel coding

| Id | Parameter | Value | Unit | Source | Status |
|---|---|---|---|---|---|
| HRIT-FEC-01 | `conv_rate` | 1/2 | — | S3 | confirmed |
| HRIT-FEC-02 | `conv_constraint_length` | 7 | — | S3 | confirmed |
| HRIT-FEC-03 | `conv_polynomial_g1` | `1111001` (octal 171, hex 0x79) | binary, tap on the newest bit written first | S2 (for GOES LRIT) | implementation only for HRIT (S2 states it for LRIT; S3 gives only rate and K) |
| HRIT-FEC-04 | `conv_polynomial_g2` | `1011011` (octal 133, hex 0x5B) | as above | S2 (LRIT) | implementation only for HRIT |
| HRIT-FEC-05 | `conv_libcorrect_polynomials` | 0x4F and 0x6D: the bit-reversals of g1 and g2 (0b1111001 → 0b1001111; 0b1011011 → 0b1101101) — a convention of the library, not a different code | — | S4 `viterbi.h` | implementation only; shows the bit-order convention to be tested in task 080 |
| HRIT-FEC-06 | `concatenation` | convolutional (inner) with Reed-Solomon (outer); on reception Viterbi first | — | S3, S2 | confirmed |
| HRIT-FEC-07 | `differential_coding` | NRZ-M decoding of the Viterbi output: `out[i] = in[i+1] ⊕ in[i]` | — | S4 `packetizer.cc`; the S1 abbreviation list names NRZ-M but no text places it | implementation only (open item O2, closed by task 080: the order Viterbi → NRZ-M → de-randomization → Reed-Solomon yields the goesrecv VCDUs bit-exact) |
| HRIT-SYNC-01 | `sync_marker` | `0x1ACFFC1D` (32 bits) | — | S1 §8.3.2.2; S2 | confirmed |
| HRIT-SYNC-02 | `sync_marker_coding` | the marker belongs to the data before convolutional encoding, so on the channel it appears convolutionally encoded (64 symbols); the receiver correlates the coded stream with the encoded marker in both BPSK phases | — | S4 `compute_sync_words.cc`, `correlator.cc` | implementation only |
| HRIT-SYNC-03 | `phase_ambiguities` | 2 (0° and 180°); a 180° lock inverts the soft bits | — | S4 `packetizer.cc` | implementation only |
| HRIT-SYNC-04 | `coded_sync_pattern` | symbols 12–63 of the 64 coded symbols that start every frame (the first 12 also depend on the previous frame's last 6 bits): the marker NRZ-M encoded (HRIT-FEC-07) from state 0, then convolutionally encoded with g1 then g2 for each bit, the most significant coefficient on the newest bit, no output inversion; a coded 1 is a negative soft symbol: `0001000010110000001011110011001111010010000001110110`. The NRZ-M state before the marker is set by the previous frame, so either polarity occurs on any frame (1 683 changes in the 3 371 frames goesrecv decoded), whatever the carrier phase | — | derived from HRIT-SYNC-01 and HRIT-FEC-03/04/07; verified on `goes19-hrit-softbits-nominal` (task 079): distance 0 to the most common pattern of the decoded frames, at most 6 on all but one (12) | implementation only (verified on the recordings) |
| HRIT-FRAME-01 | `cadu_length` | 8192 bits = 1024 octets (marker 32 bits + `cvcdu` 8160 bits) | — | S1 §8.3.2.2; S2 | confirmed |
| HRIT-FRAME-02 | `cvcdu_length` | 1020 octets = 6 + 886 + 128 | octets | S1 Figure 8-4; S2 | confirmed |
| HRIT-RAND-01 | `pn_polynomial` | h(x) = x⁸ + x⁷ + x⁵ + x³ + 1 | — | S1 §8.3.2.2; S2 | confirmed |
| HRIT-RAND-02 | `pn_initial_state` | all ones; sequence repeats every 255 bits and begins `FF 48 0E C0 9A …` | — | S1 §8.3.2.2; S2 Appendix A (table of the 1020 octets) | confirmed |
| HRIT-RAND-03 | `pn_span` | all 8160 bits of the CVCDU; the marker is not randomized; the same 1020-octet pattern is applied to every frame (restarts at each frame) | — | S1 §8.3.2.2; S2 | confirmed |
| HRIT-RS-01 | `rs_n` / `rs_k` | 255 / 223 | symbols | S1 §8.3.1; S3 | confirmed |
| HRIT-RS-02 | `rs_parity_octets` | 32 per codeword, 128 per CVCDU | octets | S1 Figure 8-4; S2 | confirmed |
| HRIT-RS-03 | `rs_interleave_depth` | 4 | — | S3; S2 (`CReedSolomon(…, 4, …)`) | confirmed |
| HRIT-RS-04 | `rs_correctable_symbols` | 16 per codeword | symbols | S2 (`CReedSolomon(8,16,…)`) | confirmed |
| HRIT-RS-05 | `rs_first_consecutive_root` | 112 | — | S2 (`mo` = 112); S4 `reed_solomon.cc` | confirmed (S2); cross-checked (S4) |
| HRIT-RS-06 | `rs_root_spacing` | 11 | — | S2 (`poa` = 11); S4 | confirmed (S2); cross-checked (S4) |
| HRIT-RS-07 | `rs_bits_per_symbol` | 8 | bits | S2 | confirmed |
| HRIT-RS-08 | `rs_coverage` | codewords cover the whole 892 octets (6-octet header + 886 data); no virtual fill | — | S1 §8.3.1; S2 | confirmed |
| HRIT-RS-09 | `rs_field_polynomial`, `rs_symbol_basis` | field polynomial x⁸ + x⁷ + x² + x + 1 (`0x187`, the CCSDS primitive polynomial); symbols are the coordinates in the **dual basis** of `{1, γ, γ², …, γ⁷}`, `γ = α^117` (`z_i = Tr(x·γ^i)`, `z_0` in the most significant bit), converted to the conventional basis before decoding and back after. Any scale `α^c·γ^i` of that basis gives the same decoding (the code is linear) | — | S4 `reed_solomon.cc` (cites CCSDS 101.0-B-6 Annex A); basis derived by task 080 from the definition of a dual basis: of the 255 × 254 bases `α^c·(α^s)^i`, only `s = 117` gives codewords of the recordings with zero syndromes | implementation only (open item O3), verified on the recordings (task 080) |
| HRIT-RS-10 | `rs_interleave_order` | octet *j* of the 1020-octet CVCDU belongs to codeword *j mod 4*; within a codeword the first octet is the coefficient of the highest degree and the 32 parity octets come last, so the 892 data octets of the four codewords are the first 892 of the CVCDU | — | S4 `reed_solomon.cc` | implementation only (open item O3), verified on the recordings (task 080) |
| HRIT-LOCK-01 | `lock_policy` | locked while Reed-Solomon corrects the frame; a failure drops lock and the next frame searches again | — | S4 `packetizer.cc` | implementation only (the project adds SatDump's BER threshold 0.30 and 20-frame out-of-sync count, S5, as the lock indicator of tasks 079/080) |

`rs_*` rows 01–08 are the CCSDS (255,223) code with 16-error correction on interleave depth 4; two
values only are specific to this mission (first root 112, spacing 11), both given by S2.

## Transfer frames and virtual channels

The CVCDU after Reed-Solomon decoding is a VCDU: 6-octet primary header plus 886-octet data zone
(S1 §8.3.1, Figure 8-5).

| Id | Field | Size | Value or rule | Source | Status |
|---|---|---|---|---|---|
| HRIT-VCDU-01 | `vcdu_version` | 2 bits | 1 (CCSDS version-2 structure) | S1 §8.3.1 | confirmed |
| HRIT-VCDU-02 | `spacecraft_id` | 8 bits | mission specific; per satellite in the profiles (task 167) | S1 | confirmed (field); values are profile data |
| HRIT-VCDU-03 | `virtual_channel_id` | 6 bits | 0–62 data; **63 = fill VCDU, discarded** | S1 §8.3.1; S2 | confirmed |
| HRIT-VCDU-04 | `vcdu_counter` | 24 bits | counts VCDUs per virtual channel, modulo 16 777 216; a gap marks lost frames and aborts the packet in progress on that channel | S1 §8.3.1 (field); S4 `goeslrit` (abort) | confirmed (field); implementation only (abort) |
| HRIT-VCDU-05 | `replay_flag` | 1 bit | 0 = real time | S1 §8.3.1 | confirmed |
| HRIT-VCDU-06 | `signalling_spare` | 7 bits | spare; the recordings carry non-zero values, so it is not a validity check (D7) | S1 §8.3.1 | confirmed (field); divergent (D7) |
| HRIT-VCDU-07 | `vcdu_length` | — | 892 octets after Reed-Solomon (the output unit of `goesrecv`) | S1; S4 | confirmed |

### Virtual channels of the GOES-R HRIT broadcast

Current assignment (S3, "Updated 03/11/2026"). Product allocation changes without notice: the
**profiles** (task 167) own the live list and statuses; this table is for tests and defaults, and
the decoder must not drop a virtual channel it does not know.

| `virtual_channel_id` | Content (S3) | Format | Nominal repeat | Priority | Share of bandwidth |
|---|---|---|---|---|---|
| 0 | Administrative text | text | 60 min | 1 | 38 % |
| 1 | Mesoscale CMI (both scenes) | HRIT/LRIT image | 15 min | 12 | 87 % |
| 2, 7, 8, 9, 13, 14, 15 | CMI band 2, 7, 8, 9, 13, 14, 15 | HRIT/LRIT image | 30 min | 7, 6, 8, 9, 5, 10, 11 | 87 % |
| 16 | GOES-19 CMI band 13, 4 km (**GOES-18/West broadcast only**) | HRIT/LRIT image | 60 min | 17 | 87 % |
| 17 | GOES-18 CMI band 13, 4 km (**GOES-19/East broadcast only**) | HRIT/LRIT image | 60 min | 17 | 87 % |
| 20 | EMWIN high priority | text | continuous | 1 | 8 % |
| 21 | EMWIN graphics | GIF/JPEG | 15–60 min | 3 | 8 % |
| 22 | EMWIN low priority | text | continuous | 2 | 8 % |
| 24 | NHC maritime graphics | GIF/JPEG | variable | 14 | 87 % |
| 25 | GOES-E/W Level 2+ products | HRIT/LRIT | variable | 15 | 87 % |
| 32 | DCS data | DCS format | continuous | 4 | 5 % |
| 60 | Himawari-9 relay, 4 km (**GOES-18/West broadcast only**) | HRIT/LRIT image | 60 min | 16 | 87 % |

The table joins the two broadcasts. S3 marks channels 16 and 60 only in its column of the western satellite and
channel 17 only in that of the eastern one: each satellite relays band 13 of the other, and Himawari-9 comes through
GOES-18 only. Until task 344 this row said the opposite ("GOES-19/East only"); the correction agrees with the
administrative message of GOES-19 below and with the reception of task 344, where channels 16 and 60 never appeared.

Virtual channel 25 carries derived Level 2+ products, not CMI channels. Observed on 2026-11-14 22:00:20.8 UTC
(task 242): `OR_ABI-L2-ACHTF-M6_G19_…` (cloud top temperature, full disk, 5 424 × 5 424, 8 bits) and
`OR_ABI-L2-TPWF-M6_G19_…` (total precipitable water, 1 086 × 1 086), both with `Channel = N/A` in the ancillary
text: they have no channel ([LRIT-IMG-11](lrit.md#image-products)). The CMI images of channels 2, 7, 8, 9, 13, 14 and 15 come
on the virtual channels of the same numbers; the false-colour product of Goestools is not transmitted: it is composed
from channels 02 and 13 (Phase 10, tasks 103 to 105).

Row status: confirmed by S3. The shares are those printed by S3 and are bandwidth-class labels, not
a partition that sums to 100 %. The mapping of the virtual channel to the APID range is defined by
the standard (next section) and **does not** reproduce this list; the S3 list is the operational
assignment, the standard's `VCID = APID / 32` is the transport rule. Both are used (O4).

The broadcast's own administrative message, received on 2026-11-14 (task 210; its name dates it 2025-04-07),
lists for GOES-19: 0 (administrative text), 1, 2, 7, 8, 9, 13, 14, 15, 17, 20, 21, 22, 24, 25, **30 (DCS
administration)** and 32; it does not list 16 or 60 (the same message was on the air on 2026-12-23, task 344). Channel 30 is not in S3's table; like any channel, it is
stored when it appears.

**Images-only reception (task 255).** The plugin's table of channels that carry no image (`CHANNELS` of
`crates/swr-plugin-goes-hrit/src/selection.rs`) takes rows 0, 20, 21, 22 and 32 of this table, each verified on the
recordings ([inventory](goes-hrit-compatibility.md#virtual-channel-inventory)). When the station keeps none of their
kinds those channels are not reassembled; every other channel, 30 and the unknown ones included, is judged file by file
from the headers, never from the channel ([what is dropped](../modules/swr-plugin-goes-hrit.md#images-only-reception)).

## Packets

M_PDU and source packets (S1 §7 and §8.2).

| Id | Parameter | Value | Source | Status |
|---|---|---|---|---|
| HRIT-MPDU-01 | `mpdu_length` | 886 octets: 2-octet header + 884-octet packet zone | S1 §8.2.1; S2 | confirmed |
| HRIT-MPDU-02 | `mpdu_spare` | 5 bits, zero | S1 Figure 8-2 | confirmed |
| HRIT-MPDU-03 | `first_header_pointer` | 11 bits: offset in octets from the start of the packet zone to the first packet header; **2047** (all ones) when no packet header starts in the zone | S1 §8.2.1; S2 | confirmed |
| HRIT-MPDU-04 | `mpdu_packets_may_span` | packets span M_PDUs; the first and last packet in a zone need not be complete | S1 §8.2.1 | confirmed |
| HRIT-PKT-01 | `packet_header_length` | 6 octets | S1 §7.1 | confirmed |
| HRIT-PKT-02 | `packet_version` | 3 bits, 0 | S1 §7.1 | confirmed |
| HRIT-PKT-03 | `packet_type` | 1 bit, 0 | S1 §7.1 | confirmed |
| HRIT-PKT-04 | `secondary_header_flag` | 1 bit; 0 in the packet header description, but set to 1 on the **first** segment of a file by the transport layer (S1 §6.2.2) — treat it as informational, not as a validity check | S1 §6.2.2, §7.1 | confirmed (ambiguity noted, D4) |
| HRIT-PKT-05 | `apid` | 11 bits; **2047 = fill packet, discarded**; 0–2015 data | S1 §7.2.2, §8.2.3.2 | confirmed |
| HRIT-PKT-06 | `sequence_flags` | 2 bits: 3 = whole file, 1 = first segment, 0 = continuation, 2 = last segment | S1 §7.1; S2 | confirmed |
| HRIT-PKT-07 | `packet_sequence_counter` | 14 bits, modulo 16 384, per APID | S1 §7.1; S2 | confirmed |
| HRIT-PKT-08 | `packet_length` | 16 bits: user-data octets minus 1 (user data 1…8192 octets) | S1 §7.1; S2 | confirmed |
| HRIT-PKT-09 | `apid_virtual_channel_rule` | `virtual_channel_id = apid / 32` (integer); data APIDs 0–2015; priority `prio` 1 (lowest) … 63 maps to APID range `2016 − 32·prio … 2047 − 32·prio` | S1 §6.2.2, §7.2.2 | confirmed (the S3 list does not follow this rule, O4) |
| HRIT-PKT-10 | `fill_packet` | APID 2047, sequence flags 3, counter 0, as long as needed to complete an M_PDU; if fewer than 7 octets remain it fills the rest plus one more M_PDU; sent after a 3 s timeout | S1 §8.2.1–2 | confirmed |
| HRIT-PKT-11 | `fill_packet_boundary_variant` | a 6-octet fill packet at the end of a VCDU observed on GOES-16 is tolerated by Goestools | S4 `goeslrit` | implementation only (open item O5) |
| HRIT-XPORT-01 | `segment_crc` | CRC-16, polynomial x¹⁶ + x¹² + x⁵ + 1 (0x1021), initial value 0xFFFF, no reflection, no final xor, computed over the segment (user data **without** the 2 CRC octets) and carried in the last 2 octets of the packet user data (integers are most-significant-octet first, S1 appendix B.1) | S1 §6.2.2; S2 Appendix A (table-driven routine) | confirmed |
| HRIT-XPORT-02 | `segment_max_length` | 1…8190 octets of application data + 2 CRC octets; S1 says "blocks of 8190", S2 says NOAA uses variable-length segments | S1 §6.2.2; S2 | confirmed (D3) |
| HRIT-XPORT-03 | `transport_header` | 80 bits = 10 octets at the start of the **first** segment of a file: `file_counter` 16 bits (modulo 65 536, +1 per file), `tp_sdu_length` 64 bits (length of the file in **bits**, before compression) | S1 §6.2.2; S2 | confirmed |
| HRIT-XPORT-04 | `transport_filler` | 0…7 bits to octet-align the last octet | S1 §6.2.2 | confirmed |
| HRIT-XPORT-05 | `reassembly` | per APID, concatenate the user data (without CRC) of consecutive packets under control of the sequence flags; the result starts with the transport header and is the transport file; a bad CRC or a counter gap discards the file in progress for that APID | S1 §6.3.2, §6.3.3; S4 | confirmed (concatenation); implementation only (discard on error) |
| HRIT-XPORT-06 | `rice_per_packet` | a Rice-compressed image is compressed **per packet**: decompress each packet's application data before concatenating (see [lrit.md](lrit.md#compression)) | S2 | confirmed |

Goestools drops "the first 10 bytes of the first packet" and "the last 2 bytes of every packet": they
are exactly `transport_header` and `segment_crc` (closes open question 6 of the analysis).

## Downlink note

Informative. S3 gives 1694.1 MHz for both HRIT and the GOES-R EMWIN downlink (older GOES-N/O/P
services used 1691.0 MHz LRIT and 1692.7 MHz EMWIN, and S2 still mentions 1691 MHz); S3 warns that
older documents quote the previous frequencies for GOES-R. The value is to be re-verified at each
release; the receive frequency of a satellite is a profile value (task 167), with a user-set
offset for local-oscillator and Doppler differences, never a constant of the decoder.

## Divergences and open items

| Id | Item | Official text | Implementations | Adopted value and reason | Blocks |
|---|---|---|---|---|---|
| D1 | RRC roll-off | α = 0.3 (S3) | α = 0.5 (S4 `rrc.cc`, S5 `GOES.json`) | **0.3** as the designed default, configurable. The transmit filter is the official one; the implementations' matched filter has the same family but a different roll-off, which they tolerate at a small SNR cost. Task 078 measured the soft symbols of `goes19-hrit-iq-nominal` with both: Es/N0 estimate 2.92 dB with 0.3, 2.81 dB with 0.5 ([swr-plugin-goes-hrit](../modules/swr-plugin-goes-hrit.md#validation-with-the-reference-recordings)); task 080 measured the channel error rate after decoding: 2.380 % with 0.3, 2.522 % with 0.5 (marginal recording 4.194 % and 4.390 %), every frame decoded with both ([swr-plugin-goes-hrit](../modules/swr-plugin-goes-hrit.md#error-correction)). **0.3 is the default**; the row stays "divergent" because the sources differ | — |
| D2 | Center frequency | 1694.1 MHz (S3) | Goestools examples and S2 mention 1691 MHz | 1694.1 MHz (profile value) | 167 |
| D3 | Segment size | blocks of 8190 octets (S1) | variable segments, 1…8190 octets (S2) | accept any 1…8190 octets; never assume a fixed size | 082 |
| D4 | `secondary_header_flag` | 0 in the header description, 1 on the first segment (S1 §7.1 vs §6.2.2) | not checked | not used for validation | 082 |
| D5 | Document age | S1 is the CGMS global text; S2 describes the LRIT mission (293 883 symbols/s); no HRIT-era NOAA text was obtained | S4/S5 implement HRIT | rows taken from S2 apply to HRIT only where the layer is shared (CADU, PN, RS, CRC, transport); each such row says so | 077 |
| O1 | Symbol-rate tolerance and carrier offset limits | not stated in S3 | S4 limits `omega` to ±0.2 % and the carrier to `max_deviation` (config) | measure on recordings. Task 078 on GOES-19 (Airspy Mini, 2026-11-11): symbol rate within ±11 ppm of nominal (the resolution of the measurement), carrier offset +2.1 kHz. Defaults kept: timing bound ±0.2 %, carrier bound 120 kHz (configurable); the official tolerance stays open | — |
| O2 | Position of NRZ-M | not placed by S1/S2/S3 | after Viterbi (S4) | follow S4. Task 079: the coded marker on the recordings is the convolutional code of the NRZ-M-encoded marker (HRIT-SYNC-04), so NRZ-M encoding precedes the convolutional encoder on transmission and its decoding follows Viterbi on reception. **Confirmed end to end by task 080**: Viterbi, NRZ-M decoding, de-randomization and Reed-Solomon give goesrecv's VCDUs bit-exact | — |
| O3 | Dual basis, field polynomial, interleave order | CCSDS 101.0-B / 131.0-B not obtained | S4 (cites CCSDS 101.0-B-6 Annex A) | task 080 derives the conversion from the definition of a dual basis (HRIT-RS-09: no table copied) and validates it bit-exact against Goestools output on the same frames; the official text is still to be read when obtained, so the rows stay "implementation only" | — |
| O4 | Virtual channel numbering | S1: `vcid = apid / 32`; S3 lists `vcid` 0–60 | S4 filters by `vcid` | trust the VCDU header `virtual_channel_id`; do not derive it from the APID. Applied by task 081 (the demultiplexer reads the header field only); on the recording of task 077 the APIDs found are 641 and 642 on channel 20, 707 on 22 and 1025 on 32, all equal to `apid / 32` | 081 |
| O5 | 6-octet fill packet at a VCDU boundary | — | tolerated for GOES-16 (S4) | keep the tolerance as an option; check GOES-18/19 on recordings. Task 082: the packet layer trusts the first-header pointer at every boundary and counts a disagreement (`boundary_errors`); a fill packet cut by such a disagreement is counted as idle, not as a partial packet, which is the tolerance. GOES-19 (recording of task 077): 0 boundary errors and 27 fill packets on the 205 data VCDUs | 082, 077 |
| D7 | `signalling_spare` of the VCDU header (HRIT-VCDU-06) | spare (S1 §8.3.1) | not checked (S4) | not a validity check: every VCDU of the recording of task 077 carries 0x40 (data channels) or 0x43 (fill channel) in these 7 bits; their meaning is open (a later edition of the AOS structure may use them; not obtained). Observed by task 081 | — |
| O6 | Frame length stated by the operator | S3 does not state it | S1/S2: 8192-bit CADU | 8192 bits | — |
| O7 | Operational facts (live VC list, statuses, rates) change | S3 dated 03/11/2026 | — | profile data; re-verify at every release | 167 |

Each `Blocks` entry names the task that cannot close without resolving the item.

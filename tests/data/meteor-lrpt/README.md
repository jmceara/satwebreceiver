# Meteor-M LRPT reference data

Catalogue of the Meteor-M LRPT reference sets (format: [reference-data.md](../../../docs/development/reference-data.md);
protocol: [meteor-lrpt.md](../../../docs/protocols/meteor-lrpt.md)). Task 288.
`crates/app/tests/reference_data.rs` checks every manifest here; the external file is checked by
`ext_meteor_m2_lrpt_iq_72k_third_party_matches_its_manifest` (ignored by default, see the test's header).

## Sets

| Set | Content | Category | Origin | Redistribution | Tasks |
|---|---|---|---|---|---|
| [meteor-m2-lrpt-iq-72k-third-party](meteor-m2-lrpt-iq-72k-third-party/manifest.json) | 105 s of IQ (WAV, 16-bit I/Q, 187 500 S/s), QPSK 72 000 sym/s: the Meteor-M N2 mode, **not** the OQPSK of N2-3 and N2-4. Expected: sample count, symbol rate, frames valid and uncorrectable (task 289), image segments, line blocks and gaps (task 290); this project's decoder, no independent decoder run | nominal | third-party: `lar-tech/satellite-decoder` (TU Berlin), commit `1dfb732`, README "MIT" without a licence file, recorder unknown; used by decision of the project owner on 2026-11-22 | not-redistributable (external only) | 288, 289, 290 |

Obtaining the external file: download it from the `location` of the manifest into
`meteor-m2-lrpt-iq-72k-third-party/external/` (or `$SWR_REFERENCE_DATA/<set>/external/`). The test
checks its size and SHA-256. `tools/analyse-iq.py` measures its modulation (needs numpy). `tools/make-msumr-vectors.py` writes
the MSU-MR decompression vectors of task 290 (`crates/swr-plugin-meteor-lrpt/tests/common/msumr_vectors.rs`)
from libjpeg through Pillow: synthetic strips, no data of any set.

**Coverage gap:** no set yet of the mode the satellites use today (OQPSK 72k, N2-3 and N2-4). The set
above covers the stages after demodulation (synchronization, Viterbi, Reed-Solomon, packets, image
decompression). Task 289 verified that the Meteor-M N2 mode shares them except NRZ-M (not used by N2).

## Candidates searched on 2026-11-22

| Candidate | What it is | Licence | Verdict |
|---|---|---|---|
| Signal Identification Wiki, *LRPT* page, "I/Q Raw Recording" (a MEGA link) | IQ of an unstated satellite, mode and date | None stated | Not usable: no licence, no provenance |
| `lar-tech/satellite-decoder`, `data/meteor_m2_72k.wav` | See the set above | README "MIT" | **Used** (owner decision) |
| SatNOGS Network observations of 2026-11-22 (S3 of the protocol document) | Waterfalls, audio and decoded MSU-MR images | CC BY-SA 4.0 | No IQ is published, so no input; the images could become `reference` expectations of a matching recording only |
| Zenodo record 18674409, *METEOR M-2 LRPT Scintillation Estimates* | NetCDF scintillation estimates, 2024 | CC BY 4.0 | No IQ |
| A recording of the project's own station (SigMF, recorder of task 064) | IQ of a real pass of N2-3 or N2-4, OQPSK 72k | Chosen by the project owner | **Needed** for the current mode: needs a 137 MHz RHCP antenna (LRPT-RX-06), not installed on 2026-11-22 |

# Meteor-M LRPT reference data

Catalogue of the Meteor-M LRPT reference sets (format: [reference-data.md](../../../docs/development/reference-data.md);
protocol: [meteor-lrpt.md](../../../docs/protocols/meteor-lrpt.md)). Task 288.

## Sets

None yet. No recording of Meteor-M N2-3 or N2-4 that may be used under the project's licensing rules
([licensing.md](../../../docs/compliance/licensing.md)) was found on 2026-11-22. The search and the reason
for each candidate:

| Candidate | What it is | Licence | Verdict |
|---|---|---|---|
| Signal Identification Wiki, *LRPT* page, "I/Q Raw Recording" (a MEGA link) | IQ of an unstated satellite, mode and date | None stated | Not usable: no licence, no provenance |
| `lar-tech/satellite-decoder` (GitHub, TU Berlin student project), `data/meteor_m2_72k.wav`, 79 036 460 octets, added in commit `1dfb732bc65343a5a81e5c32bc77101d8ac1ffda` (2025-11-14) | IQ in a WAV container; the decoder of the project is QPSK, so most likely Meteor-M N2 (not transmitting any more) | README says "MIT License"; the repository has no licence file and does not state who recorded the file | Not used: origin unknown and not a supported satellite. Usable only by decision of the project owner (for the QPSK variant and the image stages); not downloaded |
| SatNOGS Network observations of 2026-11-22 (see S3 of the protocol document) | Waterfalls, audio and decoded MSU-MR images | CC BY-SA 4.0 | No IQ is published, so no input; the images could become `reference` expectations of a matching recording only |
| Zenodo record 18674409, *METEOR M-2 LRPT Scintillation Estimates* | NetCDF scintillation estimates, 2024 | CC BY 4.0 | No IQ |
| A recording of the project's own station (SigMF, recorder of task 064) | IQ of a real pass, any satellite and mode | Chosen by the project owner | **The way forward**: needs a 137 MHz RHCP antenna (LRPT-RX-06), not installed on 2026-11-22 |

A set is added here, with its manifest, checksums and licence, as soon as a recording exists; the test
`crates/app/tests/reference_data.rs` then checks it like the GOES HRIT sets.

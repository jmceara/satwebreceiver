# Protocols — index

Transmission protocols: modulation, frames, error correction, packets and file formats.

| Document | Purpose |
|---|---|
| [goes-hrit.md](goes-hrit.md) | GOES-R HRIT link layer: modulation, coding, synchronization, randomization, Reed-Solomon, VCDU, virtual channels, packets and transport, with source and status per parameter; divergences and open items (task 076) |
| [lrit.md](lrit.md) | LRIT/HRIT file format: header records and field tables, segmentation, Rice compression, product classification (task 076), the non-image, non-EMWIN product kinds and their encoding (task 169) |
| [goestools-analysis.md](goestools-analysis.md) | Study of Goestools (`goesrecv`, `goeslrit`, `goesproc`) and SatDump for GOES-R HRIT: algorithms, formats, flows, features, dependencies, and the decision per component (task 075) |
| [emwin.md](emwin.md) | EMWIN products in GOES-R HRIT: identification in the LRIT files, NWS file naming, product kinds, the ZIP container, with source and status per row; open items (task 084) |
| [weather-bulletins.md](weather-bulletins.md) | Weather bulletin structure and classification: WMO heading, AWIPS identifier, UGC, P-VTEC, polygon, headline, class table, retention keys, with source and status per rule and the results on the 847 real bulletins (task 216) |
| [goes-imagery-enhancements.md](goes-imagery-enhancements.md) | How Goestools, usradioguy.com and SatDump turn GOES-R channels into enhanced, coloured and composite images: gradients with their stops, false-colour tables, Level 2+ colour ranges, post-processing practices, SatDump ABI presets, and the license status of each asset (M6 reference, 2026-11-18) |
| [meteor-lrpt.md](meteor-lrpt.md) | Meteor-M LRPT: feasibility (satellites, status, Doppler, antenna, SDR, load), modulation, channel coding, packets and MSU-MR image format, per-satellite variation table, comparison with the `swr-decoder` stages, open items (task 288) |
| [goes-dcs.md](goes-dcs.md) | GOES DCS file of the HRIT broadcast (LRIT type 130, `DCSH`): file and block layout, DCP message and missed-message headers, BCD time, text form, damage handling, verification on real files (task 377) |
| [himawaricast.md](himawaricast.md) | HimawariCast: feasibility (status, coverage, transmitter and imager, receivers), DVB-S2 carrier and layers, transport stream, Fazzt datagrams, files, with source and status per row; open items (task 368) |
| [goes-hrit-compatibility.md](goes-hrit-compatibility.md) | Compatibility with Goestools (`goesrecv`, `goeslrit`, `goesproc`): results per validation class, compatibility matrix of the parity list, differences and their classification, virtual channel inventory, regression suite, real reception test status, release-notes input (task 086) |

Every parameter carries its source and verification date. Later protocols (GRB, GK-2A…) get their own document when they enter the roadmap.

Related: requirements in [../requirements/goes-hrit.md](../requirements/goes-hrit.md) and
[../requirements/plugins-satellites.md](../requirements/plugins-satellites.md).

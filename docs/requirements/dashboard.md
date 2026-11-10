# Requirements — dashboard and monitoring

The dashboard presents **real** information from the station. Estimates are not presented as
measurements without explicit identification. Information not yet available appears as unavailable.

## General information

System state; uptime; CPU; memory; temperature; storage; available space; operating system;
hardware model; software version.

## SDR information

Connected device; manufacturer; model; frequency; sample rate; gain; AGC; Bias-T; reception state;
SNR; RSSI (when available or calculated); signal quality; sample loss.

## Processing information

Selected satellite; active pipeline; processing rate; packets received; packets lost; decoding
errors; reconstructed files; images received; last reception.

## Progressive delivery

- Phase 2 (L013): initial dashboard with the general information the backend already provides.
- Phase 3 (L021–L023): monitoring of the system, CPU, memory, and storage.
- Phase 4 onward: SDR block. Phase 7 onward: processing block.

Blocks whose data does not exist yet appear with the `Not Implemented` state.

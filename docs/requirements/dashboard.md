# Requirements — dashboard and monitoring

The dashboard presents **real** information from the station. Estimates are not presented as
measurements without explicit identification. Information not yet available appears as unavailable.

## General information

System state; uptime; CPU; memory; temperature; storage; available space; operating system;
hardware model; software version.

## SDR information

Connected device; manufacturer; model; frequency; sample rate; gain; AGC; Bias-T; reception state;
SNR; RSSI (when available or calculated); signal quality; sample loss. The spectrum-based SNR, channel power and quality indicator of a selected band are served by `GET /api/v1/sdr/devices/{id}/signal-quality` (task 055; calculated estimates, never a hardware measurement).

## Processing information

Selected satellite; active pipeline; processing rate; packets received; packets lost; decoding
errors; reconstructed files; images received; last reception.

## Reception quality history

Owner decision of 2026-11-14 (task 217). Besides the current values, the station keeps a bounded
history of the reception quality and shows it as time-series charts in the Reception Quality module:
lock state, carrier frequency offset, Viterbi corrections, Reed-Solomon corrected and uncorrectable
frames, valid frames per second, packets lost per virtual channel, SNR when measured, sample loss
(tasks 226, 227). A live constellation of the demodulated symbols is shown when a pipeline offers it
(task 228). Every value keeps its provenance (measured, calculated, estimate).

Store (task 226): per-minute aggregates kept for `monitoring.qualityHistory.keepDays` days and served by
`GET /api/v1/quality/*`: [app.md](../modules/app.md#quality-history) (with the table that maps each item above to the
measurement the station publishes, and the items that are not published), [sizes](../operations/storage.md#reception-quality-history).

## Styles, charts and history

Owner decision of 2026-12-24 (tasks 405 to 417, [ADR-044](../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md)). The dashboard has
charts with controls (range from 15 minutes to 7 days, type, legend, zoom, comparison, pause) and cards that the operator adds, moves, resizes and
hides. Four styles are available and each operator chooses one: Widgets and story (the default), Clean analytics, Mission control and Signal chain. The choice
follows the user to every device; an administrator sets the default. It works on a computer, a tablet and a phone. Only real data is shown. The history of the
metrics stays in memory and is written to the SD card only after the configured interval.

## Progressive delivery

- Phase 2 (L013): initial dashboard with the general information the backend already provides.
- Phase 3 (L021–L023): monitoring of the system, CPU, memory, and storage.
- Phase 4 onward: SDR block. Phase 7 onward: processing block.

Blocks whose data does not exist yet appear with the `Not Implemented` state.

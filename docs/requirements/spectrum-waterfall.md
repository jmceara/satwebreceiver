# Requirements — Spectrum Analyzer and Waterfall

Spectrum analyzer integrated with the SDR.

## Spectrum Analyzer

Real-time spectrum; configurable FFT; Peak Hold; Average; frequency markers; bandwidth; center
frequency; gain adjustment; frequency adjustment; SNR measurement; peak identification; clipping
visualization.

Delivered by task 049: real-time spectrum, configurable FFT (size, window, update rate), center frequency,
frequency adjustment, bandwidth (span) and a clipping estimate. Task 051 adds Peak Hold (client-side maximum per bin with optional decay) and a list of the
strongest peaks (frequency and level). Task 052 adds Average on the receiver (block of N spectra or exponential, in linear power at full FFT resolution) and the noise floor estimate of every frame (frame format version 2). Task 053 adds frequency markers on the spectrum and the waterfall (two markers, readout, delta, marker to peak, named profile markers when a profile source exists). Task 054 adds the Gain card (controls generated from the capabilities, debounced commands, read-back, refusal display and a clipping suggestion). Task 055 adds the signal quality of a band selected between the markers or around the profile downlink: SNR, channel power, noise density and occupied bandwidth, calculated on the receiver from the averaged spectrum, with an indicator (none, weak, usable, good), published in the frames (format version 3) and in `GET /api/v1/sdr/devices/{id}/signal-quality`; always labelled a calculated estimate. Pending: a hardware RSSI (when a driver reports it), the constellation and MER (228), real-signal verification of the quality estimates, and a clipping indication from the receiver
itself (needs a field the device status does not have yet).

## Waterfall

Delivered by task 050: the visual history of the spectrum frames on the Spectrum Analyzer screen (the `/waterfall`
entry opens the same screen), bounded to 100 to 1000 rows; frequency scale aligned with the spectrum and time scale with
clock times; frequency zoom and time zoom over the rows received; dynamic range (lowest and highest level) and four
color maps; pause that keeps the history; rows per second never above the spectrum rate. Markers are shared with the spectrum (053);
recording of the waterfall to files (out of scope); a request for a narrower span from the server (the zoom is
client-side).

Task 276 (owner review of 2026-11-21, SDR# as the reference) draws both like a desktop SDR receiver: smoothed trace
(attack and decay, can be switched off) with a gradient fill, color schemes and custom colors, level scale moved
by drag, wheel or keys and fitted automatically, a waterfall that scrolls one line per frame from the first frame
(no stretching, empty lines in the first color, a receiver color map, levels that may follow the spectrum scale,
line height, 2 048 rows), a zoom shared by both plots, the options in a Display and a Receiver dialog, tuning by
dragging the plot or clicking the frequency scale when no reception uses the receiver, and, while one does, the
frequency locked, the reception and its satellite named and the gain live (ADR-029). The time zoom and the
history choice of task 050 were replaced by the line height and the fixed history.

## Performance

- The FFT is processed in the backend.
- The frontend receives only the data needed for visualization.
- Complete IQ samples are not transmitted continuously when that is not necessary.
- Configurable update limits.
- Preserve CPU and memory; the visualization is a lossy subscriber and never affects acquisition
  ([../architecture/data-flow.md](../architecture/data-flow.md)).

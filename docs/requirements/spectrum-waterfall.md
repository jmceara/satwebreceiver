# Requirements — Spectrum Analyzer and Waterfall

Spectrum analyzer integrated with the SDR.

## Spectrum Analyzer

Real-time spectrum; configurable FFT; Peak Hold; Average; frequency markers; bandwidth; center
frequency; gain adjustment; frequency adjustment; SNR measurement; peak identification; clipping
visualization.

Delivered by task 049: real-time spectrum, configurable FFT (size, window, update rate), center frequency,
frequency adjustment, bandwidth (span) and a clipping estimate. Pending: Peak Hold (051), Average (052), markers
(053), gain adjustment (054), SNR and peak identification (055), and a clipping indication from the receiver
itself (needs a field the device status does not have yet).

## Waterfall

Visual history of the spectrum; frequency scale; time scale; zoom; dynamic range adjustment; pause;
markers; update configuration.

## Performance

- The FFT is processed in the backend.
- The frontend receives only the data needed for visualization.
- Complete IQ samples are not transmitted continuously when that is not necessary.
- Configurable update limits.
- Preserve CPU and memory; the visualization is a lossy subscriber and never affects acquisition
  ([../architecture/data-flow.md](../architecture/data-flow.md)).

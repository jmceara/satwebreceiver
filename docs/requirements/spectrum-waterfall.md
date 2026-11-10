# Requirements — Spectrum Analyzer and Waterfall

Spectrum analyzer integrated with the SDR.

## Spectrum Analyzer

Real-time spectrum; configurable FFT; Peak Hold; Average; frequency markers; bandwidth; center
frequency; gain adjustment; frequency adjustment; SNR measurement; peak identification; clipping
visualization.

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

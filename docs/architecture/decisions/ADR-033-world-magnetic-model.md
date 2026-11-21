# ADR-033 — World Magnetic Model: the declination of the station and its download

- **Status:** Accepted — implemented on the owner's order of 2026-11-21 (review of the antenna alignment); the outbound
  request of decision 3, which extends ADR-030 decision 2, approved by the owner in chat the same day ("pode baixar sim os
  dados [...] e testar").
- **Date:** 2026-11-21
- **Related:** [ADR-030](ADR-030-orbital-data-sources-and-outbound-requests.md) (outbound requests, the HTTP client),
  tasks 111 (magnetic azimuth), 259 and 272 (phone alignment), [licensing.md](../../compliance/licensing.md),
  [swr-satellite.md](../../modules/swr-satellite.md#magnetic-declination).

## Context

The phone alignment turns the antenna by its compass, which reads the **magnetic** azimuth. Until now the station had
no magnetic model: the operator had to look up the declination and type it in the configuration or in the browser.
Without it the phone screen showed no target, and that is what the owner met in the field. The owner asked that the
station get the declination by itself from a public source, with a button to update it.

The World Magnetic Model (WMM) of NOAA/NCEI and the British Geological Survey is the standard model of the main field,
a work of the U.S. Government in the public domain. NOAA publishes its coefficients (`WMM.COF`, about 4 KiB) only inside
a zip archive; the current edition, WMM2025, is valid from 2025.0 to 2030.0.

## Decision

1. **The model is evaluated by the station.** `swr-satellite::magnetic` reads the coefficient file and computes the
   declination with the equations of the WMM technical report (WGS 84, Schmidt semi-normalized functions, linear secular
   variation). Nothing about the station leaves it: the alternative of asking a web calculator would send its location.
2. **The coefficients are not copied into the project.** The file is downloaded at run time and kept in
   `<data>/magnetic/WMM.COF`; a model past its validity is kept and reported but not used.
3. **One fixed address, only on request.** The update downloads `WMM_SOURCE_URL`
   (`https://www.ncei.noaa.gov/sites/default/files/2024-12/WMM2025COF.zip`) through the HTTP client of ADR-030, with
   its rules (no cookies, no credentials, fixed `User-Agent`, at most three redirects), a 60 s deadline and a 1 MiB
   limit, **only when an operator with `satellites.manage` presses "Update the magnetic model now"**. There is no
   schedule and no request at start. The page shows the address before the press. This is the one exception to
   "a request can only go to a configured address" (ADR-030 decision 2): the address is compiled in, not configured.
4. **Checked before it is kept.** The zip archive is read by the project's own code (central directory, stored or
   DEFLATE through `miniz_oxide`, already a dependency), the entry must read as a model, and it is written to a
   temporary name and renamed; a failed update keeps the previous model.
5. **Precedence.** The declination the operator entered in `antenna.pointing.magneticDeclinationDeg` wins; without it
   the pointing uses the model valid for the date, named `<model> (model)` as its source; without either there is no
   magnetic azimuth, as before.

## Consequences

- The phone screen has a target as soon as the model is updated once; the declination follows the place and the date.
- A new edition (WMM2030) needs a new address in the code: the constant is the only place to change.
- The evaluation is verified against closed forms of dipole and degree-2 fields and, with the real archive downloaded on
  2026-11-21, against the 100 official NOAA test values (all within 0.0050°; external-data test of
  [swr-satellite.md](../../modules/swr-satellite.md#magnetic-declination)).

## Alternatives considered

- **A configured address (`antenna.pointing.magneticModelSource`):** consistent with ADR-030, but one more option for a
  file that has one official source; it can be added if a mirror is ever needed.
- **Embedding the coefficients:** no network at all, but the file would be copied into the project and its edition
  would age with the release; the licensing record said a later task would decide.
- **A web calculator API:** needs an API key and sends the location of the station.

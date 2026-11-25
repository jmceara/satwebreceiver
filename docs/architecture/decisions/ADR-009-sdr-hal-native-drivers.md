# ADR-009 — SDR-HAL with native drivers and optional SoapySDR

- **Status:** Accepted on 2026-11-25 (task 045), for the devices measured; the evidence and what it does not cover are in *Decision after the campaign*
- **Date:** 2026-11-10 (proposed); 2026-11-25 (accepted)

## Context

Priority equipment: Airspy Mini, Airspy and RTL-SDR Blog V3 (PlutoSDR was listed until 2026-11-22, see
*Amendment*). The system cannot depend on
a vendor or model, needs fine control (Bias-T, per-stage gains, sample loss detection) and must
work on a Raspberry Pi 3.

## Proposed decision

- An **SDR-HAL** layer defines the single device contract
  ([../../requirements/sdr-hal.md](../../requirements/sdr-hal.md)); the rest of the system only knows
  that contract.
- **Native drivers** for the priority equipment: `libairspy` (Airspy and Airspy Mini),
  `librtlsdr` (RTL-SDR), through FFI.
- **SoapySDR** as an additional, optional driver for other devices.
- Each driver is a build *feature*, so that a platform without a given library keeps compiling and
  the missing support appears as `Unsupported`.
- An **IQ file** driver and a **simulated** driver implement the same contract, for tests without
  hardware.
- Each device reports real capabilities; a nonexistent feature is not simulated.

## Consequences

- Fewer layers and less overhead in the sample path; direct access to specific features.
- More integration and cross-compilation code per library.
- `librtlsdr` is GPL-2.0, which constrains the license of the binary ([ADR-007](ADR-007-project-license.md)).

## Alternatives considered

- SoapySDR only: a single integration path, but dependence on installed external modules, less
  control of specific features and one more layer in the critical path.

## To accept (as proposed)

Measure, with real hardware, sample loss and CPU usage of the native drivers and of SoapySDR on the
target platforms (batches L030–L036) and record the result here.

## Amendment (2026-11-22)

PlutoSDR support was removed on 2026-11-22 by decision of the project owner (no Bias-T); task 043 was withdrawn. The `plutosdr` driver identifier, the `driver-plutosdr` feature and the libiio dependency
leave the code; a PlutoSDR can still be reached through the optional SoapySDR driver.

## Decision after the campaign (2026-11-25)

Task 045 ran the common campaign ([testing.md](../../development/testing.md#hardware-campaign)) on the priority
devices that were available. Result files in [../../hardware/results/README.md](../../hardware/results/README.md);
the summary is in [../../hardware/sdr-overview.md](../../hardware/sdr-overview.md#campaign-results).

**Measured.**

- Airspy Mini, native `libairspy` driver, Raspberry Pi 4 (Linux ARM64, release build): 99.98–99.99 % of the nominal
  sample count at 3 and 6 MS/s in `cs16` and `cf32`, with no loss in the reads, in the library's counter and in the
  driver's counter, over 20 s runs (and over 10 to 60 min runs on Windows and on this board in earlier tasks); the
  process used 22–24 % of one core at 3 MS/s and 37–42 % at 6 MS/s, of which the driver's reading thread 1–5 %.
- RTL-SDR Blog V3, native `librtlsdr` driver, Windows x86_64: lossless up to 2.56 MS/s (the campaign counts the
  RTL2832U's own test counter, because the library reports no loss); above it the loss is real and is on the
  library side (99.2 % at 2.88 MS/s, 79.9 % at 3.0 MS/s, 99.3 % at 3.2 MS/s). That is the unit's limit, not
  something SoapySDR would remove: it uses the same library.
- Both drivers passed the contract suite on the unit (223 and 164 checks, no violation), the setting round trips,
  the retune while streaming, the Bias-T on and off while streaming and repeated connect and disconnect; an unplug
  while streaming ended the reader with `Disconnected` in milliseconds.

**Decision.** The three rules of the proposal stand and are accepted: native drivers for the priority equipment
(`libairspy`, `librtlsdr`) through isolated FFI, each a build feature reported `Unsupported` when absent;
SoapySDR as an optional additional driver for other devices; IQ file and simulated drivers on the same contract.
The "SoapySDR only" alternative stays rejected: the native drivers deliver the rates the project needs without
loss and with the fine control (Bias-T, per-stage gains, loss counters) the contract exposes. **SoapySDR is not
needed for any priority device.**

**Not covered by the evidence** (each stays declared as not tested, nothing is extrapolated):

- **Airspy (R0/R2)**: no unit was available; it shares the driver with the Mini but has no result.
- **Raspberry Pi 3 and Linux x86_64 with real hardware**: the Pi 3 did not answer, and the WSL cannot reach USB
  without administrator rights. The RTL-SDR was measured only on Windows. Platform validation is tasks 126–131.
- **SoapySDR performance**: its driver is task 161 and does not exist, so the proposal's measurement of the native
  drivers *against* SoapySDR was not possible. It is not needed to accept the decision (above); if task 161 wants the
  comparison it can run the same campaign on its driver and add its row.
- **The replug of a unit**: the Airspy Mini did not survive the soft replug used (see the Airspy record); detecting
  the unplug was measured, the return of the unit was not.

A result that contradicts this decision (a priority device that cannot be driven natively on a target platform)
reopens it by a new amendment.

# ADR-009 — SDR-HAL with native drivers and optional SoapySDR

- **Status:** Proposed — the final decision depends on compatibility and performance tests (Phase 4)
- **Date:** 2026-11-10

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

## To accept

Measure, with real hardware, sample loss and CPU usage of the native drivers and of SoapySDR on the
target platforms (batches L030–L036) and record the result here.

## Amendment (2026-11-22)

PlutoSDR support was removed on 2026-11-22 by decision of the project owner (no Bias-T); task 043 was withdrawn. The `plutosdr` driver identifier, the `driver-plutosdr` feature and the libiio dependency
leave the code; a PlutoSDR can still be reached through the optional SoapySDR driver.

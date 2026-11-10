# Testing policy

Initial version. Task 007 details the tools, the reference data format and the CI configuration.

## Principles

- Every feature is born with tests; tests are not left for the end.
- Every bug fix includes a regression test that reproduces the problem.
- Existing tests are not removed or disabled to make the build pass. Removal requires a
  justification recorded in the task.
- A feature is not done because it compiles.

## Test types (as applicable)

Unit, integration, end-to-end (E2E), regression, contract, property-based, fuzz, performance, stress
and security.

| Area | Emphasis |
|---|---|
| DSP blocks | Unit tests with synthetic signals; properties; performance |
| Decoders and packet parsers | Known vectors; fuzz (input comes from the air and is hostile by nature) |
| SDR-HAL | A single contract run against the simulated driver and the IQ file driver |
| Configuration | Validation, migration, atomic write, recovery from an invalid file |
| Web API | REST/WebSocket contract; authorization; limits |
| Frontend | Components; integration; E2E with Playwright; accessibility |

## Tools

- Rust: `cargo fmt`, `cargo clippy`, `cargo test`, `cargo audit`, `cargo deny`.
- Frontend: ESLint, TypeScript in strict mode, unit and component tests, Playwright (E2E).

## Hardware: two levels

**Level 1 — automated, no hardware (always runs in CI):** mocks, simulators, IQ files, reference
data, protocol tests and driver tests with a simulated interface.

**Level 2 — real hardware (manual, recorded execution):** Airspy, Airspy Mini, RTL-SDR Blog V3 and
PlutoSDR. These tests are marked separately (ignored by default and enabled by an explicit option)
and never block CI.

Physical compatibility is declared only after the corresponding level 2 test, with a record of
equipment, platform, date and result in `docs/hardware/`.

## Reference data

- IQ recordings make it possible to reproduce a reception for development, debugging, algorithm
  comparison, performance validation and regression. The system does not depend on real
  transmissions alone.
- Each data set has metadata (origin, satellite, frequency, sample rate, format, date) and expected
  results. Candidate metadata format: SigMF (to be decided in task 007).
- Small data sets (packets, frames, LRIT/HRIT files, expected images) stay in the repository under
  `tests/data/`. Large IQ recordings stay outside Git, with their location and checksum documented.
- For GOES HRIT, compare against reference results using: IQ files, known packets, LRIT/HRIT files,
  reconstructed images, error cases and incomplete transmissions.

## Continuous integration

Platform: GitHub Actions. Checks: formatting, lint, build, unit tests, applicable integration tests,
dependency verification, security audit and documentation verification (index links).

Matrix: Linux x86_64, Linux ARM64 and Windows x86_64. Support for a platform is not declared because
the code compiles on another one.

Every test report (in CI and in the "Execution log" of the tasks) distinguishes:

| Category | Meaning |
|---|---|
| Executed | It ran; report passed or failed |
| Not executed | It did not run; report the reason |
| Blocked | Depends on something unavailable |
| Requires real hardware | Level 2 test pending |

No change is approved with an unjustified failure in the mandatory tests.

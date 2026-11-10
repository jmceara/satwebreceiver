# ADR-007 — Main project license

- **Status:** Accepted
- **Date:** 2026-11-10 (proposal and validation by the project owner)

## Context

The license needs to be defined before incorporating third-party code. The project intends to study
and reuse Goestools and SatDump and to link to native SDR libraries. Licenses verified on
2026-11-10 in the official repositories:

| Component | License | Effect on the project |
|---|---|---|
| Goestools (`pietern/goestools`) | BSD-2-Clause | Permissive: can be ported keeping notice and attribution |
| SatDump | GPL-3.0 | Copyleft: derived code requires distribution under GPL-3.0 |
| librtlsdr (`osmocom/rtl-sdr`) | GPL-2.0 | Copyleft: linking to the binary requires a GPL-compatible license |
| libiio (PlutoSDR) | LGPL-2.1 | Dynamic linking allowed; keep the possibility of replacement |
| SoapySDR | BSL-1.0 | Permissive |
| libairspy (`airspy/airspyone_host`) | Not identified automatically | Confirm in the repository (task 009) |
| Reference theme (`fearp/laravel-fearp-theme`) | MIT (declared in `composer.json`) | Permissive; confirm holder and license file |

The `lxdengar/goestools` repository indicated as a reference is a fork of `pietern/goestools`, with
the same license.

## Decision

The project is licensed under **GPL-3.0-or-later**.

Reasons: the RTL-SDR driver (priority equipment) uses a GPL library and is linked to the binary,
which already requires a GPL-compatible license for distribution; GPL-3.0 is the only option that
allows porting or deriving code from SatDump; it is compatible with BSD-2-Clause, MIT, BSL-1.0 and
LGPL-2.1.

## Consequences

- Whoever distributes binaries must offer the corresponding source code.
- Own code cannot be relicensed as proprietary without removing or isolating the GPL parts.
- Third-party code can only be incorporated after task 009 is completed, which adds the `LICENSE`
  file, the SPDX headers and the third-party inventory.

## Alternatives considered

- **MIT or Apache-2.0:** would require deriving nothing from SatDump and isolating RTL-SDR support
  outside the distributed binary (separate process or optional component compiled by the user).
- **Proprietary:** same restrictions, stricter; makes the embedded RTL-SDR driver unfeasible.

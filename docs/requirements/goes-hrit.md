# Requirements — GOES-R HRIT

First complete pipeline of the system.

## Mandatory references

- Goestools: <https://github.com/lxdengar/goestools> (fork of <https://github.com/pietern/goestools>).
- SatDump: <https://github.com/SatDump/SatDump>.
- Official documentation of the GOES system.

Licenses and reuse conditions: [../compliance/licensing.md](../compliance/licensing.md).

## Compatibility goal

Incorporate the functionality of `goesrecv`, `goeslrit`, and `goesproc`. The user does not run
these programs separately.

## Features (progressive implementation, individually documented)

Reception; demodulation; synchronization; error correction; decoding; packet reconstruction;
LRIT/HRIT reconstruction; image processing; message processing; EMWIN processing; storage; recovery
of incomplete files, when possible.

## Strategy

Do not rewrite everything from scratch unnecessarily. First study Goestools and identify:
algorithms, formats, data structures, protocols, processing flows, features, and dependencies.

For each component, assess whether it will be: ported directly; reimplemented in Rust; integrated
through a native library; or replaced by a technically superior alternative. Replacements are
progressive.

## Validation

Compare against reference results. Tests with: IQ files, known packets, LRIT/HRIT files,
reconstructed images, error cases, and incomplete transmissions. The implementation is not
considered functional merely because it compiles.

## Satellites

- The code is not coupled to GOES-16: the GOES-R HRIT protocol is implemented generically.
- GOES-16, GOES-18, and GOES-19 have their own profiles.
- The operational status of each satellite is verified before defining reception settings.
- The architecture allows using different satellites according to transmission availability.

## Operational status (informative; re-verify before creating the profiles)

Survey of 2026-11-10 from public sources, without direct confirmation on the NOAA status page on
that date:

| Satellite | Role | Note |
|---|---|---|
| GOES-19 | GOES-East (operational since April 2025) | Transmits HRIT/EMWIN |
| GOES-18 | GOES-West | Transmits HRIT/EMWIN |
| GOES-16 | On-orbit spare | Do not treat as a transmission source without verifying |

Published HRIT/EMWIN link: 1694.1 MHz. Sources: OSPO/NOAA status page
(<https://www.ospo.noaa.gov/Operations/GOES/status.html>), NWS EMWIN page
(<https://www.weather.gov/emwin>), and the WMO OSCAR database. Modulation and frame parameters are
gathered in batch L066 from the official documentation and from Goestools.

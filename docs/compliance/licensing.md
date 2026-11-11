# Licensing strategy

## Status

The main license is **GPL-3.0-or-later**
([ADR-007](../architecture/decisions/ADR-007-project-license.md)). Until task 009 is completed
(`LICENSE` file, SPDX headers and third-party inventory), **no third-party code may be
incorporated**. Studying third-party code to understand algorithms, formats and protocols is
allowed.

## Procedure for reusing code

Before porting, adapting or copying any excerpt:

1. Identify the origin (repository, file, version or commit).
2. Identify the license of the file and of the project.
3. Verify compatibility with the project license.
4. Preserve the mandatory notices (copyright, license text).
5. Preserve the attributions.
6. Record the modifications made.
7. Record the distribution obligations.

The record goes into the third-party inventory and into the header of the file that received the
code. Do not copy code indiscriminately. Copyleft licenses are evaluated case by case.

The same verification applies to every new dependency (crate, frontend package, native library),
including its transitive dependencies; CI checks licenses automatically (`cargo deny`).

## Initial inventory of references

Licenses verified on 2026-11-10 in the official repositories. Reverify when incorporating.

| Project | License | Intended use | Notes |
|---|---|---|---|
| Goestools (`pietern/goestools`; fork `lxdengar/goestools`) | BSD-2-Clause | Main GOES HRIT reference; candidate for porting | Its dependencies have their own licenses, to be analyzed individually in batch L065 |
| SatDump (`SatDump/SatDump`) | GPL-3.0 | Reference for algorithms and pipelines | Derived code is only possible with the project under GPL-3.0 |
| librtlsdr (`osmocom/rtl-sdr`) | GPL-2.0 | RTL-SDR driver | Linked into the binary: it constrains the distribution license |
| libairspy (`airspy/airspyone_host`) | To be confirmed | Airspy and Airspy Mini drivers | License not identified automatically; read the files in the repository |
| libiio (`analogdevicesinc/libiio`) | LGPL-2.1 | PlutoSDR driver | Prefer dynamic linking |
| SoapySDR (`pothosware/SoapySDR`) | BSL-1.0 | Optional driver | Device modules have their own licenses |
| `fearp/laravel-fearp-theme` theme | MIT (declared) | Interface tokens and styles | Confirm the holder and the license text; keep the notice when porting |
| Sora, Manrope, JetBrains Mono fonts | OFL-1.1 (declared by the `@fontsource` packages) | Typography | Confirm against the upstream font repositories when incorporating (task 009) |

### Libraries

Rust crates and frontend packages are listed, with version and license, in
[../development/dependencies.md](../development/dependencies.md) (verified 2026-11-10). Summary:

| Group | Licenses | Notes |
|---|---|---|
| Rust crates (direct and transitive, 160 in the verification build) | MIT, Apache-2.0, Unlicense, Zlib, BSD-2-Clause, BSD-3-Clause, BSL-1.0, Unicode-3.0 | All compatible with GPL-3.0-or-later |
| SQLite (bundled by `rusqlite`) | Public domain | Compiled into the binary |
| Frontend runtime packages | MIT, ISC | Bundled into the embedded frontend |
| `@fontsource` font packages | OFL-1.1 | Fonts redistributed with the binary; keep the license text (task 009) |
| Frontend development tools | MIT, Apache-2.0 | Not distributed |

## Official documentation and data

Official documentation of the GOES system and orbital data are reference sources; when reproducing
tables or parameters, cite the source and the date.

## Open items (task 009)

- Addition of the `LICENSE` file.
- SPDX headers and third-party notices file.
- Confirmation of the licenses marked as "To be confirmed".
- Configuration of the automatic license check in CI.

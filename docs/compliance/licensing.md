# Licensing strategy

## Status

The main license is **GPL-3.0-or-later**
([ADR-007](../architecture/decisions/ADR-007-project-license.md)); the official text is in
[`LICENSE`](../../LICENSE) (identical to <https://www.gnu.org/licenses/gpl-3.0.txt>, checked on
2026-11-10). Third-party code may be incorporated only through the procedure below, with its row in
the [third-party inventory](third-party.md). Studying third-party code to understand algorithms,
formats and protocols is always allowed.

## Procedure for reusing code

Before porting, adapting or copying any excerpt:

1. Identify the origin (repository, file, version or commit).
2. Identify the license of the file and of the project.
3. Verify compatibility with the project license (accepted list below).
4. Preserve the mandatory notices (copyright, license text).
5. Preserve the attributions.
6. Record the modifications made.
7. Record the distribution obligations.

The record goes into the "Incorporated code" table of [third-party.md](third-party.md), into
[`THIRD-PARTY-NOTICES.md`](../../THIRD-PARTY-NOTICES.md) and into the header of the file that
received the code, below the SPDX line (example; the file path is illustrative):

```rust
// SPDX-License-Identifier: GPL-3.0-or-later
// Portions derived from goestools (https://github.com/pietern/goestools, commit <sha>,
// src/lrit/file.cc), Copyright (c) 2017, Pieter Noordhuis, BSD-2-Clause.
// Modifications: ported to Rust; see docs/compliance/third-party.md.
```

Do not copy code indiscriminately. Copyleft licenses are evaluated case by case. Questions of legal
interpretation are recorded as open items for the project owner, not resolved by assumption.

The same verification applies to every new dependency (crate, frontend package, native library),
including its transitive dependencies; CI checks crate licenses automatically (`cargo deny`).

## Accepted licenses

| Kind | Licenses | Where enforced |
|---|---|---|
| Crates and code (permissive) | MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib, Unlicense, BSL-1.0, Unicode-3.0, IJG (task 219: `jpeg-encoder`, accepted by the project owner on 2026-11-16; its acknowledgement is in `THIRD-PARTY-NOTICES.md`) | `deny.toml` |
| Fonts | OFL-1.1 | `deny.toml`, review |
| Copyleft compatible with GPL-3.0-or-later | GPL-3.0-or-later, GPL-2.0-or-later, LGPL-2.1-or-later, LGPL-3.0-or-later | Native libraries only, each recorded in [third-party.md](third-party.md); crates under them need an explicit `deny.toml` exception with the reason |
| Not accepted | GPL-2.0-only, proprietary, non-commercial, no license | — |
| Owner exception (2026-11-18) | Colour tables, curves, gradients and colour ranges for GOES-R imagery published without a license statement by the sources listed in [goes-imagery-enhancements.md](../protocols/goes-imagery-enhancements.md#credits) (wx-star.com, usradioguy.com, `creinemann/EMWIN-NON-CMIP-SCRIPTS-FOR-GOESTOOLS`). The tables of `share/usradioguy/` of `creinemann/goestools` (task 380) are not under the exception: the repository is BSD-2-Clause, so they are redistributed with its notice, and the owner also authorized their use with credit | Use authorized by the project owner on 2026-11-18, with credit to each source in the documentation, in `THIRD-PARTY-NOTICES.md` and in the metadata of each built-in table. This is a project decision, not a license granted by the authors: if an author objects, the asset is removed and replaced |

## Inventory

Licenses of references, native libraries and assets, verified in primary sources:
[third-party.md](third-party.md). Rust crates and frontend packages, with version and license:
[../development/dependencies.md](../development/dependencies.md). Summary:

| Group | Licenses | Notes |
|---|---|---|
| Goestools | BSD-2-Clause | Main GOES HRIT reference; candidate for porting |
| SatDump | GPL-3.0 | Reference for algorithms and pipelines; derived code fits the project license |
| SDR libraries | libairspy BSD-3-Clause, librtlsdr GPL-2.0-or-later, libiio LGPL-2.1-or-later, SoapySDR BSL-1.0 | Linked in Phase 4 |
| Rust crates (160 in the verification build, plus `sgp4` with `chrono`, and `ureq` with rustls, `ring`, `webpki-roots` and 10 small crates, since task 110, `jpeg-encoder` since task 219 and `image-webp` with `byteorder-lite` and `quick-error` since task 223, `gif` with `weezl` and `zune-jpeg` with `zune-core` since task 222, `tokio-rustls` and `rcgen` with `pem` and `yasna` since task 124, `jiff` with `jiff-core` and `jiff-tzdb` since task 313, `ab_glyph` with `ab_glyph_rasterizer`, `owned_ttf_parser` and `ttf-parser` since task 394) | MIT, Apache-2.0, Unlicense, Zlib, BSD-2-Clause, BSD-3-Clause, BSL-1.0, Unicode-3.0, IJG; since task 110 also ISC (`rustls-webpki`, `untrusted`, `ring` with Apache-2.0) and CDLA-Permissive-2.0 (the Mozilla roots of `webpki-roots`, a data license without copyleft) | All compatible |
| SQLite (bundled by `rusqlite`) | Public domain | Compiled into the binary |
| Frontend runtime packages | MIT, ISC | Bundled into the embedded frontend |
| Magnetic declination (task 111; World Magnetic Model since 2026-11-21, [ADR-033](../architecture/decisions/ADR-033-world-magnetic-model.md)) | The operator may enter it; otherwise the station evaluates the WMM, whose coefficient file (WMM2025, NOAA/NCEI and the British Geological Survey) it downloads at run time on the operator's request and keeps in its data directory. The evaluation code is the project's own, written from the published equations | The WMM is a work of the U.S. Government in the public domain (stated by NOAA/NCEI). Nothing of it is distributed with the project; the interface names NOAA/NCEI and the BGS as its publishers |
| Nighttime Microphysics recipe (task 253) | GPL-3.0 (SatDump) | Only the channel combination and the kelvin ranges of the SatDump preset are used (facts, as for the other SatDump presets); the difference merge is the project's own code, and the recipe credits SatDump |
| Bitmap font of the annotation band (task 248) | GPL-3.0-or-later | Drawn for the project (5 x 7 pixel glyphs written in `crates/swr-image-proc/src/font.rs`); no third-party font, no rasterizer, no new dependency |
| Fonts (Sora, Manrope, JetBrains Mono) | OFL-1.1 | License text shipped with the binary. Sora and JetBrains Mono are also embedded as TrueType files for the watermark (task 394, `crates/swr-image-proc/assets/fonts/`) |
| Reference theme `fearp/laravel-fearp-theme` | MIT (declared) | Holder recorded in [third-party.md](third-party.md#bundled-assets-frontend) |
| Frontend development tools | MIT, Apache-2.0 | Not distributed |

## Release artifacts

A distributed archive carries the project license, `THIRD-PARTY-NOTICES.md`, the license files of the
bundled libraries, of the Rust crates and of the runtime npm packages, and offers the sources of the
bundled libraries beside it ([release-artifacts.md](../development/release-artifacts.md)). The
revision in `BUILD-INFO` identifies the corresponding source of the program itself.

## Official documentation and data

Official documentation of the GOES system and orbital data are reference sources; when reproducing
tables or parameters, cite the source and the date.

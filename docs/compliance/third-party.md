# Third-party inventory

Every third-party component that the project incorporates, links or redistributes, with its
obligations. Strategy and procedure: [licensing.md](licensing.md). Notices shipped with the
software: [`THIRD-PARTY-NOTICES.md`](../../THIRD-PARTY-NOTICES.md). Rust crates and npm packages:
[../development/dependencies.md](../development/dependencies.md) (one row per package, checked by
`cargo deny` and `npm audit` in CI).

All licenses below were read in the primary source (license file or source header of the official
repository) on **2026-11-10**.

## Incorporated code

Code copied, ported or adapted into this repository. One row per origin; the receiving files also
carry the notice in their header.

| Origin (repository, file, commit) | License | Files in this project | Modifications | Task |
|---|---|---|---|---|
| `fearp/laravel-fearp-theme` in the `gerencia_eventos` repository, commit `a269c80` (2026-11-07): `resources/css/tokens.css`, `base.css`, `fonts.css`, `components/{buttons,card,form,switch,badge,alert,tabs,modal}.css` | MIT, Jonis Maurin Ceará (author of the package, per the project owner's statement of 2026-11-11) | `frontend/src/styles/tokens.css`, `fonts.css`, `base.css`, `components/*.css` (eight files) | Comments translated to English; `--acc-usp*`, `--on-usp`, `--sun`, `--tour-scrim` and the single-sign-on button removed (ADR-005); padding, margin, gap and radii mapped to the spacing and radius tokens (a few values moved to the nearest token, for example button padding 9/15 px to 8/16 px); knob shadow uses `--shadow`; icon and role colors use the `-fg` variants; Manrope loaded from `@fontsource-variable/manrope`, Sora and JetBrains Mono limited to the Latin subset; selectors kept, React components written for the project | 020 |
| `fearp/laravel-fearp-theme`, commit `a269c80`: `resources/css/layouts/shell.css`, `components/topbar.css` | MIT, Jonis Maurin Ceará | `frontend/src/styles/components/shell.css`, `topbar.css`, `page-header.css` | Comments translated; spacing mapped to tokens; menu area, drawer and collapsed width written for the React shell; skip link moved from `base.css`; breadcrumb as an ordered list with CSS separators; free area in the top bar | 021 |
| `fearp/laravel-fearp-theme`, commit `a269c80`: `resources/css/components/rail.css`, `rail-collapsed.css` | MIT, Jonis Maurin Ceará | `frontend/src/styles/components/rail.css` | Comments translated; spacing mapped to tokens; groups as buttons with `aria-expanded` instead of `<details>`; collapsed state driven by a shell class; account block, sign out, unread badge, hover tooltip script and the `--sun` icon color removed | 022 |
| `fearp/laravel-fearp-theme`, commit `a269c80`: `resources/css/components/toast.css`, and the `.empty-state` rules of `components/misc.css` | MIT, Jonis Maurin Ceará | `frontend/src/styles/components/toast.css`, `empty-state.css` | Comments translated; spacing mapped to tokens; icon colors use the `-fg` variants; roles extended to four with an attention stripe; live-region groups and a dismiss button added; empty-state text and action elements added | 026 |
| `fearp/laravel-fearp-theme`, commit `a269c80`: `resources/css/components/stat.css` | MIT, Jonis Maurin Ceará | `frontend/src/styles/components/stat.css` | Comments translated; spacing mapped to tokens; the delta and icon variants removed (not used); value size reduced to 24 px with a compact size; breakpoints 1040 px (two columns) and 640 px (one column) | 023 |

The React components, tests and the theme function are original to this project, as is `feedback.css`.

## Protocols studied

Network protocols implemented from a reading of other projects' sources, with nothing copied: the
layout is restated as interface facts in the device document
([licensing.md](licensing.md#procedure-for-reusing-code)).

| Protocol | Sources read | License of the sources | Document | Task |
|---|---|---|---|---|
| rtl_tcp | osmocom `rtl-sdr` and RTL-SDR Blog `rtl-sdr-blog`: `src/rtl_tcp.c`, `src/librtlsdr.c`, `include/rtl-sdr.h` (2026-11-21) | GPL-2.0-or-later | [rtl-tcp.md](../hardware/rtl-tcp.md#protocol) | 281 |
| SpyServer 2.0.1700 (server closed source) | SDR++ `source_modules/spyserver_source/src/spyserver_protocol.h`, `spyserver_client.cpp` (2026-11-21, 2026-11-22); gr-osmosdr `spyserver` and SDRangel `remotetcpinput` named by ADR-034 | GPL-3.0 (SDR++, SDRangel; gr-osmosdr not re-read) | [spyserver.md](../hardware/spyserver.md#protocol) | 282 |

## Native libraries (linked, Phase 4)

| Component | Source verified | License | Linking | Distribution obligations |
|---|---|---|---|---|
| libairspy (`airspy/airspyone_host`, `libairspy/`) | Header of `libairspy/src/airspy.c`; the repository has no license file | BSD-3-Clause (third clause names "AirSpy") | Dynamic (task 041): the distribution package on Linux, the official Windows build v1.0.10 on Windows ([airspy.md](../hardware/airspy.md#library)). No source copied: bindings hand-written from `airspy.h` | Reproduce copyright notices, conditions and disclaimer in the documentation; do not use the AirSpy name to promote the product. The Windows build also contains `libusb-1.0.dll` and `pthreadVC2.dll`, used at run time only and not shipped by any task yet: their licenses are verified by the packaging task (139) before they are distributed |
| librtlsdr, RTL-SDR Blog variant (`rtlsdrblog/rtl-sdr-blog`, release V1.4.0; a fork of `osmocom/rtl-sdr`) | Headers of `src/librtlsdr.c` and `src/tuner_r82xx.c`, repository `COPYING` (GPL-2.0), read 2026-11-14 (task 040) | GPL-2.0-or-later | Dynamic (task 040): the release's Windows build (`Release.zip`, pinned by SHA-256) on Windows, the release tag built with CMake on Linux ([rtl-sdr.md](../hardware/rtl-sdr.md#library)). No source copied: bindings hand-written from `rtl-sdr.h` | Combined work distributed under GPL-3.0-or-later; offer the corresponding source of the library when it is shipped. The Windows `rtlsdr.dll` links libusb (LGPL-2.1-or-later) in, and the archive also holds `pthreadVC2.dll` and `msvcr100.dll`: used at run time only and not shipped by any task yet; their licenses are verified by the packaging task (139) before they are distributed |
| libiio (`analogdevicesinc/libiio`) | `README.md` | Library LGPL-2.1-or-later; tools GPL-2.0-or-later (not used) | Dynamic preferred | Keep the library replaceable; reproduce the notice; offer its source when shipped |
| SoapySDR (`pothosware/SoapySDR`), optional | `LICENSE_1_0.txt` of the tag `soapy-sdr-0.8.1`, read 2026-12-23 (task 161) | BSL-1.0 | Dynamic (task 161): the distribution package on Linux ([soapysdr.md](../hardware/soapysdr.md#library)). No source copied: bindings hand-written from the public C headers | None for binaries; the license text accompanies a distributed source or development package. Device modules are plugins the operator installs, loaded by the library at run time; none is linked or shipped, and each has its own license, checked by the packaging tasks (139, 140) if one is ever shipped |
| SQLite (bundled by `rusqlite`) | Recorded in task 003, not re-read | Public domain | Static | None |

### Libraries shipped in the release artifacts (task 136)

The Linux archive of [release-artifacts.md](../development/release-artifacts.md) bundles, built from
unmodified sources pinned by SHA-256 in `scripts/build-linux.sh`: libusb 1.0.29 (LGPL-2.1-or-later),
libairspy of `airspyone_host` v1.0.10 (BSD-3-Clause, its file is `libairspy/LICENSE.md`) and
librtlsdr of `rtl-sdr-blog` V1.4.0 (GPL-2.0-or-later, commit `aed0ea19f3a2`). Their license texts are
in `licenses/native/`, their sources are published beside the archive
(`-library-sources.tar.gz`), and they are linked dynamically, so they can be replaced.

The Windows archive (task 137) bundles the same three libraries, compiled with MSVC, and
**pthreads4w** 3.0.0 (`pthreadVC3.dll`, Apache-2.0, `LICENSE` and `NOTICE` of the SourceForge release,
read 2026-12-24), which libairspy needs on Windows. None of the official Windows builds, and no
Microsoft runtime, is shipped. The sources are beside the archive (`-library-sources.zip`).

## Optional external program: ffmpeg (task 222)

The MP4 export of the animation module (task 222) runs an `ffmpeg` executable that the **operator installs and names** in
the configuration (`images.animationFfmpegPath`). It is not part of this project, is **not distributed** with it and is
not linked: it is started as a **separate process** with a fixed argument vector (no shell), the frames written to its
standard input and the video read back from a file, so no code of it is incorporated and no license obligation of
`ffmpeg` passes to this software. The license of the program is the one of the build the operator chose (LGPL-2.1-or-later
or GPL-2.0-or-later, and GPL-3.0 where the build includes `libx264`); that is the operator's relationship with the
distributor of that build, and a station that never names a program has none. The way to install it per platform is in
[../operations/animation-export.md](../operations/animation-export.md). Without a working program MP4 is `Unsupported`
with the reason, never simulated.

## False colour tables (task 105)

Binary data of `crates/swr-image-proc/data/` made by `tools/generate_false_colour.py` (alpha dropped, nothing else changed;
the SHA-256 of every source PNG is printed by the script). Credit in `false_colour::Entry` and `THIRD-PARTY-NOTICES.md`.

| Data | Source | Author | License found | Status |
|---|---|---|---|---|
| `table_wxstar.rgb`, `curve_wxstar.bin` | Goestools `share/wxstar` (`wxstar_goes16_lut.png`, `wxstar_goes16_ch02_curve.png`) | Harry Dove-Robinson | No license file in `hdoverobinson/wx-star_false-color`; shipped by Goestools and SatDump | Owner exception of 2026-11-18, with credit |
| `table_wxstar_sat20.rgb` | `wx-star.com_GOES-R_ABI_False-Color-LUT_sat20.png` of the same repository | Harry Dove-Robinson | As above | As above |
| `strip_split_difference.rgb` | SatDump `resources/lut/cal/abi_split_difference.png` | SatDump contributors | GPL-3.0 | Compatible with GPL-3.0-or-later; the 256 colours of the first row copied |
| `table_usradioguy.rgb`, `curve_usradioguy.bin` | SatDump `resources/lut/goes/abi/usradioguycustomlut.png`; `usradioguy_goes16_ch02_curve.png` from usradioguy.com | Carl Reinemann | No license statement | Owner exception of 2026-11-18, with credit |

## USRadioguy edition of Goestools (task 380)

Binary data of `crates/swr-image-proc/data/`, decoded from the PNG files of `share/usradioguy/` of <https://github.com/creinemann/goestools>
(Carl Reinemann, the USRadioguy edition; commit `fa5f2b73017d98d1c7e4fe1d7a74a3c4f8ab4f18`, read on 2026-12-23) with nothing else changed.
The repository is licensed BSD-2-Clause, Copyright (c) 2017, Pieter Noordhuis; the PNG files carry no licence of their own, so the
notice is that of the repository (reproduced in [THIRD-PARTY-NOTICES.md](../../THIRD-PARTY-NOTICES.md)), plus the authorization of the
project owner. The SHA-256 of every PNG and of its decoded octets, the layout and the use of each file:
[goes-imagery-enhancements.md](../protocols/goes-imagery-enhancements.md#the-usradioguy-edition-of-goestools-task-380). Credit in
`false_colour::Entry` and in `catalog` (shown in the *False colour tables (2-D)* list, with the link to the repository, and in the
overview of each rule), in the user guides and in the notices.

| Data | Source file | Author | License found | Status |
|---|---|---|---|---|
| `table_usradioguy_night.rgb` | `usradioguy_night_lut.png` | Carl Reinemann; Pieter Noordhuis (Goestools) | BSD-2-Clause (repository) | Used with the notice of the repository and the owner's authorization, credited |
| `table_usradioguy_natural.rgb` | `usradioguy_natural_lut.png` | As above | As above | As above |
| `table_himawari9.rgb`, `table_himawari9_night.rgb` | `himawari9_lut.png`, `himawari9_night_lut.png` | As above | As above | As above |
| `curve_himawari9_vs.bin`, `curve_himawari9_ir.bin` | `himawari9_vs_curve.png`, `himawari9_ir_curve.png` | As above | As above | As above |
| `table_usradioguy.rgb`, `curve_usradioguy.bin` (task 105) | `usradioguy_lut.png`, `usradioguy_ch02_curve.png`: the same octets | As above | BSD-2-Clause (repository) | Already listed above; the lookup table `usradioguy-ch02` of the catalog is the curve file again |

## USRG GeoColor and GeoFusion (task 381)

The method and the constants come from `src/goesproc/geocolor.cc` of the same repository (commit `fa5f2b73017d58b1ce1dc19ccecc0cb4e45861d1`,
read on 2026-12-23); the code was written for the project. Sources of the data, downloaded on 2026-12-23 and 2026-12-24, checked by
SHA-256 in `scripts/build-geocolor-assets.py` (the source files are not kept in the repository):

| Data | Source | Author | License found | Status |
|---|---|---|---|---|
| Method and constants (`geocolor.rs`, `geofusion.rs`) | `src/goesproc/geocolor.cc` | Carl Reinemann; Pieter Noordhuis (Goestools) | BSD-2-Clause (repository) | Design read, no code copied; credited in the products, the recipes and the notices |
| `colours_himawari9_geofusion.rgb` (768 octets, SHA-256 `d385b39cc68fc7cb3f9b88832cb5f260e7684a3f1f45d16cddada65aca2a72ce`) | `himawari9_geofusion_table.png` (258 octets, SHA-256 `82c6c466672acd0431d9d8092f65d29301fe8f513ad474d2b4531e3172e13e8d`), decoded unchanged | As above | As above | Used with the notice of the repository, credited |
| `geocolor/tint_01.jpg` to `tint_12.jpg` (4 183 366 octets) | Blue Marble Next Generation, `world.2004MM.3x5400x2700.jpg`, <https://visibleearth.nasa.gov/collection/1484/blue-marble> | Reto Stockli, NASA Earth Observatory (NASA Goddard Space Flight Center) | Public domain: NASA imagery is not copyrighted and asks for the credit (<https://www.nasa.gov/nasa-brand-center/images-and-media/>). NASA does not endorse this project | Modified (water removed, land carried over the coast, reduced), credited |
| `geocolor/land_mask.swrmask` (213 348 octets) | Natural Earth, *Admin 0 - Countries* with lakes, 5.1.1: the file listed under [Map data](#map-data-task-246) | Tom Patterson, Nathaniel Vaughn Kelso and the Natural Earth contributors | Public domain | Used, credited |

The set, its sizes and the choice to ship it:
[goes-imagery-enhancements.md](../protocols/goes-imagery-enhancements.md#usrg-geocolor-and-usrg-geofusion-task-381).

## Map data (task 246)

The map lines of `swr-image-proc` (`crates/swr-image-proc/data/map_lines.swrmap`, 309 114 octets), made by `crates/swr-image-proc/tools/generate_map_data.py` from two Natural Earth shapefiles downloaded on 2026-11-19 from the
official CDN (`https://naciscdn.org/naturalearth/50m/cultural/`, with the permission of the project owner): `ne_50m_admin_0_countries_lakes.zip` (817 467 octets, SHA-256 `ae7b7424af667f980e730dbcdc6bc776398e04904a616b0c0dd33558c06be13d`) and
`ne_50m_admin_1_states_provinces_lakes.zip` (921 268 octets, SHA-256 `2506a9fad6b5de40d6fe096e341d32ced112d58ac5dd3eb85b907bb16942e6bc`), version 5.1.1, scale 1:50 000 000. Only the geometry was read.

| Data | Source | Author | License found | Status |
|---|---|---|---|---|
| `map_lines.swrmap` (borders, coastlines, lakes; state and province lines) | Natural Earth, *Admin 0 - Countries* and *Admin 1 - States, Provinces* with lakes, version 5.1.1 | Tom Patterson, Nathaniel Vaughn Kelso and the Natural Earth contributors | Public domain (terms of use, <https://www.naturalearthdata.com/about/terms-of-use/>: no permission is needed and crediting is not required) | Used; credited in the interface (`MAP_CREDIT`) and in `THIRD-PARTY-NOTICES.md` |

The data is 309 KB in the binary and about 3.7 MB decoded on first use, a size that fits every hardware profile; no new dependency was added (the decoder and the drawing are written for the project, [standards.md](../development/standards.md#dependencies)). The source files were not kept in the repository.

## Cities and world map of the Simple mode (task 440)

Both are in `frontend/src/simple/first-run/` and work without internet.

| Data | Source | Author | License found | Status |
|---|---|---|---|---|
| `cityList.ts` (327 cities: country, name in Portuguese and English, coordinates in hundredths of a degree) | Written for the project from common knowledge. 124 of them were compared with `zone1970.tab` of the IANA time zone database (public domain), all within 40 km apart from namesakes; nothing was copied from it | The project | GPL-3.0-or-later, as the project | Used |
| `world.webp` (105 506 octets, SHA-256 `fdd198f6e94d44393ef1d9e6c0fce515a15b41f842d1270b08af5e71b951c0d9`), the picture of the approved mockup | Blue Marble Next Generation, January (`tint_01.jpg` above), lightened, with one colour for the sea and the borders of Natural Earth | Reto Stockli, NASA Earth Observatory; the Natural Earth contributors | Public domain. NASA does not endorse this project | Modified, credited |

## Orbital data (task 110)

| Item | Source | License or terms found | Status |
|---|---|---|---|
| Orbital elements (TLE and OMM) | **Not shipped.** The station fetches them at run time, only when the operator turns `antenna.orbitalData.enabled` on, from the URLs of the configured sources; the documented default is CelesTrak (<https://celestrak.org/NORAD/documentation/gp-data-formats.php>) | The terms of the source apply to the operator's use; this project redistributes no orbital data and keeps nothing but the elements the operator's own station fetched or uploaded. The CelesTrak terms were **not read** by this task | Used at run time by the operator's choice; the owner is asked to read the terms of the default source before the release |
| SGP4 verification vectors (five states of satellite 00005, four of 24208, three of 26900, three of 08195) in `crates/swr-satellite/src/orbit/propagate.rs` | "Revisiting Spacetrack Report #3" (D. Vallado, P. Crawford, R. Hujsak, T.S. Kelso, AIAA 2006-6753), files `SGP4-VER.TLE` and `tcppver.out`, as repeated in the test suite of the `sgp4` crate 2.4.0 (MIT) read on 2026-11-19 | Published numerical results (facts, not creative expression), cited in the test | Used in tests only |
| Mozilla root certificates (`webpki-roots` 1.0.12, compiled into the binary by `ureq`'s `rustls` feature) | <https://github.com/rustls/webpki-roots> | CDLA-Permissive-2.0 (a permissive data license: use, modify and share the data, keep the license text when sharing it) | Linked; the license text goes with the binary notices (task 139) |
| `ring` 0.17.14, `rustls` 0.23.46, `rustls-webpki` 0.103.17 | The TLS stack of `ureq` and, since task 319, of the SMTP client of the alerts | Apache-2.0 AND ISC, Apache-2.0 OR ISC OR MIT, ISC | Linked; notices by task 139 |

## Time zones (task 313)

| Item | Source | License found | Status |
|---|---|---|---|
| `jiff` 1.0.1, `jiff-core` 1.0.1 | <https://github.com/BurntSushi/jiff> | Unlicense OR MIT | Linked; notices by task 139 |
| `jiff-tzdb` 0.1.8: the IANA time zone database 2026c, compiled into the binary | The same repository; data of <https://www.iana.org/time-zones> | Unlicense OR MIT; the IANA data is in the public domain | Linked; notices by task 139 |

## Native HTTPS (task 124)

| Item | Source | License found | Status |
|---|---|---|---|
| `tokio-rustls` 0.26.6, `rcgen` 0.14.10, `pem` 4.0.0, `yasna` 0.6.0 | <https://github.com/rustls/tokio-rustls>, <https://github.com/rustls/rcgen>, crates.io | MIT OR Apache-2.0 (`pem`: MIT; `yasna`: MIT OR Apache-2.0), read in `cargo metadata` on 2026-11-20 | Linked in `swr-api`; notices by task 139. The TLS stack (`rustls`, `ring`) is the one of the orbital data client above |
| The certificate authority and server certificate of `network.https` `generated` | Created on the operator's computer at run time | Not third-party material: nothing is shipped or downloaded | Kept in `<dataDir>/tls/` |

## Image enhancement tables (task 103)

The built-in lookup tables, colour maps and gradients of `swr-image-proc` ([../modules/swr-image-proc.md](../modules/swr-image-proc.md#tables-task-103)).
They are **data** (numbers), not code; each carries its credit in its metadata (`catalog::Credit`), shown next to the preset
in the interface. Sources consulted on 2026-11-18 ([goes-imagery-enhancements.md](../protocols/goes-imagery-enhancements.md#credits));
the SatDump licence was read in `LICENSE` of the repository, the matplotlib colour maps are published as CC0 by their authors.

| Table (identifiers) | Source | Author | License found | Status |
|---|---|---|---|---|
| `goestools-ch07`, `goestools-wv`, `goestools-ir` | `goesproc-goesr.conf` of Goestools, as edited by usradioguy.com (kept in `goes_config_samples/`) | Pieter Noordhuis (Goestools); edition by Carl Reinemann | BSD-2-Clause (Goestools); the edited file has no license statement | Stops used unchanged, with credit (owner exception for the edited file) |
| `ssec-cira-ch13` | usradioguy.com, *Custom Color Lookup Table* | Carl Reinemann | No license statement | Stops used unchanged, with credit (owner exception) |
| `satdump-ir`, `satdump-ir-transparent`, `satdump-wv`, `satdump-shortwave`, `satdump-shortwave-transparent` | SatDump `resources/lut/cal/abi_ir_11-15.png`, `abi_ir_11-15_transparent.png`, `abi_wv_8-10.png`, `abi_ir_7.png`, `abi_ir_7_transparent.png` and the ranges of `resources/instrument_cfgs/abi.json` | SatDump contributors | GPL-3.0 | Compatible with GPL-3.0-or-later; the 256 colours of each strip copied into `tables.rs` with this notice |
| `l2-sst`, `l2-lst`, `l2-dsi-cape`, `l2-tpw`, `l2-rrqpe`, `l2-acht`, `l2-acha` | `GOESnoncmip.conf` of `creinemann/EMWIN-NON-CMIP-SCRIPTS-FOR-GOESTOOLS` | Carl Reinemann; scripts by Taylor Bates | No license statement (repository without a license file) | Stops used unchanged, with credit (owner exception) |
| `viridis`, `magma`, `inferno`, `plasma` | matplotlib `lib/matplotlib/_cm_listed.py` | Nathaniel J. Smith, Stefan van der Walt, Eric Firing | CC0-1.0 (the colour maps) | The 256-entry tables copied; no obligation, credit given |
| `identity`, `inverted`, `s-curve`, `cold-tops`, `grayscale`, `grayscale-inverted`, `thermal` | The project | The SatWebReceiver authors | GPL-3.0-or-later | A few control points each, defined here |

The owner exception is a project decision, not a license granted by the authors ([licensing.md](licensing.md)): if an author
objects, the table is removed and replaced by one of the project's own. The numbers are generated from the sources by
`crates/swr-image-proc/tools/generate_tables.py`; the fixture of the test against Goestools is the owner's own station output
(NOAA GOES data, relayed through Goestools). No SatDump or Goestools **code** is incorporated.

## Bundled assets (frontend)

| Component | Source verified | License | Copyright | Obligations |
|---|---|---|---|---|
| Sora font | `google/fonts`, `ofl/sora/OFL.txt` | OFL-1.1 | 2019 The Sora Project Authors (`sora-xor/sora-font`) | Ship the copyright and license text; do not sell the font by itself; a modified font must not use a reserved font name |
| Manrope font | `google/fonts`, `ofl/manrope/OFL.txt` | OFL-1.1 | 2018 The Manrope Project Authors (`googlefonts/manrope`) | Same |
| JetBrains Mono font | `JetBrains/JetBrainsMono`, `OFL.txt` | OFL-1.1 | 2020 The JetBrains Mono Project Authors | Same |
| Visual tokens and styles of `fearp/laravel-fearp-theme` (in the `gerencia_eventos` repository) | Package `composer.json` (commit `a269c80`, 2026-11-07); no license file and no copyright line in the package | MIT (declared in `composer.json`) | Jonis Maurin Ceará, author of the package, per the project owner's statement of 2026-11-11 | Reproduce the MIT notice with this holder when porting |

Fonts reach the build through the `@fontsource` packages (`@fontsource-variable/manrope` for Manrope), which repackage the same OFL files. The watermark (task 394) embeds Sora and JetBrains Mono, taken from the same packages and only converted from WOFF to TrueType; neither has a reserved font name. Their notices, with those of React and Lucide, are in [THIRD-PARTY-NOTICES.md](../../THIRD-PARTY-NOTICES.md).

## Survey: dependencies of the reference projects for GOES HRIT

A survey of licenses, not of code: it says what each reference project relies on for the GOES HRIT
chain and under which license, so that porting decisions (task 075 onward) start from facts.

### Goestools (`pietern/goestools`, BSD-2-Clause, copyright 2017 Pieter Noordhuis)

| Dependency | How it enters | Used for | License |
|---|---|---|---|
| libcorrect (`pietern/libcorrect`, fork of `quiet/libcorrect`) | Submodule `vendor/libcorrect` | Viterbi and Reed-Solomon decoding | BSD-3-Clause |
| libaec (`k202009/libaec` on gitlab.dkrz.de, mirror of `Deutsches-Klimarechenzentrum/libaec`) | Submodule `vendor/libaec` | CCSDS Rice decompression of image segments | BSD-2-Clause |
| nlohmann/json 3.2.0 | Header copied in `vendor/json` | Configuration and packet metadata | MIT |
| tinytoml (`mayah/tinytoml`) | Submodule, header-only | Configuration files | BSD-2-Clause |
| nanomsg (`nanomsg/nanomsg`) | Submodule | Publishing samples and packets between programs | MIT |
| sanitizers-cmake | Submodule | Build only (sanitizers) | Not distributed; not surveyed |
| libairspy, librtlsdr | System, optional (`goesrecv`) | SDR input | See native libraries above |
| OpenCV (`opencv/opencv`) | System, required by `goesproc` | Image writing and processing | Apache-2.0 (version 4.5 and later) |
| PROJ (`OSGeo/PROJ`) | System, optional (`goesproc`) | Map overlays | MIT |
| zlib | System, required by `goesproc` (`src/lib/zip.cc`, own ZIP reader; corrected by task 075, which found no libzip use at commit `80ece1a`) | Reading zipped products (EMWIN) | Zlib |
| GNU Radio interpolator table | Numbers in `src/goesrecv/clock_recovery.cc`, generated by `support/generate_interpolator_taps.py` | MMSE interpolator of the timing recovery | GPL-3.0-or-later (GNU Radio) |

### GOES DCS decoding (task 377)

| Reference | Used for | License | How it enters |
|---|---|---|---|
| goestools (`pietern/goestools`), Pieter Noordhuis, copyright 2017 | The design of the DCS handler: filter file, heard table, counters | BSD-2-Clause | Design read, **no code copied**; credited here, in [THIRD-PARTY-NOTICES.md](../../THIRD-PARTY-NOTICES.md) and in the [user guide](../user-guide/goes-hrit-reception.md) |
| Fork `creinemann/goestools`, Carl Reinemann (`src/goesproc/handler_dcs.cc`, `src/dcs/hrit_dcs.cc`) | The HRIT DCS (`DCSH`) layout as implemented, the filter and the heard table | BSD-2-Clause (inherited from goestools) | Design read, **no code copied**; the layout is in our words in [goes-dcs.md](../protocols/goes-dcs.md) |
| "HRIT DCS File Format", Microcom Design Inc., revision 1 (2019) | The layout the reference implements | Not read directly; cited through the reference | Layout facts only; verified on 312 real files |

The decoder and the hub are our own code (GPL-3.0-or-later). Layout facts (offsets, field widths, CRC polynomials)
are interface data, not expression. The 312 real files used for verification are not in the repository.

### SatDump (`SatDump/SatDump`, GPL-3.0)

| Dependency | How it enters | Used for | License |
|---|---|---|---|
| `plugins/goes_support`, `plugins/xrit_support` | Own code | GOES HRIT/LRIT decoding and xRIT file handling | GPL-3.0 (project) |
| `src-core/libs/correct` | Copy of libcorrect | FEC decoding | Upstream BSD-3-Clause; the license file of SatDump's copy was not located |
| `src-core/libs/aec` | Copy of libaec (`Copyright.txt` present) | Rice decompression | Upstream BSD-2-Clause; text of SatDump's `Copyright.txt` not read |
| `src-core/libs/openjp2` (OpenJPEG) | Compiled into `goes_support` | JPEG 2000 (other xRIT systems) | Upstream BSD-2-Clause; not re-read |
| VOLK (`gnuradio/volk`) | System, required | SIMD DSP kernels | LGPL-3.0 (`COPYING`, version 3 and later) |
| FFTW3, libpng, libtiff, libcurl, SQLite, NNG, jemalloc | System, required | General purpose (FFT, image files, network, storage) | Not surveyed: not specific to GOES HRIT; the project uses its own Rust stack ([dependencies](../development/dependencies.md)) |

Decisions per component (task 075): [../protocols/goestools-analysis.md](../protocols/goestools-analysis.md#component-decisions).
Candidates for the implementing tasks, **not incorporated**: libaec (not used by task 202, which implemented
Rice decompression in Rust from CCSDS 121.0 without copying code,
[ADR-020](../architecture/decisions/ADR-020-rice-decoder-reimplementation.md)), libcorrect (not used by task 080, which implemented Viterbi and Reed-Solomon in Rust
without copying code; fallback only if the Raspberry Pi 3 budget is missed, task 132). No other Goestools or SatDump dependency is
planned.

Consequences for porting: Goestools and its HRIT dependencies are permissive and can be ported with
their notices. Code derived from SatDump is GPL-3.0 and fits the project license; its copies of
libcorrect and libaec must be traced to the upstream file and notice before use. VOLK is not needed
(Rust SIMD and `rustfft`).

## Reference data (task 077)

| Item | Origin | License | How it enters |
|---|---|---|---|
| GOES-19 HRIT IQ recordings and every set derived from them (`tests/data/goes-hrit/`) | Own recordings of the project's station, 2026-11-11 | CC-BY-4.0, set by the project owner on 2026-11-13; attribution in the [catalogue](../../tests/data/goes-hrit/README.md) | Small sets in Git; IQ and large files external. GOES-R broadcasts are NOAA transmissions; the recordings carry no third-party code |
| Goestools `80ece1a` (BSD-2-Clause) | Built outside the repository to produce the expected results | BSD-2-Clause | Not incorporated, not linked into the application, binaries not committed. Its outputs (soft bits, VCDUs, LRIT files, products) are data recorded with the commit, configuration and platform |
| nanomsg (MIT), through the Goestools build tree | Linked statically only into `tests/data/goes-hrit/tools/swr-iqfeed.c` and `swr-nnsub.c`, own code compiled locally to drive goesrecv | MIT | Not distributed; nothing of it is in the repository |

No public sample was used for GOES HRIT, so no third-party license applies to those data.

| Item | Origin | License | How it enters |
|---|---|---|---|
| Meteor LRPT IQ recording `meteor_m2_72k.wav` (`tests/data/meteor-lrpt/meteor-m2-lrpt-iq-72k-third-party`, task 288) | `lar-tech/satellite-decoder` (TU Berlin student project), commit `1dfb732`; recorder not stated | "MIT License" stated in the README; the repository has no licence file. Used by decision of the project owner on 2026-11-22 | External only (never committed, `not-redistributable` in the manifest); source and checksum in the manifest |
| `sam210723/himawari-rx` `f257b5b` (MIT): five files of `samples/` | Test data of [himawaricast](../../tests/data/himawaricast/README.md) (task 368); source read for [himawaricast.md](../protocols/himawaricast.md) | MIT, Copyright (c) 2020 Sam; imagery of the Japan Meteorological Agency | Data stored unchanged in the repository, not in the binary; no code copied |
| SatDump `9fee079` (GPL-3.0), HimawariCast pipeline and Fazzt reader | Read for [himawaricast.md](../protocols/himawaricast.md) (2026-12-23) | GPL-3.0 | Nothing copied; parameters restated with their source |
| SatDump `9fee079` (GPL-3.0), Meteor LRPT pipeline and decoder | Read for [meteor-lrpt.md](../protocols/meteor-lrpt.md) (2026-11-22) | GPL-3.0 | Nothing copied; parameters restated with their source |

## Open items for the project owner

0. **Orbital data source terms (task 110).** The default source (CelesTrak) is only a documented default the operator may
   enable; read its terms of use before a release that offers it.

1. **Theme copyright holder (resolved 2026-11-11).** The project owner stated being the author of
   `fearp/laravel-fearp-theme`; the holder is recorded in the table above. Whether an employer or
   institution also holds rights over the work is a legal question this project does not assume
   an answer to; the owner confirms it if it applies.
2. **Notices for crates and npm packages in binaries (resolved by task 136).** The build copies the
   license files of every crate linked in (`cargo tree`) and of every runtime npm package into
   `licenses/` of the archive, with an index; no new tool.

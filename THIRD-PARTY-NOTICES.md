# Third-party notices

SatWebReceiver is distributed under the GNU General Public License, version 3 or (at your option)
any later version ([LICENSE](LICENSE)).

This file reproduces the notices that third-party licenses require for components incorporated into
this repository or distributed with SatWebReceiver binaries. The inventory with origin,
modifications and obligations is in
[docs/compliance/third-party.md](docs/compliance/third-party.md).

## Components

The web interface (`frontend/`) bundles the following. Other npm packages are build and test tools
that are not distributed; the full list for binaries is produced by the packaging task
([docs/compliance/third-party.md](docs/compliance/third-party.md#open-items-for-the-project-owner)).

### Orbital data (task 110)

The station ships no orbital elements. The SGP4 propagation of `swr-satellite` is the `sgp4` crate (MIT,
International Centre for Neuromorphic Systems), checked against the numerical results published with "Revisiting
Spacetrack Report #3" (Vallado, Crawford, Hujsak, Kelso). The HTTPS client (`ureq`, MIT OR Apache-2.0) links rustls
and `ring` (Apache-2.0 AND ISC, ISC) and the Mozilla root certificates of `webpki-roots` (CDLA-Permissive-2.0,
<https://github.com/rustls/webpki-roots>); the full license texts are produced with the binaries by the packaging task.
Details: [docs/compliance/third-party.md](docs/compliance/third-party.md#orbital-data-task-110).

### Colour tables of the image enhancement (task 103)

The built-in gradients, colour maps and lookup tables of the image enhancement
(`crates/swr-image-proc/src/catalog/`) are data taken from the sources below, each credited in its metadata and next to
the preset in the interface. Details, licenses and status:
[docs/compliance/third-party.md](docs/compliance/third-party.md#image-enhancement-tables-task-103).

- **Goestools** (Pieter Noordhuis, BSD-2-Clause, <https://github.com/pietern/goestools>): the default `goesproc` gradients for
  channels 07, 08/09 and 13/14/15, rough approximations of the McIDAS enhancements of NOAA/NESDIS/STAR, in the edition of
  usradioguy.com (Carl Reinemann). Copyright 2017 Pieter Noordhuis. Redistribution and use in source and binary forms, with or
  without modification, are permitted provided that the copyright notice, this list of conditions and the following
  disclaimer are reproduced; the software is provided "as is" without warranty of any kind.
- **usradioguy.com** (Carl Reinemann, <https://usradioguy.com/custom-color-lookup-table/>): the SSEC/CIRA-style channel 13
  gradient. Used with credit by decision of the project owner; the source states no license.
- **EMWIN-NON-CMIP-SCRIPTS-FOR-GOESTOOLS** (Carl Reinemann; scripts by Taylor Bates,
  <https://github.com/creinemann/EMWIN-NON-CMIP-SCRIPTS-FOR-GOESTOOLS>): the Level 2+ gradients (SST, LST, DSI-CAPE, TPW,
  RRQPE, ACHT, ACHA). Used with credit by decision of the project owner; the repository states no license.
- **SatDump** (SatDump contributors, GPL-3.0, <https://github.com/SatDump/SatDump>): the colour tables for the longwave
  window, water vapour and shortwave window of ABI (and their transparent variants) and the value ranges of its presets.
- **matplotlib colour maps** (Nathaniel J. Smith, Stefan van der Walt, Eric Firing, CC0-1.0,
  <https://github.com/matplotlib/matplotlib>): viridis, magma, inferno and plasma.

### False colour tables (task 105)

The two-dimensional false colour tables and channel 02 curves (`crates/swr-image-proc/data/`, used by
`crates/swr-image-proc/src/false_colour.rs`) are data copied unchanged from the sources below and credited in their metadata.
Details: [docs/compliance/third-party.md](docs/compliance/third-party.md#false-colour-tables-task-105).

- **wx-star.com false colour** (Harry Dove-Robinson, <https://github.com/hdoverobinson/wx-star_false-color>): the 256 x 256
  table, its 20 % saturation variant and the channel 02 contrast curve, as shipped with Goestools and SatDump. The repository
  has no license file; used with credit by decision of the project owner.
- **usradioguy.com** (Carl Reinemann, <https://usradioguy.com/custom-color-lookup-table/>): custom table version 2.8 and the
  improved channel 02 curve (2022-06). The source states no license; used with credit by decision of the project owner.
- **Goestools** (Pieter Noordhuis, BSD-2-Clause): the lookup semantics (`Image::generateFalseColor`, `remap`, `fillSides`) were
  read to reproduce the behaviour; no code was copied.

### USRadioguy edition of Goestools (task 380)

The night, natural and Himawari-9 false colour tables and the Himawari-9 and channel 02 curves (`crates/swr-image-proc/data/`,
`false_colour.rs`, `catalog/`) are the files of `share/usradioguy/` of the **USRadioguy edition of Goestools**,
<https://github.com/creinemann/goestools> (changes of the fork by **Carl Reinemann**, <https://usradioguy.com/goestools/>; Goestools by
**Pieter Noordhuis**), decoded from their PNG files without any change. They are used with the notice of the repository, below, and
with the authorization of the project owner. The 256 x 256 tables are the visible channel against the infrared channel; the
Himawari-9 tables and curves were calibrated by the fork on the Himawari-9 images relayed by GOES-West. Details and checksums:
[docs/compliance/third-party.md](docs/compliance/third-party.md#usradioguy-edition-of-goestools-task-380).

> Copyright (c) 2017, Pieter Noordhuis
> All rights reserved.
>
> Redistribution and use in source and binary forms, with or without
> modification, are permitted provided that the following conditions are met:
>
> * Redistributions of source code must retain the above copyright notice, this
>   list of conditions and the following disclaimer.
>
> * Redistributions in binary form must reproduce the above copyright notice,
>   this list of conditions and the following disclaimer in the documentation
>   and/or other materials provided with the distribution.
>
> THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
> AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
> IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
> DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
> FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
> DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
> SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
> CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
> OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
> OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

### USRG GeoColor and USRG GeoFusion (task 381)

The method and the constants of these composites, and the infrared colour table of Himawari-9
(`crates/swr-image-proc/data/colours_himawari9_geofusion.rgb`), come from the **USRadioguy edition of Goestools** by **Carl Reinemann**,
on Goestools by **Pieter Noordhuis** (BSD-2-Clause, the notice above). The code is the project's own. The monthly colours of the land
(`crates/swr-image-proc/data/geocolor/tint_*.jpg`) are made from the **Blue Marble Next Generation** of **NASA** (Reto Stockli, NASA
Earth Observatory, public domain; modified, and not endorsed by NASA), and the land mask from **Natural Earth** (public domain).
Details: [docs/compliance/third-party.md](docs/compliance/third-party.md#usrg-geocolor-and-geofusion-task-381).

### GOES DCS decoding (task 377)

The decoder of the GOES DCS files (`crates/swr-plugin-goes-hrit/src/dcs.rs`, `dcs_hub.rs`) and its platform filter were
designed after reading the DCS handler of **goestools** (Pieter Noordhuis, BSD-2-Clause, copyright 2017 Pieter Noordhuis,
<https://github.com/pietern/goestools>) in its fork maintained by **Carl Reinemann** (<https://github.com/creinemann/goestools>,
`src/goesproc/handler_dcs.cc`, `src/dcs/hrit_dcs.cc`), which in turn follows the "HRIT DCS File Format" of Microcom Design
Inc. The field list, the block structure, the filter file format (one address per line, `#` comments, reloaded when its
modification time changes) and the table of the platforms heard in 48 hours are taken from that design; **the code is our
own**, no source was copied. The authors are thanked in the user guide. Details:
[docs/compliance/third-party.md](docs/compliance/third-party.md#goes-dcs-decoding-task-377).

### Map data (task 246)

The map lines (`crates/swr-image-proc/data/map_lines.swrmap`) are made from **Natural Earth** 1:50 000 000 *Admin 0 - Countries* and *Admin 1 - States, Provinces* (with lakes), version 5.1.1
(<https://www.naturalearthdata.com/>): public domain, Tom Patterson, Nathaniel Vaughn Kelso and the Natural Earth contributors. Details:
[docs/compliance/third-party.md](docs/compliance/third-party.md#map-data-task-246).

The world map of the first run (`frontend/src/simple/first-run/world.webp`) is made from the **Blue Marble Next Generation** of **NASA** (Reto Stockli, NASA Earth
Observatory, public domain; modified, and not endorsed by NASA) and the borders of **Natural Earth** (public domain).

### JPEG encoder (`jpeg-encoder`)

The image previews and zoom tiles are encoded with the `jpeg-encoder` crate, (MIT OR Apache-2.0) AND IJG. This software
is based in part on the work of the Independent JPEG Group.

### Animated GIF and JPEG decoding (`gif`, `zune-jpeg`)

The animation export writes GIF files with the `gif` crate (MIT OR Apache-2.0, with `weezl`, MIT OR Apache-2.0) and
reads the image previews back with the `zune-jpeg` crate (MIT OR Apache-2.0 OR Zlib, with `zune-core`).

### Font rasterizer (`ab_glyph`)

The watermark text is drawn with the `ab_glyph` crate and its `ab_glyph_rasterizer` and `owned_ttf_parser` (Apache-2.0), over
`ttf-parser` (MIT OR Apache-2.0).

### Optional external program (`ffmpeg`)

The MP4 export uses an `ffmpeg` program that the operator installs separately. It is not included in this software and not
linked; see [docs/compliance/third-party.md](docs/compliance/third-party.md#optional-external-program-ffmpeg-task-222).

### Visual theme (`fearp/laravel-fearp-theme`)

Design tokens and component styles in `frontend/src/styles/` are derived from the theme package of
the `gerencia_eventos` repository (commit `a269c80`), MIT. Modifications are listed in
[docs/compliance/third-party.md](docs/compliance/third-party.md#incorporated-code).

```text
MIT License

Copyright (c) Jonis Maurin Ceará

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Fonts (bundled in the web interface and, for the watermark, in the program)

Sora, Manrope and JetBrains Mono, through the `@fontsource` packages, licensed under the SIL Open
Font License, Version 1.1. Sora and JetBrains Mono are also embedded in the program, converted from WOFF to TrueType
without other change, for the text of the watermark.

- Copyright 2019 The Sora Project Authors (https://github.com/sora-xor/sora-font)
- Copyright 2019 The Manrope Project Authors (https://github.com/sharanda/manrope)
- Copyright 2020 The JetBrains Mono Project Authors (https://github.com/JetBrains/JetBrainsMono)

```text
-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply
to any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed, modify,
redistribute, and sell modified and unmodified copies of the Font
Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components,
in Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created
using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```

### React and React DOM (bundled in the web interface)

```text
MIT License

Copyright (c) Meta Platforms, Inc. and affiliates.

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Lucide icons (`lucide-react`, bundled in the web interface)

```text
ISC License

Copyright (c) 2026 Lucide Icons and Contributors

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES
WITH REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF
MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR
ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN
ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF
OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THIS SOFTWARE.

---

The following Lucide icons are derived from the Feather project:

airplay, alert-circle, alert-octagon, alert-triangle, aperture, arrow-down-circle, arrow-down-left, arrow-down-right, arrow-down, arrow-left-circle, arrow-left, arrow-right-circle, arrow-right, arrow-up-circle, arrow-up-left, arrow-up-right, arrow-up, at-sign, calendar, cast, check, chevron-down, chevron-left, chevron-right, chevron-up, chevrons-down, chevrons-left, chevrons-right, chevrons-up, circle, clipboard, clock, code, columns, command, compass, corner-down-left, corner-down-right, corner-left-down, corner-left-up, corner-right-down, corner-right-up, corner-up-left, corner-up-right, crosshair, database, divide-circle, divide-square, dollar-sign, download, external-link, feather, frown, hash, headphones, help-circle, info, italic, key, layout, life-buoy, link-2, link, loader, lock, log-in, log-out, maximize, meh, minimize, minimize-2, minus-circle, minus-square, minus, monitor, moon, more-horizontal, more-vertical, move, music, navigation-2, navigation, octagon, pause-circle, percent, plus-circle, plus-square, plus, power, radio, rss, search, server, share, shopping-bag, sidebar, smartphone, smile, square, table-2, tablet, target, terminal, trash-2, trash, triangle, tv, type, upload, x-circle, x-octagon, x-square, x, zoom-in, zoom-out

The MIT License (MIT) (for the icons listed above)

Copyright (c) 2013-present Cole Bemis

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Each component, when incorporated or first distributed, adds a section here with: name and origin,
license identifier, the copyright lines and the full license text (or the path of the license file
shipped next to it).

### React Router (bundled in the web interface)

```text
MIT License

Copyright (c) React Training LLC 2015-2019
Copyright (c) Remix Software Inc. 2020-2021
Copyright (c) Shopify Inc. 2022-2023

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

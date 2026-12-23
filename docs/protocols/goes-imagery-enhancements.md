# GOES-R imagery enhancements — reference

How the Goestools and SatDump communities turn the greyscale GOES-R HRIT images into enhanced,
coloured and composite pictures. This is the reference for the image enhancement tasks of M6 (tasks
244–250 and the revised tasks 103, 105, 222). It describes what other software does, with source and
date; what SatWebReceiver implements is described in the module documents of those tasks.

Sources, consulted on 2026-11-18:

- The project owner's Goestools configuration, kept in the repository as
  `goes_config_samples/goesproc-goesr.conf`
  (header: "USRADIOGUY.COM Version 04/01/2024").
- usradioguy.com pages: *GOES Satellite Imagery Reception*, *Custom Color Lookup Table*, *Custom
  Imagery Scripts for GOES* (author: Carl Reinemann).
- `creinemann/EMWIN-NON-CMIP-SCRIPTS-FOR-GOESTOOLS` (`GOESnoncmip.conf`, `goesfireproc.conf`) on
  GitHub.
- SatDump `master`: `resources/instrument_cfgs/abi.json` and `resources/lut/` (GPL-3.0).
- `hdoverobinson/wx-star_false-color` on GitHub (the false-colour table and channel 02 curve used by
  Goestools and SatDump).
- Goestools `goesproc` as studied in [goestools-analysis.md](goestools-analysis.md#goesproc).

## Why a raw channel looks dark

The pixels of an HRIT image are the transmitted counts, written unchanged (task 085). For the infrared
channels the image data function is inverted: 255 is the coldest and 0 the warmest temperature
(channel 13: 255 → 89.62 K, 0 → 340.35 K, [lrit.md](lrit.md)). Warm land and sea come out dark grey
and only cold cloud tops come out bright. Goestools writes exactly this as the plain `chNN` image. SatWebReceiver reads the image data function since task 244: the viewer gives the count and the physical value of the pixel under the pointer, and the calibration (count to value and back, [LRIT-IMG-13](lrit.md#image-products)) is what the gradients of task 103 use (a gradient colours a pixel by its value, never by its count) and the colour tables of task 105 will use.
The images people know from Goestools stations are the **derived** ones listed below, never the raw
channel.

## Goestools (`goesproc`) image handlers

Each `[[handler]]` of type `image` writes one output per matching product. The owner's configuration
produces, for GOES-16, GOES-18 and GOES-19:

| Output folder | Inputs | What it applies |
|---|---|---|
| `chNN` | every channel and product as received | Nothing but map overlays (Natural Earth 50 m countries and lakes, states and provinces) |
| `fc` | `ch02` and `ch13` of the same scan, regions `fd`, `m1`, `m2` | `remap.ch02` (a 256-entry contrast curve from a PNG) then a 2-D colour table (`lut`, a 256 × 256 PNG) indexed by channel 13 and the remapped channel 02; map overlays |
| `chNN_enhanced` | `ch07`, `ch08`, `ch09`, `ch13`, `ch14`, `ch15`, regions `fd`, `m1`, `m2` | A per-channel `gradient`: colour stops in physical units (K) converted through the image data function; map overlays |
| `himawari9/…` | images relayed from Himawari (origin `himawari8`) | Map overlays |
| `nws/…`, `text/…` | NWS images and text, other text | Written as files |

**Made by SatWebReceiver (task 249).** The default rules of the automatic enhanced products equal the `fc` and `chNN_enhanced`
handlers above for GOES-16, GOES-18 and GOES-19, with the countries and the states and provinces burned in, and add the Level 2+
products in colour of `GOESnoncmip.conf` with the border colour of that file; each output is a derived version listed with its rule
next to its originals ([swr-config.md](../modules/swr-config.md#automatic-enhanced-products),
[enhanced-products.md](../user-guide/enhanced-products.md)). The `chNN` handler (the originals with borders only) is the viewer's map
layer, not a stored product; the Himawari, NWS and text handlers are not image rules. The output is PNG, not JPEG.

Gradient semantics (`goesproc`): each point is `{ units, color }`; the pixel count is converted to
physical units with the image data function, and the colour is linearly interpolated between the two
neighbouring points (RGB, or HSV when configured). Two points very close together (238 and 237.999)
make a hard step: a greyscale ramp for warm pixels and a colour scale for cold cloud tops. Values
outside the first and last point take the end colours. The 2-D table is indexed `table[row][column]` with the
first channel of the handler (`ch02`) as the row and the second (`ch13`) as the column, confirmed in the Goestools source and
against a real `fc` output by task 105 ([swr-image-proc.md](../modules/swr-image-proc.md#false-colour-task-105)). **Implemented by task 103** (`gradient`,
[swr-image-proc.md](../modules/swr-image-proc.md#tables-task-103)): linear RGB interpolation between the neighbouring points
(HSV optional), end colours outside the points, integer arithmetic over thousandths of the unit. Measured against the real
`ch13_enhanced` output of the owner's Goestools on three windows of a GOES-19 full disk: 98.4 % to 99.6 % of the 8 x 8 block
means within 10 of Goestools' colour in every channel and all within 16 (both files are JPEG, so the comparison is on block
means); a different gradient or an inverted scale fails the same check. Goestools' own rounding of the interpolation was not read
in its source, so differences of a count or two per channel are expected.

### Gradients in the owner's configuration ("rough approximations of the McIDAS enhancements used by NOAA/NESDIS/STAR")

Channel 07 (shortwave IR):

| K | 400 | 250 | 249.999 | 240 | 230 | 220 | 210 | 200 | 190 |
|---|---|---|---|---|---|---|---|---|---|
| Colour | `#000000` | `#b9b9b9` | `#00ffff` | `#000080` | `#00ff00` | `#ffff00` | `#ff0000` | `#000000` | `#ffffff` |

Channels 08 and 09 (water vapour):

| K | 276 | 275.9 | 258 | 250 | 233 | 195 | 178 |
|---|---|---|---|---|---|---|---|
| Colour | `#000000` | `#ff0000` | `#ffff00` | `#000070` | `#ffffff` | `#408020` | `#00ffff` |

Channels 13, 14 and 15 (longwave IR):

| K | 333 | 238 | 237.999 | 228 | 218 | 208 | 198 | 188 | 178 |
|---|---|---|---|---|---|---|---|---|---|
| Colour | `#000000` | `#b9b9b9` | `#00ffff` | `#000080` | `#00ff00` | `#ffff00` | `#ff0000` | `#000000` | `#ffffff` |

### Other channel 13 gradients (usradioguy.com, *Custom Color Lookup Table*)

The page compares four renditions of the same full disk: *Default Goestools* (the table above),
*SSEC*, *CIRA* and *USRADIOGUY*. It publishes one replacement block for channel 13 (and optionally
15), labelled as the SSEC/CIRA-style enhancement:

| K | 333 | 273 | 263 | 253 | 238 | 237.999 | 235 | 230 | 222 | 208 | 198 | 193.15 | 188 | 178 |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| Colour | `#000000` | `#b9b9b9` | `#EAEAEA` | `#00ffff` | `#0000FF` | `#000080` | `#003300` | `#008000` | `#ffff00` | `#FF0000` | `#FF7F7F` | `#800080` | `#000000` | `#ffffff` |

The *USRADIOGUY* gradient itself is described (black at 333 K, white at 178 K, stronger cold-top
contrast, slight land and ocean enhancement) but its points are not published.

### False-colour tables

| Asset | Origin | Use |
|---|---|---|
| `wxstar_goes16_ch02_curve.png`, `wxstar_goes16_lut.png` | wx-star.com (Harry Dove-Robinson), shipped in Goestools `share/wxstar` and in SatDump `resources/lut/goes/abi/wxstar` | Default `fc` of Goestools; *ABI False Color* of SatDump. A variant at 20 % saturation exists (`…_sat20.png`) |
| `usradioguycustomlut.png` (version 2.8, 2020-07) and `usradioguy_goes16_ch02_curve.png` (2022-06) | usradioguy.com, also in SatDump `resources/lut/goes/abi/` | Enhances land without washing out clouds; winter scenes may turn bluish |

### Level 2+ products (virtual channel 25)

`GOESnoncmip.conf` colours the Level 2+ products with gradients in their physical units: SST
180–340 K, LST 215–353 K, DSI-CAPE 0–4980.9245 J/kg, TPW 0–99.6187 mm, RRQPE 0–99.6186 mm/h,
ACHT 180–321 K, ACHA 0–19923 m. Borders are black on SST, LST, DSI and TPW and white on RRQPE,
ACHT and ACHA. The full stop lists are in that file; task 103 imports them from it, with credit (see
*Credits*).
`goesfireproc.conf` adds a fire-hotspot GeoJSON layer (`#FF6700`) over the false colour.

## Post-processing seen in the community

From *Custom Imagery Scripts for GOES* (Windows batch files over ImageMagick, FFmpeg and Sanchez):

- Resize and sharpen, a caption at the bottom ("GOES_16_FC_and_Channel_15") and a station
  watermark in a corner.
- **Blend of two products of the same scan:** false colour and `ch15_enhanced` blended at 55 %;
  in a later version the black (warm) part of the enhanced image is made transparent first
  (`-transparent black -fuzz 2%`), so only the coloured cold tops lie over the false colour.
- GIF loops and MP4 videos with motion interpolation (`minterpolate`), and crops of a region
  (CONUS) before animating.
- Sanchez: projection onto an underlay (Blue Marble) and stitching of several geostationary
  satellites into one equirectangular picture; Xplanet day/night underlays.
- Comparisons: labelled side-by-side strips (the four channel 13 gradients; the wx-star table next to
  the custom table) and a grid video of nine bands of the same period.

**Implemented in SatWebReceiver (task 247).** The blend of the false colour with the enhanced infrared at an opacity, the layer in which only the coloured cold tops lie
over the false colour (keyed on the alpha of a transparent gradient or on a colour with a tolerance, which is what `-transparent black -fuzz` does), and the SatDump-style
day/night merge (false colour by day, infrared by night, a twilight band of 0 to 8 degrees of sun elevation from the navigation of the image) are operations on two colour renditions of
one scan, with three built-in recipes labelled as visual enhancements ([swr-image-proc.md](../modules/swr-image-proc.md#composites-task-247)). The night-lights underlay of SatDump is **not** used: its
license and size were not confirmed. Captions, watermarks, animations, reprojection and stitching are other tasks.

## SatDump presets for ABI (`abi.json`)

SatDump describes every product as an expression over calibrated channels, with optional 1-D or 2-D
colour tables (PNG) and filters. Presets usable with the HRIT channels (02, 07, 08, 09, 13, 14, 15):

| Preset | Inputs and table |
|---|---|
| ABI False Color | ch13 × curve(ch02) through the wx-star 2-D table; ch02 = 1 is black |
| False Color IR Merge | The usradioguy 2-D table by day, channel 13 over a night-lights underlay by night, mixed by sun angle (0–8°) |
| Clean Longwave IR, Infrared Longwave, Dirty Longwave | ch13 / ch14 / ch15 at 163–330 K through `abi_ir_11-15.png`; a CIRA table for ch15; transparent (RGBA) variants |
| Mid- and Upper-level Water Vapor | ch09 / ch08 at 180–280 K through `abi_wv_8-10.png` |
| Shortwave Window | ch07 at 190–400 K through `abi_ir_7.png`; transparent variant |
| Split Window Difference | ch13 − ch15 (−10 to +10 K) through `abi_split_difference.png` |
| Day Cloud Convection | R = G = ch02^(1/1.7), B = 1 − ch13 (203–323 K) |
| Nighttime Microphysics | ch15 − ch13, ch13 − ch07, ch13 (163–330 K); built as the `nighttime-microphysics` example with the ranges of the SatDump preset (task 253) |
| Day Rocket Plume | ch07 (273–338 K), ch08 (233–253 K), ch02 |
| 789, 7_13_15 | Plain RGB of three channels, equalized per channel |
| Level 2+ | ACHA, ACHT, DSI-CAPE, TPW, RRQPE, LST, SST through `lut/goes/abi/L2/*.png` (with "tmbates" and transparent variants) |

Not possible from HRIT: *Visible False Color* (needs channels 01 and 03) and *Day Cloud Phase
Distinction* (needs channel 05).

## Licensing of the assets

Project rules: [../compliance/licensing.md](../compliance/licensing.md). Status on 2026-11-18,
after the project owner authorized, on that date, the use of the tables of the consulted sites with
credit (the *Owner exception* row of the licensing rules):

| Asset | License found | Status for SatWebReceiver |
|---|---|---|
| Goestools configuration and gradients | BSD-2-Clause (Goestools) | Usable with attribution; the gradient stops are numeric parameters |
| The owner's `goesproc-goesr.conf` (usradioguy.com edit) | No license statement | Kept as a reference sample; values used with credit |
| SatDump colour tables (`lut/cal`, `lut/goes/abi/L2`, `lut/generic`) | GPL-3.0 (SatDump) | Compatible with GPL-3.0-or-later; copy with notices |
| wx-star table and curve | `hdoverobinson/wx-star_false-color` has no license file; SatDump states it uses them by permission; Goestools ships them | Usable under the owner exception, with credit |
| usradioguy custom table and curve, SSEC/CIRA-style gradient | No license statement; the table is also in SatDump | Usable under the owner exception, with credit |
| `GOESnoncmip.conf` stop lists | Repository without a license file | Usable under the owner exception, with credit; SatDump's GPL-3.0 Level 2+ tables remain an alternative |
| Natural Earth vector data | Public domain | Usable; record in third-party.md |
| NASA night lights (Black Marble) | NASA imagery, public domain | Usable for the night underlay; confirm the specific file's terms |

The owner exception is a project decision, not a license granted by the authors. If an author asks,
the asset is removed and replaced by a table of the project's own.

## Credits

Every built-in table, curve or gradient taken from these sources names its source in its metadata
(shown in the interface next to the preset), in `THIRD-PARTY-NOTICES.md` and in
[../compliance/third-party.md](../compliance/third-party.md) when it is added (tasks 103, 105, 247).

| Source | Author | What is used | Where |
|---|---|---|---|
| Goestools | Pieter Noordhuis (BSD-2-Clause) | `goesproc` semantics, default gradients for channels 07, 08/09 and 13/14/15 (approximations of the McIDAS enhancements of NOAA/NESDIS/STAR) | <https://github.com/pietern/goestools> |
| wx-star.com false colour | Harry Dove-Robinson | 2-D false-colour table and channel 02 contrast curve | <https://github.com/hdoverobinson/wx-star_false-color>, <https://wx-star.com/post/169608535305/designing-false-colors-for-goes-r-hrit> |
| usradioguy.com | Carl Reinemann | Custom false-colour table (v2.8) and channel 02 curve, SSEC/CIRA-style channel 13 gradient, the owner's `goesproc-goesr.conf` edition, post-processing practices | <https://usradioguy.com/goes-satellite-imagery-reception/>, <https://usradioguy.com/custom-color-lookup-table/>, <https://usradioguy.com/custom-imagery-scripts-for-goes/> |
| EMWIN-NON-CMIP scripts | Carl Reinemann, scripts by Taylor Bates | Level 2+ gradients (SST, LST, DSI-CAPE, TPW, RRQPE, ACHT, ACHA) | <https://github.com/creinemann/EMWIN-NON-CMIP-SCRIPTS-FOR-GOESTOOLS> |
| SatDump | SatDump contributors (GPL-3.0) | ABI preset recipes and colour tables (IR, water vapour, shortwave, split window, Level 2+) | <https://github.com/SatDump/SatDump> |
| Natural Earth | Natural Earth (public domain) | Borders, coastlines, lakes | <https://www.naturalearthdata.com/> |

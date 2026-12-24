# swr-image-proc

Image Processing Engine (`crates/swr-image-proc`), layer 3 ([modules.md](../architecture/modules.md)).

## Purpose

The enhancement framework (task 096): a **pure, parameterized and deterministic** operation contract, the
operation chain that applies several of them one after the other, and the first operations. Nothing in this
crate reads or writes a file, opens a database, spawns a thread or looks at the clock; the Image Manager
([swr-image.md](swr-image.md#enhancement)) decodes an original, runs the chain on a worker thread and stores the
result as a **derived version**. An original is never modified ([image-manager.md](../requirements/image-manager.md#preservation-of-originals)).

## Layer and allowed dependencies

Layer 3. May depend on: `swr-core` (the module descriptor). External crates: `serde_json` (a chain is JSON), `gif` (task 222)
and `ab_glyph` (the fonts of the watermark, task 394) ([dependencies.md](../development/dependencies.md)). Enforced by
`crates/app/tests/dependency_direction.rs`. `swr-image` and `swr-api` depend on it.

## Exclusive resource

None. It holds no state.

## Current state

`Available` (task 096): the contract, the chain, the registry and the operations invert, crop, rotate, flip, levels
and gamma (task 098), and since task 103 the lookup table, colour map and gradient operations with their catalog
([Tables](#tables-task-103)). Tasks 097 and 099 to 105 add operations to the registry; task 106 records the processing
history (kept by the Image Manager and the database, [swr-image.md](swr-image.md#processing-history-task-106); this crate supplies the chain JSON with the version of every operation that the record stores). Every operation takes a grayscale image (`ChannelRule::Gray` or `GrayToColor`); the colour map and the gradient
are the only ones that make a colour image, so one of them ends a chain (except for the `annotate` band of task 248, which takes either kind). Since task 104 the crate also holds the pure engine
of the **RGB composition** (`compose`: recipe, source matching, alignment, merge, examples;
[RGB composition](#rgb-composition-task-104)); the Image Manager, the API and the screen that use it are the rest of task 104.

## The image

`Image`: a raster of 1 to 16 **significant bits** per sample, kept in 16-bit cells row by row (grayscale, or since task 103
the 8-bit RGB or RGBA image of a colour operation: `channels()` is 1, 3 or 4, interleaved), at most
`MAX_PIXELS` (36 Mpx: a 5424 x 5424 full disk is 29.4 Mpx; two buffers of two octets per pixel are alive at once).
The significant bits are the depth the image was **transmitted** with (a 10-bit image in a 16-bit PNG has `bits` 10):
an operation never changes them, and nothing is reduced to 8 bits except for the picture a screen shows
(`display_samples`: `value >> (bits - 8)` above 8 bits, unchanged at 8, spread over 0 to 255 below, the mapping of the
renditions of [swr-image.md](swr-image.md#renditions); a colour image shows its samples as they are). `reduced(side)`
makes the image smaller by an area average, for the preview; it never enlarges.

**The scale of the counts.** A grayscale image may carry a `ValueScale` (task 244): the physical value of every count, in
integer **thousandths of the unit** (237.999 K is 237 999), with the unit. The Image Manager reads it from the image data
function of the product and attaches it to the original it decodes, only when the bit depth of the function is the one of the
image. An operation that keeps every count (crop, rotate, flip: the pixels move, none is changed) keeps the scale; **any
operation that changes a count drops it** (`samples_mut` clears it), so a scale is never applied to counts it does not
describe, and a gradient placed after levels, gamma or a lookup table is refused with `NoCalibration` instead of coloured
from invented values.

## Operation contract

```rust
pub trait Operation: Send + Sync {
    fn id(&self) -> &'static str;          // lowercase letters, digits and `_`; stored in every chain
    fn version(&self) -> u32;               // a change of behaviour is a new version
    fn parameters(&self) -> Vec<ParamDescriptor>;
    fn bit_depth(&self) -> BitDepthRule;    // Preserved
    fn channels(&self) -> ChannelRule;      // Gray, GrayToColor for the colour map and the gradient, Any for annotate
    fn check(&self, params: &Params) -> Result<(), OperationError>;   // parameters that only make sense together
    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError>;
}
```

- **Pure and deterministic**: the same image and parameters give the same image, on every platform. All arithmetic is
  integer arithmetic (gamma builds its table with `powf`, and the HSV interpolation of a gradient uses additions,
  multiplications and divisions in `f64`, which are exact IEEE operations); there is no random number.
- **Parameters** ([`ParamDescriptor`]): a name (`camelCase`), a kind and a unit. A kind is an `Integer` (minimum, maximum,
  default and a display `scale`), a `Boolean`, a `Choice` of fixed identifiers or, since task 103, a `Text`: at most `max_len`
  octets of printable ASCII, tabs and line feeds (the table of a lookup, colour map or gradient step; the chain then holds the
  whole table, so a stored version is reproducible without any library, and the canonical text quotes it). A fraction is an integer count of
  **hundredths of a percent** (`SCALE_PERCENT` 100, `SCALE_PERCENT_MAX` 10 000): the interface shows `value / scale`
  followed by the unit. `Params::resolve` checks a JSON object against the descriptors (an unknown name, a value of the
  wrong type and a value out of range are refused; an omitted parameter takes its default).
- **Resolution independence**: positions are fractions of the image, never pixels, so a chain means the same on the
  reduced image of a preview and on the full image of the stored version.
- **Operations never touch files**; they take the image by value, so one that can work in place does.
- `Info` describes an operation (identifier, version, descriptors, rules) as JSON for the API.

## Chain

`Chain::from_json(value, &Registry)` reads an array of at most `MAX_STEPS` (16) steps, each `{"id", "version"?, "parameters"?}`
(no other member). An omitted version is the current one; the chain written back (`to_json`) carries it and every
parameter. The chain is **checked before any image is touched**: `ChainError::{Shape, UnknownOperation, UnknownVersion,
Parameter, Operation}`, each with the position of the step (from 0) and the parameter; a table that cannot be read
(`OperationError::InvalidTable`) and a step that follows a colour step (`ColourInput`) are refused here too.
`Chain::makes_color()` says whether the result is a colour image (the Image Manager stores it as an 8-bit RGB or RGBA derived version, task 251;
the engine itself is unchanged). `Chain::apply` applies the steps in
order (`apply_until` asks a `cancelled` closure before each step); an empty chain is `ChainError::Empty` (the original is the
result: nothing to store). `canonical()` is a text (`levels@1{blackPoint=0,whitePoint=9000};rotate@1{angle=270}`) that is the
same for the same chain; the Image Manager names a derived version with a short digest of it.

## Operations (version 1 each)

| Id | Parameters | Behaviour |
|---|---|---|
| `invert` | none | `v` becomes `max - v`, `max` the largest value of the bit depth. Twice gives the original |
| `crop` | `left`, `top`, `right`, `bottom`: 0 to 99.99 % (default 0) | Removes a margin from each side; edges are `round(fraction x size)`; the margins of a side must leave part of the image (`InvalidCombination`), and a result with no pixel is `EmptyResult` |
| `rotate` | `angle`: `90`, `180`, `270` (clockwise, default `90`) | Moves the pixels; nothing is interpolated |
| `flip` | `axis`: `horizontal` (left to right), `vertical` (top to bottom), `both` | Mirrors the image |
| `levels` | `blackPoint` 0 to 100 % (default 0), `whitePoint` 0 to 100 % (default 100) | Linear stretch: at or below the black point 0, at or above the white point `max`, between spread and rounded to the nearest. The points are fractions of the full scale, so the chain means the same at 8 and 10 bits and the work is done at the transmitted depth. The black point must be below the white point, also after rounding to counts at the depth of the image |
| `brightness` | `offset` -100.00 % to +100.00 % of the full scale (hundredths of a percent, default 0) | `out = clamp(in + offset)`, the offset turned into counts with `round(offset * max / 10 000)` (halves away from zero); 0 changes nothing; monotonic; an alpha channel is untouched (`operations/brightness_contrast.rs`, through the table of `operations/lut.rs`) |
| `contrast` | `gain` 0.00 to 4.00 (hundredths, default 1.00) and `pivot` 0 % to 100 % of the full scale (default 50 %) | `out = clamp(pivot + (in - pivot) * gain)`, the pivot in counts `round(pivot * max / 10 000)` and the product rounded to the nearest count (halves away from zero) in 128-bit integer arithmetic: 1.00 changes nothing, below 1 flattens towards the pivot, above 1 spreads away from it, 0 is flat at the pivot; monotonic; the same on every platform |
| `gamma` | `gamma` 0.10 to 10.00 (an integer count of hundredths, default 1.00) | `out = max * (in / max)^(1 / gamma)` rounded to the nearest count: above 1 brightens the mid-tones, below 1 darkens them, 1 changes nothing, 0 and `max` are kept and the mapping is monotonic. A table of `max + 1` entries is built per call for the bit depth of the image (`operations/lut.rs`: `build_lut` and `apply_lut`, reused by the LUT task 103) |
| `sharpen` | `radius` 0.3 to 10.0 px (tenths, default 1.0; the standard deviation of the blur), `amount` 0.00 to 5.00 (hundredths, default 1.00) and `threshold` 0 % to 100 % of the full scale (default 0) | Unsharp mask: `out = clamp(round(in + amount * (in - blur)))` when `abs(in - blur)` is at least the threshold in counts, else `in`; `amount` 0 changes nothing. The blur is the separable Gaussian of `kernels/gaussian.rs` (weights `exp(-x^2 / 2 sigma^2)` for `x` in `-r..=r`, `r = ceil(3 sigma)`, normalised to 1; edges repeat the outermost pixel; calculated in `f32`), made in strips of 64 rows so the working memory is a strip and not a second image (besides the result). Per channel for a colour image, alpha untouched. The helper is shared with the noise reduction of task 102 |
| `median` | `size`: `3`, `5` (window side in pixels, default `3`) | Median of the window (task 102); the border repeats the outermost pixel; fill samples are left out of the window and unchanged, an even number of valid samples takes the rounded-up mean of the two middle ones. The window (at most 25 values) is sorted per pixel; no extra memory beyond the result. Measured on a 5424 x 5424 image at 10 bits (Windows x86_64, release): 0.60 s for 3 x 3, 2.66 s for 5 x 5 |
| `gaussian` | `sigma` 0.3 to 10.0 px (tenths, default 1.0) | The separable blur of `kernels/gaussian.rs` shared with `sharpen`, rounded to the nearest count (0.58 s on the same image). With a fill count defined it blurs the valid samples and the validity mask and divides (two more planes while it runs), so missing lines do not bleed in |
| `bilateral` | `radius` 1 to 5 px (default 2), `spatial` sigma 0.3 to 10.0 px (tenths, default 2.0), `range` sigma 0.01 % to 100 % of the full scale (hundredths, default 10 %) | Mean of the `(2 radius + 1)^2` window weighted by `exp(-d^2 / 2 spatial^2) * exp(-delta^2 / 2 range^2)` (`delta` in counts, from a table); an edge higher than the range sigma is kept. Cost is proportional to pixels times taps: 2.62 s for radius 2 and 10.90 s for radius 5 on the same image, the slowest operation (a Raspberry Pi was not measured; expect an order of magnitude more) |
| `equalize` | none | Global histogram equalization (task 099): `out = round((cdf(v) - cdf_min) * max / (n - cdf_min))` from the histogram of the whole image at its transmitted bit depth; the smallest count present becomes 0 and the largest `max`. An image with one count present is left as it is. Statistics of the image: the same step gives a different table on a different image |
| `percentile_stretch` | `low` 0 % to 100 % (hundredths, default 2) and `high` 0 % to 100 % (default 98), `low` below `high` | Linear stretch between two percentiles of the valid samples (task 099): `lo` is the smallest count whose cumulative share reaches `low` (at least one sample), `hi` the same for `high`; at or below `lo` becomes 0, at or above `hi` becomes `max`, linear between and rounded to the nearest. `lo` equal to `hi` leaves the image as it is |

| `clahe` | `tilesX` and `tilesY` 1 to 64 (default 8), `clipLimit` 1.00 to 40.00 (hundredths, default 3.00) | Contrast limited adaptive histogram equalization (task 100, [CLAHE](#clahe-task-100)): the histogram of every tile is clipped and equalized and each pixel is mapped by the bilinear mix of the four nearest tile mappings, at the transmitted bit depth, in place, with a working memory that does not grow with the image |
| `overlay` | `borders`, `states`, `grid` (booleans), `gridStep` 1 to 30 degrees, `colour` `white` \| `black` \| `gray`, `width` 0.3 to 10.0 px, `opacity` 0 to 100 % | Burns the map lines into a georeferenced grayscale image (task 246, [Map overlays](#map-overlays-task-246)); refused without a georeference |
| `stretch` | `from`, `to`: values in thousandths of the unit of the image (default 0 and 1 000) | Linear stretch in physical units read from the scale of the image (task 105, [False colour](#false-colour-task-105)); needs the scale; drops it |
| `lut` | `preset`: `custom` or a curve of the catalog (default `identity`); `custom`: a lookup table as text | Every sample is replaced by the entry of a one-dimensional table, **spread over the input range** (linear between entries) and **scaled to the output range**, so the same table serves 8, 10 and 16 bits and the image keeps the bit depth it was transmitted with. Built once per call as one entry per count (`build_lut`, `apply_lut`). Gray in, gray out |
| `colormap` | `preset`: `custom` or a map of the catalog (default `viridis`); `custom`: colours as text | A single channel becomes an **8-bit RGB** image: each sample looks up a list of colours spread evenly over the input range of its bit depth. The input is not read as a physical value |
| `gradient` | `preset`: `custom` or a gradient of the catalog (default `goestools-ir`); `custom`: a gradient as text | A single channel becomes an RGB image (**RGBA** when a stop is not opaque) by the colour its **physical value** has in a gradient: colour stops in the unit of the value, linear RGB (or HSV) interpolation between neighbouring stops, the end colours outside them, two stops a thousandth apart a hard step: the semantics of the Goestools gradient. Needs the scale of the counts: an image with none is refused (`NoCalibration`), a temperature gradient on values that are not kelvin is refused (`UnitMismatch`; only the kelvin is told apart from the other units) |

**Physical values.** An operation that changes the counts (invert, levels, brightness, contrast, gamma, sharpen, median, gaussian, bilateral, equalize, percentile_stretch, clahe, a lookup table) drops the scale of the
record (count to value, task 244): a derived version has no calibration and the viewer does not offer the value under the
cursor for it, and a gradient after such a step is refused. Crop, rotate and flip keep it.

## Tables (task 103)

The tables of the three operations are data in two forms: the **built-in catalog** (`catalog`) and the **text formats**
(`format`) of the `custom` parameter and of the imports of the Image Manager.

**Catalog.** `catalog::entries()` lists 28 tables, each with an identifier (the value of `preset`), a title, a description,
its unit and range (gradients), whether it is transparent, and a `Credit` (source, author, license, address, how it was made):
4 lookup-table curves and 3 colour maps of the project itself (`identity`, `inverted`, `s-curve`, `cold-tops`; `grayscale`,
`grayscale-inverted`, `thermal`: a few control points each), 4 perceptually uniform maps from matplotlib (`viridis`,
`magma`, `inferno`, `plasma`, CC0), and 16 gradients: the Goestools gradients for channels 07, 08/09 and 13/14/15 (stops
unchanged from `goesproc-goesr.conf`), the SSEC/CIRA-style channel 13 gradient of usradioguy.com, the SatDump tables for the
longwave window (with its transparent variant), water vapour and the shortwave window (with its transparent variant) over the
value ranges of the SatDump presets, and the Level 2+ gradients of `GOESnoncmip.conf` (SST, LST, DSI-CAPE, TPW, RRQPE, ACHT,
ACHA). A table whose source has no license statement is used under the project owner's exception of 2026-11-18, with credit;
every credit is in the data, shown next to the preset in the interface, in
[third-party.md](../compliance/third-party.md#image-enhancement-tables-task-103) and in `THIRD-PARTY-NOTICES.md`. The numbers
are in `src/catalog/tables.rs`, **generated** by `tools/generate_tables.py` from the sources it names (the short Goestools and
`GOESnoncmip.conf` stop lists are parsed from the files, so every number has a recorded origin). Not included: the SatDump
split window table (it colours the difference of two channels, task 104) and the SatDump Level 2+ strips (the
`GOESnoncmip.conf` gradients cover the same products; the strips remain an alternative under GPL-3.0).

**Formats** (`format`; every reader is bounded: at most 8 KiB of text, 1 024 stops, 1 024 colours, 4 096 table entries, values
within 10^9 of the unit):

```text
# gradient                       # colour map: #rrggbb separated by blanks      # lookup table: numbers 0..65535
unit K                           #000000 #ff0000                                 65535 0
interpolation rgb                #0000ff #ffffff
stop 333 #000000
stop 237.999 #00ffff
strip 163 330 #ffffff #fdfdfd    (N colours spread evenly from the first to the last value)
```

`stop`s may be `#rrggbbaa` (alpha), may come in any order (they are sorted; equal values keep their order) and values are
decimal numbers rounded to thousandths. `Gradient::from_goestools` reads the `[handler.gradient.NAME]` blocks of a Goestools
configuration (`points = [{ units = 333, color = "#000000" }, ...]`), ignoring every other table; the file carries no unit,
so the caller says it (the infrared channels are in K). A table written back with `to_text()` and read again is the same table.

**Measured** (2026-11-18, Windows 11 x86_64, Intel Core i7-7700K, release build, a 5424 x 5424 full disk of 8-bit counts with a
scale of 256 entries, one `Chain::apply` each): the `goestools-ir` gradient 0.23 s (RGB), the transparent SatDump gradient 0.30 s
(RGBA), the viridis colour map 0.11 s. The work is one table lookup per pixel. A full-size **colour** image needs three or four 16-bit
cells per pixel, 177 MiB (RGB) or 235 MiB (RGBA) for the full disk beside the 59 MiB of the input, which is why the Image Manager only
makes colour results for the **preview** (at most 2 048 pixels on the longer side) until colour versions can be stored. Not measured:
Linux, Raspberry Pi 3, 4 and 5.

## RGB composition (task 104)

`compose` (`crates/swr-image-proc/src/compose/`) is the multi-input counterpart of the chain: three **grayscale** sources, one
per **role** (`Role::{Red, Green, Blue}`, ids `red`, `green`, `blue`, `ROLES` in that order), become one **8-bit RGB** `Image`
(`Image::new_color`, three channels, no alpha). It is as pure as the rest of the crate: no file, no thread, no clock, no
floating point, integer arithmetic only, so the same inputs and recipe give the same octets on every platform. The Image
Manager decodes the sources, reads the facts of the index, stores the result as a derived version with its parents and names
the file with a digest of `Recipe::canonical()`; the API and the screen are described in their own documents.

**Recipe** (data, schema version 1; `Recipe::from_json(&Value, &Registry)`, `to_json()`, `canonical()`):

```json
{"schema": 1, "name": "1 to 60 printable characters", "description": "optional, at most 200",
 "roles": {"red":   {"channel": "13", "chain": [ {"id": "invert"} ]},
           "green": {"channel": "2"},
           "blue":  {"channel": "7"}},
 "finish": [ {"id": "gamma", "parameters": {"gamma": 120}} ]}
```

- `channel`: 1 to 16 characters of letters, digits, `_` and `-`, as the index stores `image.channel` (`"13"`, `"2"`: the index
  has no leading zero; `same_channel` treats `02` and `2` as one). The same channel may feed several roles.
- `chain` of a role (optional, may be empty): operations applied to **that source alone, at the bit depth it was transmitted
  with**, before anything else. Only the pointwise operations (`invert`, `levels`, `brightness`, `contrast`, `gamma`, `lut`) and `sharpen`, `median`, `gaussian` and `bilateral` (neighbourhood operations on one channel; `Kind::Neighbourhood`) and `equalize` and `percentile_stretch` (statistics of the whole channel; `Kind::Statistical`, each source or colour channel treated on its own) are accepted, and so is `clahe` (`Kind::Adaptive`: tile statistics, fine on one source and refused in `finish` as `adaptive_in_finish`, where it would act on each colour channel on its own and shift the colours): a `crop`,
  `rotate` or `flip` on one role would move that channel against the others (`geometry_in_role_chain`); they belong in `finish`.
- `finish` (optional, may be empty): applied **after** the merge to each of the three 8-bit colour channels independently.
  Every accepted operation is pointwise or geometric: a pointwise one maps each sample by the same table whatever the other
  channels hold, and `crop`, `rotate` and `flip` move the three channels the same way, so applying the chain to the channels
  one by one is the same as applying it to the RGB image.
- `colormap` and `gradient` are refused in every chain (the result is already colour: `colour_operation`), and so is an
  operation the composition has not classified (`operation_not_composable`; a test fails when the registry gets one that
  nobody classified). Steps are read and checked by the `Chain` of the registry, so they have its shape, versions and ranges.
- At most 16 steps per chain; no member other than the ones above (`unknown_member`); `schema` other than 1 is refused.
- A refusal is a `RecipeError { field, code, message }`: `field` is a path into the JSON (`schema`, `name`, `roles.green.channel`,
  `roles.red.chain[1].parameters.gamma`, `finish[0]`; `$` for the document), `code` is stable: `shape`, `missing`,
  `unknown_member`, `schema`, `name`, `description`, `channel`, `too_many_steps`, `unknown_operation`, `unknown_version`,
  `parameter`, `invalid_combination`, `empty_result`, `colour_operation`, `geometry_in_role_chain`, `operation_not_composable`,
  `no_calibration`, `unit_mismatch`, `invalid_table`.
- `canonical()` is `rgb@1|red=13[invert@1{}]|green=2[]|blue=7[...]|finish[...]`, the canonical text of the chains inside. It says
  what the recipe does to the pixels: the **name and the description are not in it** (a renamed recipe makes the same file).

**Engine** (`compose(&Recipe, Inputs, &dyn Fn() -> bool) -> Result<Image, ComposeError>`; `Inputs` holds an `Image` per role).
`compose_with(&Recipe, &mut dyn FnMut(Role) -> Result<Image, ComposeError>, cancelled)` asks a loader for each source just before
it is used, so a caller that decodes sources keeps one 16-bit image at a time. The steps:

1. the pre-chain of the role, at the transmitted bit depth;
2. conversion to 8 bits with the display mapping of the crate (`display_samples`: `value >> (bits - 8)` above 8 bits, unchanged
   at 8, spread over 0 to 255 below); the 16-bit cells are dropped before the next role is loaded;
3. **alignment** to the common grid: the grid is the size of the plane with the most pixels (a tie goes to red, then green,
   then blue). A smaller plane is enlarged by **bilinear interpolation in exact integer arithmetic**. For one axis, source size
   `s`, grid size `g`, output index `x`: `n = (2x + 1)s - g`, `d = 2g`; `n <= 0` takes source pixel 0; otherwise `i = n / d`,
   `r = n % d`, and `i >= s - 1` takes the last pixel; otherwise the weights are `(d - r)/d` for `i` and `r/d` for `i + 1`
   (pixel centres aligned, edges clamped). The four neighbours are weighted by the product of the integer numerators of both axes
   and the sum is divided by `dx * dy` once, **rounded to the nearest, half up**. A plane of the grid's size is not touched (equal
   sizes are exactly the identity, which holds for the reduced images of a preview of the same area). A plane whose shape is not
   the grid's is **refused, never stretched** (`ComposeError::Shape { role }`): after its longer side is scaled to the grid, its
   shorter side must be within one pixel of the grid's (`|sh * gw - gh * sw| <= max(sw, sh)`); a different orientation fails it;
4. the finish chain on each plane;
5. the merge into interleaved RGB.

`ComposeError`: `Missing`, `NotGray` (a colour source), `Source` (for a loader), `Shape`, `Operation { stage, step, error }`
(the role chain or the finish chain and the step), `Cancelled` (asked before every role, every alignment, every step and the
merge), `Image`.

**Matching** (`match_sources(&[(Role, SourceFacts)]) -> Result<(), Mismatch>`; `match_recipe` adds the channel of each role). A
pure function over `SourceFacts { satellite, region, channel, time_unix_ms, complete, coverage_known, derived, reception }`, which the Image Manager fills
from its index. The first failing rule is reported with the role it is about (`Mismatch { reason, role, against }`, `code()`,
`Display`); nothing is hidden. Order: every role has one source; then per role (red, green, blue) it is an **original**
(a derived version would apply an enhancement twice), **complete** or with every missing part known (`coverage_known`,
[ADR-037](../architecture/decisions/ADR-037-composition-of-pass-images-with-known-gaps.md): a partial image whose gaps are not known
would silently put black in the picture; one whose gaps are known composes and the Image Manager carries them), has a channel, a
satellite and a region (blank is unknown; the satellite and the region may be unknown when the three share one known `reception`,
the channel images of one pass, ADR-037); then every known satellite and every known region equals the red one (ignoring
case and surrounding blanks); then the scan times: the latest and the earliest differ by at most
`SCAN_TOLERANCE_SECONDS` = **60 s** (exactly 60 s passes). Why 60 s: the bands of one ABI scan are observed together and share
the scan start, so the files of one scan carry the same time of frame start to within seconds; 60 s lets that through and
refuses the next full disk scan (10 or 15 min later). It does **not** separate two consecutive frames of a mesoscale sector
(30 to 60 s apart): the Image Manager should choose, for each channel, the file nearest in time to the first. The value comes
from the documented scan behaviour; it was not measured on real files in this task.

**Examples** (`examples()`): three recipes, each an `Example { id, title, note, requires, recipe }` whose note starts with
"Example, not a calibrated product.": `ir-plain-7-13-15` and `ir-plain-7-8-9` (the idea of the plain `7_13_15` and `789`
combinations of SatDump, with generic stretches) and `visible-infrared-2-13` (loosely inspired by the SatDump "Day Cloud
Convection" preset). They use transmitted counts, not radiances, reflectances or temperatures, and only channels the HRIT broadcast
carries (2, 7, 8, 9, 13, 14, 15); none is a product of a weather service. The infrared channels are inverted counts (255
coldest), so in every example the coldest clouds are the brightest.

**Memory.** For `P` pixels on the grid the merge holds three 8-bit planes (1 octet each) and the output of 16-bit cells
(3 x 2 octets): **9 octets per pixel, 265 MB for a 5424 x 5424 full disk (29.4 Mpx)**, computed, not measured. Before it, one
source at a time is alive in 16 bits (59 MB at full disk, one more copy for an operation that cannot work in place) with the
planes already done; the finish chain works on a 16-bit copy of one plane (59 MB; 118 MB for a crop or a rotation). None exceeds
the merge. The Image Manager stores the result as a derived version ([swr-image.md](swr-image.md#rgb-composition), measured there: 263 MiB peak working set for three 5424 x 5424 channels).

**Measured** (2026-11-18, Windows 11 x86_64, Intel Core i7-7700K, release build): one composition of two 5424 x 5424 and one
2712 x 2712 source at 10 bits, an inversion on red, a gamma in `finish` and the enlargement of the small source took 0.58 s.
The peak memory, the full storing path and the time of three real-size channels through the Image Manager are measured in [swr-image.md](swr-image.md#rgb-composition). Not measured: Linux, Raspberry Pi 3, 4 and 5.

## False colour (task 105)

**Lookup engine** (`false_colour`, `src/false_colour.rs`): the two-input counterpart of the colour map, as Goestools'
`Image::generateFalseColor` (read on 2026-11-18 in `handler_goesr.cc`, `image.cc`, `config.cc`). The first source of the handler
(`channels = ["ch02", "ch13"]`) is the **row** of a 256 x 256 table and the second the **column**: `table[row][column]`.
`lookup(rows, columns, curve, table, cancelled)`, or `lookup_planes` over two aligned 8-bit planes, does: each source as 8 bits
(the display mapping); the smaller enlarged to the larger grid by the `compose` alignment (Goestools uses `OpenCV` resize, so an
enlarged pixel can differ by a count); the white fill at both ends of every row made black (`fillSides`: a run of 255 from the
left and from the right); the **curve** applied to the rows (`remap.ch02`); the table read. Night pixels are not treated apart:
channel 02 is dark there, the row is near 0 and the table gives the infrared grey scale. `Table2d` (196 608 octets of RGB) and `Curve` (256
octets) are validated. The result is a **visual enhancement, not a calibrated measurement**.

**Built-in tables** (`entries()`, `curve(id)`; data files made by `tools/generate_false_colour.py`, credits in
[third-party.md](../compliance/third-party.md#false-colour-tables-task-105)): `wxstar` (the Goestools default) and `wxstar-sat20`
(20 % saturation) with the curve `wxstar`; `usradioguy` (version 2.8) with the curve `usradioguy` (2022-06); `split-window`, the
SatDump split-window strip over -10 K to +10 K, made 2-D by counts on the nominal scale of channel 13 (row = channel 13, column =
channel 15; `T13 - T15 = (c15 - c13) x 250.73 / 255` K), an approximation by counts, not calibrated temperatures. Every entry
carries its `Credit`.

**Day and night (task 438).** `usradioguy-day-night` is computed from the day and the night tables (`day_and_night`); used by
`usrg-geocolor` ([why](../protocols/goes-imagery-enhancements.md)).

**USRadioguy edition (task 380).** `usradioguy-night`, `usradioguy-natural` (curve `usradioguy`), `himawari9` and `himawari9-night`
(curve of the rows `himawari9-vs`, curve of the columns `himawari9-ir`): `Entry::column_curve` is new, empty for the other tables, and
`lookup_planes` takes the curve of the columns after the curve of the rows (the white fill is made black before both). The data
files are the decoded PNG of `share/usradioguy/` of `creinemann/goestools`; credit (Carl Reinemann, Pieter Noordhuis, BSD-2-Clause,
the repository) in `Credit`, checksums and layout in
[goes-imagery-enhancements.md](../protocols/goes-imagery-enhancements.md#the-usradioguy-edition-of-goestools-task-380). The curve
`usradioguy` is also the 1-D lookup table `usradioguy-ch02` of the catalog (`Data::Octets`: each octet times 257, so an 8-bit image gets
the octet of the file back). A recipe may name `merge.columnCurve` (optional; a recipe without it is written and named as before).

**Recipe merge.** A recipe (schema 1) may carry `"merge": {"kind": "lookup2d", "table": "<id>", "curve": "<id>"|null}`
(`Recipe::merge()`, `Merge`). The `red` role is the rows source and `green` the columns source; `blue` is **not read**: the schema
has three roles, so it must name the channel of `green` with no chain (`lookup_roles`), and the Image Manager never decodes it
(`roles_read()` is red and green). The pre-chains of red and green apply as before, at the transmitted depth; the lookup follows the
alignment; the finish chain then applies to the three colour planes. `table` and `curve` are identifiers (`a-z`, `0-9`, `-`, `_`,
at most 40): `compose_with_tables` finds them through two resolvers (the built-in ones, then the imported ones), and a name nobody
has is `ComposeError::UnknownTable`. The canonical text is `lookup2d@1:<table>:<curve or ->|red=..|green=..|finish[..]`.

**`stretch`** (operation, version 1): a linear stretch in **physical units**: `from` becomes 0 and `to` the largest count, linear
between and clamped outside (`from` above `to` inverts), the value of each count read from the scale of the image (task 244; the
parameters are thousandths of the unit). It is what recipes in kelvin need ("channel 13 from 323 K to 203 K") whatever the count
range of the channel. An image with no scale is refused (`NoCalibration`), the result has no scale, and a recipe refuses it in `finish`
(`no_calibration`: the colour planes have no scale). Pointwise, so it is accepted in a role chain.

**Recipes** (`examples()`, all noted "Example, not a calibrated product. Visual enhancement"; the credit travels in `credit`):
`false-colour-fc`, `false-colour-fc-sat20`, `false-colour-usradioguy` (channels 2 and 13), `false-colour-usradioguy-night` and `false-colour-usradioguy-natural` (channels 2 and 13), `false-colour-himawari9` and `false-colour-himawari9-night` (the bands `VIS` and `IR1`), `split-window-difference` (13 and 15),
`day-cloud-convection` (red and green = channel 02 with gamma 1.70, blue = channel 13 from 323 K to 203 K) and `day-rocket-plume`
(red = channel 07 273-338 K, green = channel 08 233-253 K, blue = channel 02), besides the plain `ir-plain-7-13-15` (SatDump 7-13-15)
and `ir-plain-7-8-9` (789), and `nighttime-microphysics` (task 253, below).

**GeoColor merge** (task 381, `geocolor.rs`, `geofusion.rs`): `"merge": {"kind": "geocolor", "table", "curve", "columnCurve", "strength":
0-100, "fusion": {"gradient": "<id>" | "colours": "<id>", "strength": 0-100}}` (`Merge::GeoColor`; `strength` is 100 and the one of the
fusion 75 when absent, `fusion` is optional). It is the lookup above, with the same roles and curves, after which `paint_land` colours the land in
place and `fuse` lays the infrared colours over it. A `gradient` is a table of the catalog in kelvin and needs the scale of the
infrared (`NoCalibration`, `UnitMismatch`); `colours` (`false_colour::infrared_colours`, today `himawari9-geofusion`) is read by level.
The canonical text ends in `:land=100:fusion=gradient/ssec-cira-ch13/75`. Formulas, constants and data:
[goes-imagery-enhancements.md](../protocols/goes-imagery-enhancements.md#usrg-geocolor-and-usrg-geofusion-task-381).

- *Place and time.* The land is found with the `Georeference` of the image (`to_geographic`, new in the trait), in blocks of 16 pixels
  interpolated where that is within 0.005 degrees and pixel by pixel at the limb, and the month with the time given to
  `compose_with_tables`. Without either: `ComposeError::NotGeoreferenced`.
- *Memory.* Beyond the three planes and the two 8-bit sources: 13 MB of mask and one 11 MB tint (a second one while two months are
  blended); the fusion holds masks of one bit per pixel. Nothing is kept between images.
- *Credit.* `Recipe::credit()` is `geocolor::CREDIT` (method, NASA, Natural Earth), which the Image Manager stores with the product.
- *Recipes*: `usrg-geocolor`, `usrg-geofusion`, `usrg-geocolor-himawari9`, `usrg-geofusion-himawari9`.
- *Tests*: each formula at its thresholds, strength 0 and 1, the coast, the months on the 1st, 15th and 30th and across the year end, the
  mask against known places, the interpolated positions against the exact ones, the morphology and the blur by hand, the fusion with golden values,
  and the merge in the engine on a synthetic map.

**Difference merge** (task 253): `"merge": {"kind": "difference", "terms": {"red": T, "green": T, "blue": T}}` with
`T = {"plus": <role>, "minus": <role or null>, "from": <thousandths>, "to": <thousandths>}`. The three roles are the three sources and
carry **no chain** (`difference_roles`: a chain would change the counts and drop the scale). Every colour is `plus - minus` in the unit
of the image data function (task 244) at the **transmitted bit depth**, never on 8-bit planes (a 10-bit count at 0.25 K keeps its
0.25 K), then stretched linearly so that `from` becomes 0 and `to` 255, rounded half up and clamped (`from` above `to` inverts; the
bounds are integers in thousandths and must differ, `difference_term`). A count the scale has no value for gives 0. The engine
refuses a source with no scale (`ComposeError::NoCalibration`), sources whose scales are not in the same unit
(`UnitMismatch`; any two kelvin spellings agree) and sources that are not exactly the same size (`Shape`; the channels of a GOES scan
share a size, and a count grid is never interpolated). All three roles are read, so matching, scan tolerance and parents are those of
an RGB composition; the three 16-bit sources are alive together (about 6 octets per pixel, 177 MB at full disk) before the planes
are made. The canonical text is `difference@1:red-green:-6700:2600,green-blue:-3100:5200,green--:243550:292650|red=..|..`. The
finish chain applies to the three planes as usual.

`nighttime-microphysics` (needs channels 15, 13 and 07 of one scan, as red, green and blue roles; labelled as a visual enhancement
after the SatDump preset, credit in `credit`): red = channel 15 - channel 13 (-6.7 to +2.6 K), green = channel 13 - channel 07
(-3.1 to +5.2 K), blue = channel 13 (243.55 to 292.65 K). It is meant for the night, when channel 07 has no reflected sunlight.

**Tests**: 4 more of the difference merge in the engine (by hand in kelvin, clamping, bit depth, refusals, recipe round trip), 9 + 3 unit tests of the lookup and the tables (axes, curve, side fill, enlargement, refusals, every built-in table, the
split window), 4 of the merge and `stretch` in the engine, 4 of `stretch`, and `tests/goestools_fc.rs`: three windows of a real
GOES-19 mesoscale scan (M1, 2026-11-13 23:07:25 UTC; channel 02 2000 x 2000, channel 13 500 x 500, Goestools' `fc`, fixture
`tests/fixtures/goestools_fc_crops.bin` cut by `tools/make_goestools_fc_fixture.py`), compared over 8 x 8 block means with the same
tolerances as task 103: the result matches (see the execution log of task 105 for the measured figures); swapped axes fail the same
check. The scan is **night**: channel 02 is dark, so the daylight rows of the table and the channel 02 curve are **not** exercised
by real data (a day pair was not available).

## CLAHE (task 100)

Source of the algorithm: K. Zuiderveld, "Contrast Limited Adaptive Histogram Equalization", *Graphics Gems IV* (Academic
Press, 1994), pp. 474-485. The implementation (`operations/clahe.rs`) is our own and uses no third-party code: it is integer
only, so the same image and parameters give the same octets on every platform. It is a visual enhancement, not a calibrated
measurement: it raises the local contrast and also the noise of a flat area.

- **Tiles.** `tilesX` by `tilesY` tiles (band `i` of `n` pixels in `p` parts is `i*n/p .. (i+1)*n/p`); a grid larger than the image is
  reduced to one tile per pixel. The counts of tiles are a property of the grid, not of the pixels, so the preview of a reduced image
  and the stored version of the full image use the same grid.
- **Histogram.** One bin per count up to 12 bits (256 at 8 bits, 1 024 at the 10 bits of the ABI channels); at 13 to 16 bits 4 096 bins,
  and the mapping is interpolated linearly inside a bin back to the full resolution, so the output keeps the whole depth.
  Fill samples are left out of the histogram of their tile and are not changed; the output range avoids the fill count (as
  `equalize`). A tile with no valid sample maps every value to itself.
- **Clip.** Every bin is cut at `clipLimit` times the mean count of a bin (`n / bins`, at least 1); the cut counts are given back to all
  bins evenly, the remainder one by one at an even stride (a single pass, as the reference implementations). The mapping is
  `low + round(cdf * (high - low) / n)` over the clipped histogram. A low limit is gentle (1.00 is almost the identity), a high one is
  close to a plain tile-by-tile equalization. A tile with many more bins than pixels (a tiny image) is clipped to one count per bin and
  so changes little: the default grid is meant for images of thousands of pixels.
- **Interpolation.** A pixel is mapped by the mix of the mappings of the four tile centres around it, with weights in 1/65 536 computed
  from the integer positions of the centres (twice the position, so an even band has its centre on a half pixel); beyond the first and
  the last centre the nearest tile is used. There is no seam at a tile border (tested against the tile-by-tile result, which jumps by
  almost the whole scale where the interpolated one steps by under 30 counts). A tile without valid sample contributes its identity
  mapping, so the pixels next to a large missing area are mixed with unchanged values.
- **Memory.** In place, from top to bottom: the histograms are made for **one row of tiles** at a time and only the mappings of the two rows
  of tiles around the pixel row being written are kept, because the rows a histogram needs are not yet written when it is made.
  `Clahe::working_bytes` gives the working memory beyond the image: `2 * tilesX * levels * 2` (mappings) + `tilesX * bins * 4`
  (counters) + 40 octets per column; about 240 KiB for a full disk with the default grid at 10 bits, 17 MiB at most (64 tiles across,
  16 bits), never a function of the number of pixels.
- **Control.** `apply_controlled` asks `cancelled` every 32 rows and between rows of tiles, and reports progress by rows.
- **Colour.** `Clahe::apply_luminance` takes an 8-bit RGB or RGBA image: the luma is `Y' = (2126 R + 7152 G + 722 B) / 10 000` (BT.709
  weights on the encoded values, no linearization, because that is the luma the viewer shows); CLAHE is made on it and every pixel's R, G
  and B are multiplied by `Y'out / Y'` (rounded, clamped to 255), which keeps the proportions of the channels (the hue of an unclipped
  pixel); a saturated pixel that the ratio pushes over 255 loses saturation, a black pixel becomes the gray of the new luma, alpha is
  untouched. **Not reachable from a chain yet:** every operation takes a grayscale image and a step that makes a colour image is the last
  one (`ChannelRule`), and in a composition CLAHE is refused in `finish`; the function is for a caller of the crate and for the day a chain
  can enhance a colour result (it needs a channel rule that takes colour and the form of the interface to allow a step after a colour one).

Measured (Windows x86_64, release build, one thread; `cargo bench -p swr-image-proc --bench clahe`, 8 x 8 tiles): 1 356 x 1 356 at 10 bits
0.01 s, 2 712 x 2 712 0.04 s, 5 424 x 5 424 0.16 s (about 180 Mpx/s; 32 x 32 tiles 0.17 s). Peak working set of the whole process for the
5 424 x 5 424 10-bit run, read from outside: 60.6 MiB against 60.3 MiB for a process that only makes the image, so the extra is under 1 MiB.
On a real GOES-19 full disk (channel 13, 5 424 x 5 424, 8 bits, 2026-11-14) through the Image Manager: preview at 2 048 px 0.53 s, stored
version 2.0 s (decode, CLAHE, encode and write), no seam visible, the space around the disk unchanged. **Not measured:** a Raspberry Pi (the
time scales with the clock and the memory bandwidth; the working memory does not change).

## Composites (task 247)

Two **colour renditions of one scan** become one picture (`composite`, pure like the rest of the crate: no file, thread or clock,
integer arithmetic only, so the same inputs give the same octets on every platform). A rendition is what the crate already makes: a
**composition** of channels (`compose::Recipe`: the false colour of task 105, an RGB) or **one channel through a chain that ends in a
colour step** (a gradient, a colour map). A `CompositeRecipe` (schema version 1, data) names the `base` and the `top` rendition and the
`mode`:

| Mode | JSON | What it does |
|---|---|---|
| `blend` | `{"type": "blend", "opacity": 5500}` (hundredths of a percent, 0 to 10 000) | The top over the base at the opacity (Porter-Duff *over* on 8-bit straight alpha, in integers: `out = (base * (D - a) + top * a + D / 2) / D` with `a = alpha_top * opacity`, `D = 255 * 10 000`). If the top has an alpha channel (a transparent gradient) its own alpha counts too; a base with alpha keeps an alpha channel in the result. 0 is the base, 10 000 an opaque top |
| `layer` | `{"type": "layer", "key": {"type": "alpha"}}` or `{"type": "layer", "key": {"type": "colour", "colour": "#000000", "tolerance": 24}}` | Only the coloured part of the top lies over the base. `alpha`: the alpha channel of the top says what is empty (a transparent gradient: the warm side transparent, `satdump-ir-transparent`); a top with no alpha channel is refused (`NoTransparency`). `colour`: a pixel of the top within `tolerance` of the key colour on **every** channel is transparent (the usradioguy.com `-transparent black -fuzz` step) |
| `dayNight` | `{"type": "dayNight", "twilightLow": 0, "twilightHigh": 80}` (tenths of a degree of sun elevation, -180 to 900) | The base is the day side, the top the night side; the weight of the day is `clamp((e - low) / (high - low))` in 1/65 536 (0 at or below `low`, 1 at or above `high`, linear between), `out = (day * w + night * (65 536 - w) + 32 768) >> 16` per channel. A pixel **off the disk** is night. Default 0 to 8 degrees, as the *False Color IR Merge* of SatDump |

Both renditions must be 8-bit colour images **of the same size**; a difference is refused (`Shape`), never stretched (the HRIT channels
are all 5 424 x 5 424). All the arithmetic is on the **encoded** 8-bit values, without linearization, the way the community products are
made: a blend is a visual enhancement, not a radiometric mix.

- **Recipe.** `{"schema": 1, "name", "description"?, "base": R, "top": R, "mode": M}` with `R` = `{"composition": <recipe of task 104>}` or
  `{"channel": "13", "chain": [...]}`. Unknown members, an opacity or elevation out of range, a twilight with `low >= high`, a bad key colour, a
  chain that does not end in a colour step (`not_colour`) or that moves the picture (`crop`, `rotate`, `flip`: `geometry_in_rendition`) are
  refused with the path of the member (`mode.opacity`, `top.chain[0]`, `base.composition.roles.red.channel`) and a stable code. The
  canonical text (`composite@1|base=...|top=...|mode=blend{opacity=5500}`) leaves out the name and the description, so a renamed recipe is
  the same version.
- **Slots and matching.** `slots()` lists every source image the recipe reads, base first, each as `base.red`, `base.green`, `top`, ... (`Slot`: part,
  role in a composition, channel). `match_slots` applies the rules of the composition of task 104 to any number of sources: originals only, complete,
  with a channel, satellite and region, the same satellite and region as the first slot, scan times within 60 s (the spread of all of them), and the
  channel the recipe asks for. A refusal names the slot and the reason (`MismatchReason`, the same codes as the composition). The same source may feed
  two slots (channel 13 is the green role of the false colour and the top of the layer).
- **Sun elevation.** `ElevationGrid` holds the elevation (tenths of a degree) on a grid of one sample per `SUN_STEP` = 16 pixels and interpolates it
  bilinearly (the elevation changes by a fraction of a degree in 16 pixels); a sample off the disk is `OFF_DISK`, a pixel with some valid neighbouring
  samples takes their weighted mean (a thin rim of the limb is therefore not turned to night), one with none is off the disk. The Image Manager fills
  it from the navigation of the image (task 245) and `sun_elevation` at the scan start time.
- **Built-in recipes** (`composite::examples()`, labelled *Visual enhancement, not a calibrated product.*, with the credit of every table):
  `fc-ir-cold-tops-blend` (the false colour with the enhanced infrared of channel 15 at 55 %), `fc-ir-cold-tops-layer` (only the cold tops of channel
  13, `satdump-ir-transparent`, over the false colour), `fc-day-ir-night` (the false colour by day, channel 13 `satdump-ir` by night, twilight 0 to 8
  degrees). The false colour is the one of task 105 (the wx-star table). **Not implemented: the night underlay (city lights)**: the task allows it only if
  its license is confirmed and its size fits the profiles, and no such data was confirmed; the night side is the infrared rendition alone, as the task says.

Tests: `composite/tests.rs`, 17 unit tests (exact pixels of blend, alpha, layer on alpha and on a colour key, a base with alpha, the day weight against the
elevation, the grid on a linear field and off the disk, every refusal of the recipe and of the matching with its field and code, the examples valid and
round-tripping).

## Map overlays (task 246)

Country borders with coastlines and lakes, the lines of states and provinces and a latitude and longitude graticule over an image in its
native projection: as vectors for the viewer and as the `overlay` operation that burns them into a derived version. Nothing is fetched at run time.

- **Data** (`map`, `data/map_lines.swrmap`, 309 114 octets, made by `tools/generate_map_data.py`): the lines of the Natural Earth 1:50 000 000 shapefiles
  *Admin 0 - Countries* and *Admin 1 - States, Provinces*, both **with the lakes cut out** (public domain, version 5.1.1, downloaded on 2026-11-19 from
  `naciscdn.org/naturalearth/50m/cultural/`; SHA-256 of the two `.shp` in the script output; credit in [third-party.md](../compliance/third-party.md#map-data-task-246)).
  The rings of the polygons become lines: every edge is kept once (a border shared by two countries is written once), the artificial edges of the cut
  at the antimeridian and along the South Pole are dropped, and the second layer keeps only the edges the first one does not have, so the states layer is
  the internal lines and a toggle never draws a coastline twice. Layer 1 has 2 062 polylines of 83 464 points, layer 2 has 1 803 of 19 665. The format (documented in the
  script) is a magic, then per layer polylines of zigzag-varint deltas in thousandths of a degree; `map::data()` decodes it once, refuses a damaged file (no read beyond the end) and a test
  decodes the packaged file. The graticule (`Layer::Grid`) is generated: the parallels and meridians that are multiples of 1 to 30 degrees, a point every degree.
- **Georeference** (`Georeference`, attached to an `Image`): `to_pixel(latitude, longitude)` in the pixels of the **full-size** original (`None` beyond the limb), its inverse `to_geographic(column, line)` (task 381), `size()`
  and a `key()` for caches. `swr-image` implements it with the native navigation of task 245 and attaches it to the original it decodes only when the record's navigation is
  that of an image of that size. It is kept by the operations that keep the pixels (those that change counts, and the reduction for a preview, which then works in
  proportion), and **dropped by crop, rotate and flip**, as the scale of the counts is dropped by an operation that changes them. Since task 249 a colour result made pixel
  for pixel (`gradient`, `colormap`) **keeps** it (`Image::with_georeference` accepts a colour image), so the borders can follow a colour step.
- **Projection** (`map::project`): a line is sampled every half degree (a straight edge of the data is a curve on the image), each sample goes through the georeference, a run **ends on the limb**
  (found by bisection, 18 steps) where the line leaves the disk and a new one starts where it comes back. `map::projected` keeps the result of the last 12 (navigation, layer, step) in
  a process-wide cache keyed by `Georeference::key`, so the same satellite, region and navigation share the work. `simplify` (Douglas-Peucker) and `clip_to_view` prepare the vectors of the viewer.
- **Drawing** (`map::draw`): an anti-aliased stroke of any width, the coverage of a pixel `clamp(width / 2 + 1 / 2 - distance, 0, 1)` from the distance of its centre to the segment, blended at an
  opacity with integers (`new = (old * (D - a) + target * a + D / 2) / D`). A line is drawn in stretches of at most 96 points with one coverage buffer of the stretch (the largest coverage of its segments,
  so a joint is not drawn twice), so the memory is that of a stretch. Pixels equal to the fill count of an incomplete image are not drawn on and a result is never the fill count.
- **Operation `overlay`** (version 1; since task 249 `ChannelRule::Any`: grayscale or colour in, the same kind out): `borders` (default on), `states`, `grid` (off), `gridStep` 1 to 30 degrees (10), `colour` `white` | `black` | `gray` (the maximum, the minimum or
  the middle of the scale), `width` 0.3 to 10.0 px (tenths, 1.0) **in pixels of the full-size image** (a reduced preview draws the proportional width), `opacity` 0 to 100 % (100). At least one layer is needed.
  An image with no georeference, or whose pixels an earlier step moved, is refused with the new `OperationError::NoGeoreference` (`no_georeference` in a recipe). In a composition it is `Kind::Positional`: refused
  everywhere (`positional_in_composition`), because a source of a composition is not georeferenced; the rules of task 249 draw the borders on a composition with a chain applied **after** it (the
  georeference of the source of the result's size, [swr-image.md](swr-image.md#automatic-enhanced-products-task-249)). **Colour (task 249):** on an RGB or RGBA image `white`, `black` and `gray` are 255, 0 and 128 in
  each colour channel (`map::draw_color`), the alpha of an RGBA image is blended towards opaque under the line, and no fill count applies. The colour of the lines is white, black or gray.
- **Accuracy.** That of the navigation (about one pixel, task 245) and of the 1:50 000 000 data (a few kilometres, 1 to 3 pixels at 2 km).

Measured (Windows x86_64, release build): on the real GOES-19 full disk of 2026-11-14 (channel 13, 5 424 x 5 424, 8 bits) through the Image Manager the burn-in of borders and states is a preview at 2 048 px in 0.61 s and a stored
version in 2.1 s (decode, projection, drawing, encode, write); the viewer layers (3 layers, 27 735 points after simplification to 0.3 px) are made in 7 ms once projected. **Landmarks:** four coastline points read by eye on that image (task 245) are
within 1.5 pixels of the borders layer (tolerance 3); the lake is a shore within 20 pixels of its centre.

Tests: `map/tests.rs` (24: the packaged data decoded and checked, a damaged file refused, coastline vertices near known points, the graticule, the cut at the limb with its ends on it and two runs for a line that leaves and returns, a long edge following its curve, the cache returning the same
`Arc` per navigation, simplification, clipping to the view, exact pixels of a one-pixel line, a line between rows, opacity, a wide line, a diagonal, the scale of a reduction, the fill, and the operation: layers, colours, grid step, determinism, refusals, a crop dropping the georeference, a reduced preview
in proportion, the composition rule).

## Legend and caption band (task 248)

A colour picture is read through its legend, so the crate makes one. `legend.rs` holds the **`Legend`** (a `Gradient` with the range it
covers and its unit), the **`Facts`** (the values a caption can use: `satellite`, `product`, `channel`, `region`, `time`, `recipe`,
`station`; a field the image does not have is empty) and the **nice ticks**. Both ride on the `Image`: `Image::legend()` is set by the
`gradient` operation (from its stops, in the unit of the gradient) and by the `colormap` operation (from its colour list spread over the
counts, in the unit and values of the scale of the image when it has one, else in counts), on a colour image only; `Image::facts()` is
attached by the Image Manager to the original it decodes and is kept by every step that keeps the counts. A legend therefore comes from
**the definition that made the colours**, never from a second copy.

**Ticks** (`Legend::ticks(max)`): at most `max` (2 to 12) values at 1, 2, 2.5 or 5 times a power of ten in thousandths of the unit,
integer arithmetic only, with the number of decimals the step needs; a temperature in kelvin also carries its value in degrees Celsius
(rounded as the step allows, never `-0`). A **hard step** (two stops a thousandth of the unit apart or less with different colours,
as the 238 K step of the Goestools gradient: 237.999 K cyan, 238 K grey) is a tick of its own, drawn longer, and a nice value that would
sit on top of it is left out; `Legend::hard_steps()` lists them. The bar is drawn from `Legend::color_over`, so the step is a step.

**`annotate`** (`operations/annotate.rs`, version 1) appends a **band below** (`position` `bottom`) or **to the right of** (`right`) the
image and never draws over it: the pixels of the image are the first rows (or the first part of every row) of the result, byte for byte.
Its channel rule is `ChannelRule::Any` (JSON `any`): it takes a grayscale or a colour image and gives the same kind, so it is the one
step that can follow a colour step (`Chain::from_json` and `Chain::apply` allow it; any other step after a colour step is still
`ColourInput`), and it keeps the bit depth of a grayscale image (the band uses the dark or light level of the depth). Parameters: `legend`
(boolean, default on), `caption` (boolean, default on), `template` (text of at most 240 octets, lines with `{field}`; empty is
`{satellite} {product} {region} {time}`; an unknown field or an open brace is refused when the chain is checked), `style` (`dark` or
`light`) and `language` (`en` or `pt-BR`: the burned-in words, the decimal comma and the visual-enhancement note). A **grayscale** image has
no legend (its band is the caption); a **colour image with no legend** (a composition, a two-dimensional false-colour table) gets the
caption and the line *Visual enhancement*, never a scale; when neither a legend nor a caption line remains the step is refused. The size of
the text follows the size of the image (the width of a bottom band, the height of a right band, from 1 to 8 pixels per font unit), so the
preview of a reduced image shows a band of proportional, not identical, size. An image narrower (bottom) or shorter (right) than 96 pixels
is refused. The result has no scale, fill, georeference or legend (the band changed the size, and the legend is in the picture).
A composition recipe refuses the step like the map overlay (it is a presentation step, `Kind::Positional`).

**The font** (`font.rs`): a 5 x 7 pixel bitmap font drawn for the project (original work, GPL-3.0-or-later, no third-party glyphs):
printable ASCII, the degree sign and the accented letters of Portuguese, Spanish, French and German as the base letter with a mark
(acute, grave, circumflex, tilde, diaeresis, cedilla); any other character is `?`. It needs no rasterizer and **no dependency**
([dependencies.md](../development/dependencies.md), [licensing.md](../compliance/licensing.md#inventory)); the same octets come out on
every platform. It is the only font of the operations; the watermark has [its own](#watermark-task-394).

Tests: the ticks and the 238 K hard step of the Goestools channel 13 gradient, the colour map legends over counts and over a scale,
number formatting, caption templates (`legend.rs`); the glyph table (`font.rs`); the band below and to the right with the image area byte
for byte, band dimensions that follow the image, the visible step in the bar, a gray 10-bit image, the visual-enhancement note, template
checks, the follow-a-colour-step rule of a chain (`annotate.rs`).

## Animation export, the pure part (task 222)

`animation/` holds what an exported animation needs that is pure (nothing here reads a file, spawns a thread or a process
or looks at the clock; the reading of the frames, the MP4 program, the job queue and the storage are the Image Manager's,
[swr-image.md](swr-image.md#animation-export-task-222)). The task listed `job.rs`, `gif.rs`, `mp4.rs` and `frames.rs`
here; the MP4 process and the frame reader are in `swr-image` because this crate promises no process and no file.

| Module | What it holds |
|---|---|
| `job` | `Format` (`gif`, `mp4`), `Output` (`format`, `fps` 1 to 20, `max_side` from 256 to the preview side, `dwell_last_ms` 0 to 2 000) and its `validate` (the member at fault is named), `fitted` (the frame size at `max_side`: the proportion kept, never enlarged), `MAX_QUEUED_JOBS` (4) |
| `palette` | `Histogram` (the colours of sampled frames at 5 bits per channel) and `Palette`: the 256 grays for a single-channel frame, or a **median cut** to at most 256 colours for a colour one, one global palette for the whole animation, applied **without dithering**: the same colour is the same index in every frame, so a still area never flickers, and the build is deterministic. The error is at most 4 levels per channel from the 5-bit cell plus the palette's own: measured on a smooth gradient a mean of at most 8 and a worst case of at most 32 levels of 255 (the test bound) |
| `gif` | `GifWriter` over the `gif` crate (0.14.2): a global palette, every frame the whole picture, an infinite loop (`NETSCAPE2.0`), the delay of a frame from the speed (`round(100 / fps)` hundredths, at least 2: browsers show 0 and 1 as 10) plus the hold of the last frame, a counter of the octets written so a caller stops an export that grows too large between two frames, `write_frame_delay` (a frame with its own delay: the copy of an exported file keeps the times of the original, task 395), and `AnimationError` |

The palette method was evaluated for size and flicker (task text): **one global palette** from up to 8 evenly spaced
frames (16 384 pixels of each) was chosen over per-frame palettes (a larger file, one table per frame, and a colour that
changes index from frame to frame) and over NeuQuant (slow, order dependent). A single-channel image keeps its 256 gray
levels exactly. Tests: `animation::` in this crate (13 of task 222).

### Panels, transitions and contact sheets (task 250)

Two more modules, also pure (the frames are read and the jobs run in [swr-image.md](swr-image.md#comparison-animations-and-contact-sheets-task-250)):

| Module | What it holds |
|---|---|
| `layout` | `Layout` (`side` = 2 panels, `grid2x2` = 2 to 4, `grid3x3` = 2 to 9; `fits(n)`), `sheet_grid(n)` (the grid of a contact sheet of n pictures, as square as it can be and wider than tall), `geometry(grid, frame, max_side)` (the **common scale**: every cell has the same picture size, never larger than the frame and with the proportion of the first line's frame, a label strip above it, the whole picture within `max_side`; a cell under `MIN_CELL_SIDE` = 64 pixels is `TooSmall`), `match_times(reference, other, tolerance)` and `Plane` (an 8-bit gray or RGB picture with `blit`, `fill`, `label` and `gap_tile`) |
| `transition` | `Style` (`crossfade`, `wipe`), `Timing` (speed, hold, duration), `frame_counts`, `crossfade_weights(steps)`, `wipe_positions(width, steps)`, `moments(scans, timing)` (the frames of the whole animation: for each scan the first rendition held, the change, the second held), `crossfade` and `wipe` on two planes, `MAX_OUTPUT_FRAMES` = 900 |

**Matching.** `match_times` pairs each frame of the reference line with the frame of another line whose scan time is the closest and within the
tolerance (`SCAN_TOLERANCE`, 60 seconds, inclusive: the tolerance the RGB composition of task 104 uses), each frame used once (the closest pair
wins, the earlier on a tie); a reference frame with none gets `None`, a **gap**, and is never given a frame of another time.
**Labels** are drawn with the bitmap font of task 248 (white on black, cut with `..` when too long). **Weights** are integers in 256ths of the second
picture; the frames of a change lie strictly between the two held pictures (`weight(i) = 256 * i / (steps + 1)`), so the first and the last picture of a
scan are always seen unmixed; a cross-fade is `(a * (256 - w) + b * w + 128) / 256` per sample and a wipe copies the columns before the edge from the
second picture. Tests: `animation::layout` (9) and `animation::transition` (7): the grids and capacities, the geometry fitting the longest side with
equal cells, the matching with gaps, the tolerance, one scan per frame, the labels, the weights and wipe positions frame by frame.

## Watermark (task 394)

`src/watermark/` ([ADR-043](../architecture/decisions/ADR-043-watermark.md)): a mark drawn over a whole image. It is not an operation of
a chain: it never makes a derived version, only the marked copy written by [swr-image](swr-image.md#marked-files-task-394).

- **`Profile`** (`profile.rs`): the content, format, effects and placement, all lengths as fractions. `canonical(station)` is its stable text
  form, the input of the hash that names marked files; it starts with `ENGINE_VERSION`, **to be raised by any change that draws the same
  profile differently**. `expand(text, facts)` replaces the fields of `FIELDS`; a field with no value is empty, an unknown one an error.
- **`Overlay::render(profile, facts, logo, width, height)`** draws the mark once for one output size. `blend(samples, channels, max)` lays it on
  8- or 16-bit gray, RGB or RGBA samples of that size: an animation renders once and blends each frame. `mark(image)` does it for an
  `Image`: a gray image keeps its depth under a gray mark (`is_neutral`) and becomes 8-bit RGB under a coloured one; fewer than 8 bits
  become 8; a transparent pixel under the mark takes the mark's colour and opacity.
- **Animations (task 395):** the overlay of an animation is rendered once for the size of the frames and blended into each frame before the palette (GIF) or the encoder (MP4); `bounds()` gives the rectangle the palette counts again.
  Decisions: [ADR-043](../architecture/decisions/ADR-043-watermark.md#animations-task-395); jobs: [swr-image.md](swr-image.md#marked-animations-task-395).
- **Layout:** lines are wrapped to the rectangle, a size of 0 is the largest that fits, a larger one is reduced. The logo is scaled with a
  triangle filter. The mark is anchored in the rectangle and moved inside the image. `repeat` covers the image in straight rows and columns.
- **Bounds:** the layer covers only the rectangle of the mark and at most `MAX_LAYER_PIXELS` (4 Mi) pixels (a larger mark is drawn smaller and enlarged while blending); a logo has at most `MAX_LOGO_SIDE`
  (2048) pixels a side. A mark that would draw nothing is `WatermarkError::NothingToDraw`, never an unmarked image.
- **Fonts** (`font.rs`, `assets/fonts/`): Sora and JetBrains Mono, regular and bold, Latin and extended Latin, converted to TrueType from the
  packages the interface uses; a character outside them is `?`. No kerning.

Tests: `src/watermark/tests.rs` (places, two resolutions, opacity, shadow, outline, logo layouts, clamping, 8 and 16 bits, gray, RGB and RGBA,
repeat, canonical form).

## Registry

`Registry::standard()` lists the operations of the build in the order the interface shows them: `invert`, `crop`, `rotate`,
`flip`, `levels`, `brightness`, `contrast`, `gamma`, `sharpen`, `median`, `gaussian`, `bilateral`, `equalize`, `percentile_stretch`, `clahe`, `overlay`, `stretch`, `lut`, `colormap`, `gradient`, `annotate`. `get(id)` and `infos()`. A later task adds an operation by adding it to the list in `registry.rs` and
writing its unit in `operations/`; the API, the forms of the interface and the stored chains need no change.

## Errors

The crate has no error codes of its own: the Image Manager and the Web API turn a `ChainError` into
`image.invalid_chain` with the field `chain[<step>]`, `chain[<step>].id`, `chain[<step>].version` or
`chain[<step>].parameters.<name>` ([swr-api.md](swr-api.md#endpoint-reference)).

## Tests

113 unit tests and 2 integration tests, no hardware. Task 104 (50 unit tests, `compose`): synthetic channels merged to exact
pixels (also at 10, 2 and 16 bits against the display mapping), the pre-chain per role at the transmitted depth (the same
levels give 51 at 10 bits and 50 after the conversion), the finish chain per channel (levels, invert, crop, rotate, flip),
the enlargement worked out by hand (an axis of 2 to 4 pixels, a 2 x 2 plane to 4 x 4, odd sizes 3 to 5 and 5 to 3), equal sizes as
the identity (also for reduced images), the grid of the first largest source, shapes refused naming the role (a different
proportion, orientation, one pixel of tolerance), a missing, a colour and a failing source, determinism, cancellation at every
question, the lazy loader; the matching (every refusal and its role, the order of the rules, the tolerance at exactly 60 s and
at 60.001 s, the spread of the three times, extreme values, channels as numbers); the recipe (every refusal with its `field` and
`code`, the round trip, the canonical text and what it leaves out, the classification of every registry operation); the
examples (each one valid, labelled, with the channels HRIT carries, and composing). Task 103: the formats (every table read, sorted and written back, every
refusal, the Goestools blocks, the hard step at 238 K, HSV by the short arc, alpha, strips), the catalog (every entry with its
origin and license, the preset lists equal to the entries, the gradients equal to their sources), each operation per bit
depth, the refusals (no scale, a scale another step dropped, a unit that is not kelvin, a table that cannot be read, a step
after a colour step), and `tests/goestools_ch13.rs`: the gradient `goestools-ir` on three 128 x 128 windows of a real
GOES-19 channel 13 against the `ch13_enhanced` image of the owner's Goestools of the same scan (fixture
`tests/fixtures/goestools_ch13_crops.bin`, cut by `tools/make_goestools_fixture.py`). Both sources are JPEG, so the
comparison is over 8 x 8 block means; tolerance: every block within 24 of Goestools in every channel and 98 % within 10
(measured 98.4 % to 99.6 % within 10, 100 % within 16, mean difference 1.6 to 2 counts). The test also fails for a
different gradient and for a scale that runs the wrong way, so it can tell. The windows contain no map lines. Earlier tasks:
25 unit tests: the image (shape and range refusals, the display mapping equal to the renditions', the area
average and the edge of an odd size, no enlargement); the parameters (defaults, every refusal); each operation against a
reference output (invert at 8 and 10 bits and as an involution; crop on numbered pixels, the same fractions at 100 x 80 and at
1000 x 800, margins that leave nothing; the three rotations and four quarter turns giving the original; the three flips; levels
at 8 and at 10 bits with the rounding worked out in the test, the default points leaving the image unchanged, the refusals);
the chain (read, checked, written back with every parameter and the canonical text; every refusal with its step; **the same chain
on the same image gives the same image**; an empty and a cancelled chain; a failing step naming its position; a reduced image
giving the geometry of the full one); the registry. The integration through the real store is in
[swr-image.md](swr-image.md#tests-task-096) and, for the tables, in [swr-api.md](swr-api.md).

**Histogram and fill values (task 099).** `Histogram::of(&Image)` counts every count of the bit depth (one counter per count, 65 536 at 16 bits) and `binned(n)` groups
them for a chart. The image carries an optional **fill count** (`Image::fill`, `with_fill`): the count that stands for the lines of an incomplete image that were never
received (`image.fill_value` of the record, 0 for GOES HRIT). The Image Manager sets it only for an incomplete image whose missing lines are known (the row mask of the
coverage); a complete image has none, so every sample counts. Samples equal to it are left out of the histogram (`excluded`) and out of the statistics of `equalize`,
`percentile_stretch` and `clahe` (of each tile), are not changed by them, and the valid samples are spread over `1..=max` (a fill of 0) or `0..=max - 1` (a fill at the top), so a result is never
taken for fill. Geometry (`crop`, `rotate`, `flip`) and the reduction for a preview keep the fill count; an operation that changes the counts drops it, so a chain that
wants the missing lines left out puts the histogram operations before them. The fill count is a value, not a position: a received sample equal to it in an incomplete image
cannot be told from fill and is left out too, and the reduction for a preview averages a box that holds both.

**Control (task 102).** `Operation::apply_controlled(image, params, &Control)` is the long-running entry: `Control` holds a
`cancelled` query and a `progress` callback (thousandths of the step). `median`, `gaussian` and `bilateral` ask at least once
per row (the Gaussian once per strip of 64 rows) and end with `OperationError::Cancelled` (a chain turns it into
`ChainError::Cancelled`); every other operation keeps the default, which calls `apply`. `Chain::apply_controlled` reports the
progress of the whole chain, each step weighing the same.

**Task 100 tests** (`operations/clahe.rs`, 20 unit tests, and `benches/clahe.rs`): the reference output of one tile with no clipping (the global cumulative mapping worked out by hand), the clip limit (a low limit changes the image less, the clipped histogram keeps its total), contrast raised at 8, 10, 12 and 16 bits, no seam at a tile border (compared with the tile-by-tile result, which jumps), the interpolation weights at the centres, an unequal split and a grid larger than the image, a flat image, determinism, fill samples left out and unchanged and never produced, a tile without a valid sample, cancellation and progress, the colour path (the proportions of R, G and B, alpha kept, black), the working memory formula, and the composition rules (`clahe` accepted in a role chain, refused in `finish`).

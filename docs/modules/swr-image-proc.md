# swr-image-proc

Image Processing Engine (`crates/swr-image-proc`), layer 3 ([modules.md](../architecture/modules.md)).

## Purpose

The enhancement framework (task 096): a **pure, parameterized and deterministic** operation contract, the
operation chain that applies several of them one after the other, and the first operations. Nothing in this
crate reads or writes a file, opens a database, spawns a thread or looks at the clock; the Image Manager
([swr-image.md](swr-image.md#enhancement)) decodes an original, runs the chain on a worker thread and stores the
result as a **derived version**. An original is never modified ([image-manager.md](../requirements/image-manager.md#preservation-of-originals)).

## Layer and allowed dependencies

Layer 3. May depend on: `swr-core` (the module descriptor). External crate: `serde_json` (a chain is JSON), already
in the workspace ([dependencies.md](../development/dependencies.md)); no new dependency was added. Enforced by
`crates/app/tests/dependency_direction.rs`. `swr-image` and `swr-api` depend on it.

## Exclusive resource

None. It holds no state.

## Current state

`Available` (task 096): the contract, the chain, the registry and the operations invert, crop, rotate, flip, levels
and gamma (task 098), and since task 103 the lookup table, colour map and gradient operations with their catalog
([Tables](#tables-task-103)). Tasks 097 and 099 to 105 add operations to the registry; task 106 records the processing
history. Every operation takes a grayscale image (`ChannelRule::Gray` or `GrayToColor`); the colour map and the gradient
are the only ones that make a colour image, so one of them ends a chain, and the RGB composition (task 104) extends
the rules.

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
    fn channels(&self) -> ChannelRule;      // Gray, or GrayToColor for the colour map and the gradient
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
`Chain::makes_color()` says whether the result is a colour image. `Chain::apply` applies the steps in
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
| `gamma` | `gamma` 0.10 to 10.00 (an integer count of hundredths, default 1.00) | `out = max * (in / max)^(1 / gamma)` rounded to the nearest count: above 1 brightens the mid-tones, below 1 darkens them, 1 changes nothing, 0 and `max` are kept and the mapping is monotonic. A table of `max + 1` entries is built per call for the bit depth of the image (`operations/lut.rs`: `build_lut` and `apply_lut`, reused by the LUT task 103) |

| `lut` | `preset`: `custom` or a curve of the catalog (default `identity`); `custom`: a lookup table as text | Every sample is replaced by the entry of a one-dimensional table, **spread over the input range** (linear between entries) and **scaled to the output range**, so the same table serves 8, 10 and 16 bits and the image keeps the bit depth it was transmitted with. Built once per call as one entry per count (`build_lut`, `apply_lut`). Gray in, gray out |
| `colormap` | `preset`: `custom` or a map of the catalog (default `viridis`); `custom`: colours as text | A single channel becomes an **8-bit RGB** image: each sample looks up a list of colours spread evenly over the input range of its bit depth. The input is not read as a physical value |
| `gradient` | `preset`: `custom` or a gradient of the catalog (default `goestools-ir`); `custom`: a gradient as text | A single channel becomes an RGB image (**RGBA** when a stop is not opaque) by the colour its **physical value** has in a gradient: colour stops in the unit of the value, linear RGB (or HSV) interpolation between neighbouring stops, the end colours outside them, two stops a thousandth apart a hard step: the semantics of the Goestools gradient. Needs the scale of the counts: an image with none is refused (`NoCalibration`), a temperature gradient on values that are not kelvin is refused (`UnitMismatch`; only the kelvin is told apart from the other units) |

**Physical values.** An operation that changes the counts (invert, levels, gamma, a lookup table) drops the scale of the
record (count to value, task 244): a derived version has no calibration and the viewer does not offer the value under the
cursor for it, and a gradient after such a step is refused. Crop, rotate and flip keep it.

## Tables (task 103)

The tables of the three operations are data in two forms: the **built-in catalog** (`catalog`) and the **text formats**
(`format`) of the `custom` parameter and of the imports of the Image Manager.

**Catalog.** `catalog::entries()` lists 27 tables, each with an identifier (the value of `preset`), a title, a description,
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

## Registry

`Registry::standard()` lists the operations of the build in the order the interface shows them: `invert`, `crop`, `rotate`,
`flip`, `levels`, `gamma`, `lut`, `colormap`, `gradient`. `get(id)` and `infos()`. A later task adds an operation by adding it to the list in `registry.rs` and
writing its unit in `operations/`; the API, the forms of the interface and the stored chains need no change.

## Errors

The crate has no error codes of its own: the Image Manager and the Web API turn a `ChainError` into
`image.invalid_chain` with the field `chain[<step>]`, `chain[<step>].id`, `chain[<step>].version` or
`chain[<step>].parameters.<name>` ([swr-api.md](swr-api.md#endpoint-reference)).

## Tests

63 unit tests and 2 integration tests, no hardware. Task 103: the formats (every table read, sorted and written back, every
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

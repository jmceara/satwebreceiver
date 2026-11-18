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

`Available` (task 096): the contract, the chain, the registry and the operations invert, crop, rotate, flip and
levels. Tasks 097 to 105 add operations to the registry; task 106 records the processing history. Grayscale images
only: an operation declares the channels it takes (`ChannelRule::Gray`), and the RGB composition (task 104) extends
the rule.

## The image

`Image`: a grayscale raster of 1 to 16 **significant bits** per sample, kept in 16-bit cells row by row, at most
`MAX_PIXELS` (36 Mpx: a 5424 x 5424 full disk is 29.4 Mpx; two buffers of two octets per pixel are alive at once).
The significant bits are the depth the image was **transmitted** with (a 10-bit image in a 16-bit PNG has `bits` 10):
an operation never changes them, and nothing is reduced to 8 bits except for the picture a screen shows
(`display_samples`: `value >> (bits - 8)` above 8 bits, unchanged at 8, spread over 0 to 255 below, the mapping of the
renditions of [swr-image.md](swr-image.md#renditions)). `reduced(side)` makes the image smaller by an area average, for
the preview; it never enlarges.

## Operation contract

```rust
pub trait Operation: Send + Sync {
    fn id(&self) -> &'static str;          // lowercase letters, digits and `_`; stored in every chain
    fn version(&self) -> u32;               // a change of behaviour is a new version
    fn parameters(&self) -> Vec<ParamDescriptor>;
    fn bit_depth(&self) -> BitDepthRule;    // Preserved
    fn channels(&self) -> ChannelRule;      // Gray
    fn check(&self, params: &Params) -> Result<(), OperationError>;   // parameters that only make sense together
    fn apply(&self, image: Image, params: &Params) -> Result<Image, OperationError>;
}
```

- **Pure and deterministic**: the same image and parameters give the same image, on every platform. All arithmetic is
  integer arithmetic; there is no floating point and no random number.
- **Parameters** ([`ParamDescriptor`]): a name (`camelCase`), a kind and a unit. A kind is an `Integer` (minimum, maximum,
  default and a display `scale`), a `Boolean` or a `Choice` of fixed identifiers. A fraction is an integer count of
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
Parameter, Operation}`, each with the position of the step (from 0) and the parameter. `Chain::apply` applies the steps in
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

**Physical values.** An operation changes the counts, so the data function of the record (count to kelvin, task 244) no longer
applies to a derived version; a derived version has no calibration and the viewer does not offer the value under the cursor
for it.

## Registry

`Registry::standard()` lists the operations of the build in the order the interface shows them: `invert`, `crop`, `rotate`,
`flip`, `levels`, `gamma`. `get(id)` and `infos()`. A later task adds an operation by adding it to the list in `registry.rs` and
writing its unit in `operations/`; the API, the forms of the interface and the stored chains need no change.

## Errors

The crate has no error codes of its own: the Image Manager and the Web API turn a `ChainError` into
`image.invalid_chain` with the field `chain[<step>]`, `chain[<step>].id`, `chain[<step>].version` or
`chain[<step>].parameters.<name>` ([swr-api.md](swr-api.md#endpoint-reference)).

## Tests

25 unit tests, no hardware: the image (shape and range refusals, the display mapping equal to the renditions', the area
average and the edge of an odd size, no enlargement); the parameters (defaults, every refusal); each operation against a
reference output (invert at 8 and 10 bits and as an involution; crop on numbered pixels, the same fractions at 100 x 80 and at
1000 x 800, margins that leave nothing; the three rotations and four quarter turns giving the original; the three flips; levels
at 8 and at 10 bits with the rounding worked out in the test, the default points leaving the image unchanged, the refusals);
the chain (read, checked, written back with every parameter and the canonical text; every refusal with its step; **the same chain
on the same image gives the same image**; an empty and a cancelled chain; a failing step naming its position; a reduced image
giving the geometry of the full one); the registry. The integration through the real store is in
[swr-image.md](swr-image.md#tests-task-096).

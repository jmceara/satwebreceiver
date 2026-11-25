# ADR-037 — Composition of pass images and of images whose gaps are known

- **Status:** Accepted (project owner, 2026-11-25, task 304)
- **Date:** 2026-11-25

## Context

The RGB composition of task 104 (`swr_image_proc::compose::match_recipe`) refuses a source that is not
`complete` (`source_incomplete`), because the fill of its missing lines would show as black in the colour
version, and a source whose satellite or region is not known (`unknown_satellite`, `unknown_region`).

A Meteor-M LRPT pass (task 302) breaks both rules. Its channel images have no region (a pass is a swath,
not a sector) and, for a satellite with no profile, no satellite. They almost always miss segments: at the
edges of the pass (task 302 counts those as the pass, not as gaps: the image stays `complete`) and, when
packets are lost, inside it (the image is `incomplete`). On the reference recording channel 1 is
incomplete (8 packets lost inside the pass) while channels 2 and 5 are complete: no composite of the pass
with channel 1 could be made. In both cases the record of the image lists every missing part
(`image.missing_lines`, `image.missing_areas`, task 094 and 302), and the viewer already covers them.

## Decision

For an RGB composition **the operator asks for** (preview, save, the resolution of the composition screen):

1. **An incomplete source whose missing parts are all known composes.** Its coverage must be known with
   every region listed (`Coverage::known` and `regions_complete`, the size known). An incomplete source
   whose record does not say what is missing is still refused (`source_incomplete`).
2. **The composition carries the gaps.** The missing parts of every source with a known coverage
   (including the edges of a complete pass image) are brought to the size of the composition and written in
   its record as `image.columns`, `image.lines` and `image.missing_areas` (summarized with `+N-more-areas`
   past 960 characters); the composition is indexed `incomplete` when any source is (with
   `reason=composed from an incomplete source`). The viewer, the thumbnails and the partial renditions
   then treat it like any image with known gaps. No pixel is invented: the fill stays in the file.
3. **One reception stands for the scan.** When the three sources carry the same reception (pass)
   identifier, the satellite and the region may be unknown. Known values must still agree, and the scan
   times must still be within the tolerance (60 s). `scan_siblings` of a product with no region lists the
   originals of its reception.

`SourceFacts` gains `coverage_known` and `reception`. The **automatic products** (task 249,
`resolve_recipe`) and the **composites** (task 247) keep the strict rules: they still wait for, or
refuse, an incomplete source, so a GOES rule never makes a product from a damaged scan by itself.

## Consequences

- A Meteor LRPT pass composes from its channel images, with its lost segments marked in the result
  (task 304: the reference pass, channels 2, 2 and 1).
- An operator may now compose an incomplete GOES channel whose gaps are known; the result is marked
  incomplete and its gaps are covered in the viewer like those of the channel.
- The API answers of the scan siblings gain `coverageKnown` (additive); `usable` is true for such a
  file. The composition contract changed compatibly: no stored version changes, no schema change.

## Alternatives considered

- **Keep the rule; compose only complete channels.** The reference pass could not have its usual
  2/2/1 composite, and a pass with one lost packet in a channel would never compose.
- **Fill or interpolate the gaps.** Invents data; refused by the functional-honesty rule.
- **Write a region for pass images in the plugin.** A pass has no sector; a constant would also match
  images of other passes of the same satellite, which the reception rule does not.

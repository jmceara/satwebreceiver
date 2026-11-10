# Requirements — Image Manager

One of the most important modules of the application: a complete manager for weather images.

## Organization

Organize images by: satellite, channel, date, time, region, product type, format, and reception
status.

## Viewer

Full screen; zoom; pan; image comparison; navigation between images; product information; metadata;
history; viewing of incomplete images.

## Image Enhancement (progressive)

Brightness, Contrast, Gamma, Histogram Equalization, CLAHE, Sharpen, Noise Reduction, Color Mapping,
LUT, RGB Composition, False Color.

## Advanced processing (prepare the architecture)

RGB composition; map overlay; georeferencing; region cropping; cartographic reprojection; temporal
animations; temporal comparison; product export.

## Preservation of originals

- Never destructively modify the original files received.
- Enhancement operations generate derived versions.
- It is always possible to return to the original file.
- The parameters used in each processing run are recorded.

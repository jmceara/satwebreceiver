# Image data functions of GOES-19 CMI channels

The text of the image data function record (LRIT header type 3) of seven real GOES-19 images of the
reception of 2026-11-14 (task 200): channels 02, 07, 08, 09, 13, 14 and 15, 256 levels each, written one
level per line as the plugin keeps it in the product record (`lrit.data_function`). Used by the unit
tests of `src/calibration.rs` and by the contract tests of `swr-api` (task 244).

License: CC-BY-4.0, attribution "SatWebReceiver project, GOES-19 HRIT reference recordings,
2026-11-11" (same as `tests/data/goes-hrit/README.md`). Level 2+ products (`ACHT`, `TPW`) are not here:
no recorded function of one was available.

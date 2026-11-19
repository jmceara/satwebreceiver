# Requirements — Image Manager

One of the most important modules of the application: a complete manager for weather images.

Owner decision of 2026-11-14 (task 217): catalog with channel descriptions, latest-images overview,
renditions for desktop and phone, temporal animation of the day, compaction policies and reception
quality history were added; the plan for each item is in the task named beside it.

## Organization

Organize images by: satellite, channel, date, time, region, product type, format, and reception
status (tasks 088, 092).

## Catalog and search

- A **product catalog** lists, per satellite, the product kinds (full disk, mesoscale, relays, Level
  2 products, graphics) and the channels the station can receive, with counts and the latest
  reception of each (task 218).
- Each channel has a **description**: central wavelength, short name, what it shows (clouds, water
  vapor, fire, fog, snow, ice…), typical uses and whether the active transmission carries it. Texts
  exist in English and Brazilian Portuguese and cite their source (task 218).
- A **search** box finds catalog entries by satellite, channel number, channel name or keyword, and
  opens the matching filtered gallery (task 218).
- A **latest images** overview shows the newest image of every product the station receives, with
  its age (task 220).

## Viewer

Full screen; zoom; pan; image comparison; navigation between images; product information; metadata;
history; viewing of incomplete images (tasks 090–094, 172; the missing areas, the real counts and the live refresh of an image in reception: task 094).

## Desktop and phone

- Every image screen works on desktop and on phones: touch gestures (pinch to zoom, drag to pan,
  swipe between images), controls sized for touch, no horizontal page scroll (tasks 091, 225).
- Large images are never sent whole to a small screen: thumbnails, previews and zoom tiles are
  served according to the view (task 219).
- The interface can be installed on the home screen of a phone or desktop (web app manifest);
  no product data is stored for offline use (task 225).

## Temporal animation

- Images of the same product (satellite, channel, region) can be played as a loop over a chosen
  range: the current day, the last N hours or a custom interval, with speed, pause, frame stepping,
  back-and-forth mode and visible gaps (task 221).
- An animation can be exported as a derived product: animated GIF built in; MP4 when the optional
  external encoder is configured (task 222).

## Image Enhancement (progressive)

Brightness, Contrast, Gamma, Histogram Equalization (global equalization and percentile stretch with a histogram display, task 099; the missing lines of an incomplete image are left out), CLAHE (tile-by-tile equalization with a clip limit and interpolation between tiles, in place with a working memory that does not grow with the image, task 100), Sharpen, Noise Reduction, Color Mapping,
LUT, RGB Composition, False Color (tasks 096–106).

Enhanced and coloured products (owner request of 2026-11-18; reference
[goes-imagery-enhancements.md](../protocols/goes-imagery-enhancements.md)):

- Pixels of GOES-R HRIT images convert to physical values (K, °C, product units) shown under the
  cursor (task 244); navigated images show latitude and longitude (task 245).
- Gradients in physical units (Goestools semantics), colour tables for IR, water vapour and Level 2+
  products, imported Goestools gradients and tables (task 103: delivered for grayscale input and previewed in colour; task 251: a colour result is stored as a derived
  version, an 8-bit RGB or RGBA PNG, with its thumbnail, preview, zoom tiles and pixel readout like a grayscale one); false colour from channels 02 and 13
  and RGB recipes (task 105); blends, cold-top layers and day/night merge (task 247).
- RGB composition (task 104): three grayscale originals of **one scan** (the same satellite and region, scan times within 60 s, complete originals only, never a derived version) are
  merged by a recipe into one 8-bit RGB derived version linked to **all its parents** (the red source is the primary one); each role has pre-operations and a final chain applies to the
  result; a source of another resolution is brought to the largest by documented bilinear interpolation, never stretched when it is not the same area; sources that do not match are **refused with the
  role and the reason**, never hidden; the images of a scan are found from any of them; recipes are data with a schema version, saved in a library the operator keeps (bounded, never replaced silently),
  and the built-in recipes are **examples, not calibrated products**; the result is stored once for the same recipe on the same files.
- Blended and layered composites (task 247): two colour renditions of **one scan** (a composition such as the false colour, or one channel through a gradient) are combined
  by a **blend** at an opacity, a **layer** (only the coloured part of the top, keyed on its alpha or on a colour with a tolerance) or a **day/night merge** mixed by the sun
  elevation of each pixel (from the navigation of task 245, a twilight band of 0 to 8 degrees by default, a pixel off the disk is night), stored as a derived version linked to
  **every source**, with the rules of the RGB composition for the sources and the same refusals (the slot and the reason); the built-in recipes are labelled visual enhancements,
  not calibrated products; no night underlay (no license-confirmed data).
- Map layers over native-projection images (task 246): country borders with coastlines and lakes, state and province lines and a latitude and longitude graticule (Natural Earth 1:50 000 000, public domain,
  packaged with the program, never fetched at run time), as a toggleable vector layer of the viewer that never touches the image and as an `overlay` step that burns them into derived versions; they need the native navigation of the
  image and are refused honestly without it. (Superseded text follows.)
- Map borders over native-projection images, as a viewer layer and burned into derived versions
  (task 246); a colour legend and caption, as a viewer overlay and as an optional band appended below
  derived and exported images (task 248).
- Enhanced products are produced **automatically** from rules the operator enables, edits and adds,
  with defaults equal in effect to the owner's Goestools configuration; they are listed next to the
  originals, which are never changed (task 249). Delivered: a master switch (*Colour images like Goestools*, off by
  default) and rules in the configuration (selectors by satellite, region, channel and Level 2+ product code; a chain, a
  built-in composition or composite; map layers, legend, the wait of a rule of several channels), run on the arrival of a
  complete original and on a back-fill the operator asks for, below reception and storage (a full queue drops and counts);
  each output is listed with its rule as a product line of its own (gallery filter and grouping, Latest Images, animation
  series) and a changed rule replaces its output; retention can select the outputs of one rule
  ([ADR-027](../architecture/decisions/ADR-027-automatic-derived-products.md), [enhanced-products.md](../user-guide/enhanced-products.md)).
  The outputs are PNG (no JPEG output, the decision of task 252); the lossless compaction does not apply to them.
- Comparison animations (multi-panel, transitions) and contact sheets (task 250); colour animation
  export (task 222).

## Advanced processing (prepare the architecture)

RGB composition; map overlay; georeferencing; region cropping; cartographic reprojection; animation
of enhanced or reprojected series; temporal comparison; product export (post-1.0 epics in
[future.md](future.md)).

## Storage and compaction

- Products are received and stored at the highest resolution and bit depth transmitted, in a
  lossless format (tasks 085, 087).
- Display renditions (thumbnails, previews, tiles) are regenerable cache files (tasks 089, 219).
- Configurable **lossless compaction** re-encodes originals into a smaller lossless format after a
  configurable age, verified pixel-identical (task 223,
  [ADR-021](../architecture/decisions/ADR-021-image-storage-tiers-and-reduced-fidelity-archival.md)).
- Configurable **reduced-fidelity archival** reduces resolution or applies lossy encoding to
  originals older than a configurable age, only through an explicit, enabled policy, with preview
  and audit (task 224, ADR-021).
- Deletion only through retention policies ([backup.md](backup.md), task 171).

## Preservation of originals

- Never destructively modify the original files received, except as allowed by
  [ADR-021](../architecture/decisions/ADR-021-image-storage-tiers-and-reduced-fidelity-archival.md)
  (lossless compaction; opt-in reduced-fidelity archival).
- Enhancement operations generate derived versions.
- It is always possible to return to the original file, or, after compaction or reduction, to know
  exactly what was changed and with which parameters.
- The parameters used in each processing run are recorded: the processing history of task 106 keeps, for every derived version, the chain with the version of every operation and every parameter (or the recipe and all of its parents), the date and the software version, in the database ([swr-storage.md](../modules/swr-storage.md#processing-history)); a chain can be applied again to another original, and a derived version (never an original) deleted.
- Export (task 095, [swr-image.md](../modules/swr-image.md#export)): the original is downloaded byte for byte, with its checksum and algorithm; derived
  versions are listed and downloaded under their own names and labelled as derived; each download is logged and added to the history of the product.

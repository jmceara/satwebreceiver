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

Brightness, Contrast, Gamma, Histogram Equalization, CLAHE, Sharpen, Noise Reduction, Color Mapping,
LUT, RGB Composition, False Color (tasks 096–106).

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
- The parameters used in each processing run are recorded.
- Export (task 095, [swr-image.md](../modules/swr-image.md#export)): the original is downloaded byte for byte, with its checksum and algorithm; derived
  versions are listed and downloaded under their own names and labelled as derived; each download is logged and added to the history of the product.

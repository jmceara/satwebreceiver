# ADR-043 — Watermark: burned into a separate copy, and the public gallery serves only that copy

- **Status:** Accepted (task 394, on the owner's requirements of 2026-12-23)
- **Date:** 2026-12-23

## Context

The owner wants a watermark on the images and animations: the administrator chooses where it applies, its text, its
format and an optional logo, and places it with the mouse over a sample image. Two conditions are fixed: the
**original always stays without a mark**, the marked version being another file; and once the watermark is on for the
public gallery, **no public image or animation is served without it**, so it is in the pixels of the file, never drawn
by the page.

## Decision

1. **Scope** (`images.watermark.scope`): `off` (default); `publicGallery`, what the public gallery serves; `exports`,
   what users download and the station exports; `all`, both, which is every image or animation that leaves the station.
   The owner named `all` and `publicGallery`; `exports` completes the set. The screens of the signed-in users and the
   pipeline always use the original: a mark would falsify measured values and every image derived from it.
2. **Content** (`images.watermark`): `mode` `text`, `textAndLogo` or `logo`. Text of up to 200 characters on 5 lines
   with the fields `{station}`, `{satellite}`, `{product}`, `{channel}`, `{region}` and `{time}` (UTC) and no other;
   font (a shipped one), bold, size, colour, opacity, alignment, wrap, outline; a shadow; a logo with scale, opacity,
   side and spacing. **Every length is a fraction**: the rectangle `{x, y, width, height}` of the image, the text size of
   its height, the margin of its shorter side, the effects of the text size. A size of 0 fills the rectangle, so
   resizing the rectangle resizes the mark. An anchor (nine places) puts the mark in its rectangle, always inside the
   image. `repeat` covers the image with the mark. Limits:
   [configuration.md](../../operations/configuration.md).
3. **Storage.** The marked file is a rendition: `<data>/cache/renditions/<xx>/<id>/marked-<hash>.<ext>`, written whole or
   not at all. It is not put beside the original, because the re-index walks that directory and would list it as a
   product, and the backup, the retention and the disk figures would count it. The rendition directory is already
   deleted when a product is removed or its image is replaced, so a mark never outlives its image. The name is the
   index: no database row and no migration. The format is that of the source; a still GIF becomes PNG, and so does an
   incomplete JPEG, whose missing lines are transparent.
4. **Hash.** The first 16 hexadecimal digits of the SHA-256 of the canonical form of the profile: the engine version,
   every visible setting, the checksum of the logo, and the station name when the text uses it. Another look is another
   file name, so a file of earlier settings is never served; it is deleted when the new one is written. The JPEG quality
   is not part of it.
5. **Serving rule.** With a scope that covers the public gallery, every public route that carries pixels reads the marked
   file and nothing else. While it does not exist the answer is **`404 public.not_found`** and the product is left out
   of the listings. `503` with `Retry-After` was rejected: it would tell a visitor that a product exists, which ADR-036
   avoids. The original is never the fallback, also when the logo is missing or the mark cannot be drawn.

   | Route under `/api/v1/public/gallery/products/{id}/` | Rule with the watermark on |
   |---|---|
   | `image`, `download` | The marked file |
   | `thumbnail`, `preview`, `tiles`, `tiles/{z}/{x}/{y}` | Renditions made from the marked file, with the hash in their cache key and `ETag` |
   | `animation`, and the picture of its card | The marked animation (task 395); the picture is its first frame |
   | `overlay` | Unchanged: map lines as coordinates, no pixel of the image |
   | `values`, `pixel` | Unchanged: the calibration table, and the number under one position, not a picture |
   | Lists, search, description | Unchanged, less the products without a marked file |

6. **Generation.** After a product is indexed, by a bounded low-priority queue that drops and counts, as the automatic
   products do ([ADR-027](ADR-027-automatic-derived-products.md)): reception never waits for it. The back-fill of existing
   products and the regeneration after a change use the same queue (task 397). Exports are marked while they are made.
7. **Fonts.** Sora and JetBrains Mono, regular and bold, Latin and extended Latin: the files the interface already ships
   (OFL-1.1), converted to TrueType and embedded in the program, credited in `THIRD-PARTY-NOTICES.md`. They are
   rasterized by `ab_glyph` ([dependencies.md](../../development/dependencies.md)). No font can be uploaded, so no
   untrusted font is parsed. A character outside them is drawn as `?`.
8. **Logo.** PNG, JPEG or still WebP, at most 2 MiB and 2048 pixels a side, checked by decoding and written again as a
   plain PNG named after its content in `<data>/watermark/`. No SVG, no address, no metadata kept. Uploading it needs the
   permission to change the configuration (task 396).

## Consequences

- [ADR-036](ADR-036-public-gallery-anonymous-access.md) is amended: the serving rule, and the station name, which becomes
  public only if the administrator writes `{station}` or the name itself in the text.
- Deleting the cache empties the public gallery until the back-fill has run: the rule fails closed.
- Marking costs one decode and one encode of the full image, and the disk space of a second copy.
- A gray image with a gray mark keeps its depth; a coloured mark makes the copy 8-bit RGB.
- The mark is visible evidence of origin, **not a protection**: a corner mark can be cropped, which is why `repeat` and
  the opacity exist, and any mark can be retouched. The `pixel` route still gives numbers one position at a time, under
  the rate limit. No invisible mark is made or promised.
- Files published before the watermark was turned on, or kept by a proxy for up to five minutes, stay unmarked.

## Animations (task 395)

Decisions of the encoders, made while the animation jobs got their second output:

- **Two outputs from one job.** When the scope is not `off` (an animation is public and exported, so every scope but `off` covers
  it) the job writes the original, then reads the same frames again and writes the marked copy with the same writer and settings.
  The mark is drawn on each frame after the layout (panels, transition, cell fitting) and before the palette (GIF) or the encoder
  (MP4). The two files have the same frames, timing and size; a copy with other frames than the original is refused. The copy is a
  rendition (`marked-<hash>.gif|mp4`), never a product. A contact sheet (a still) gets a marked PNG or JPEG from its canvas.
- **Failure.** Cancelling during the second stage cancels the job and stores nothing. Any other failure of the copy (the size limit,
  the encoder, a missing logo) keeps the original stored and valid and is reported in the job (`marked: "failed"` and
  `markedError`); the animation has then no marked file, so a public gallery under a watermark does not show it until it is marked
  again. The job reports the second stage as `marked: "encoding"`, with the frame counter back at 0.
- **GIF palette.** The palette is built from the *marked* frames, and the rectangle of the mark is counted once more in the histogram
  at full density (the frames are sampled at one pixel in about 30): the colours of a small mark are not lost to the sampling. A gray
  animation under a gray mark keeps its 256 grays; a coloured mark makes the copy a colour GIF. Measured on a colour gradient with a
  50 % mark in the rectangle of the mark: mean error 15 levels (largest channel) against 17 for the picture alone, and 36 with the
  palette of the unmarked file, which is why the palette cannot be reused.
- **MP4.** The RGB frames are marked before `ffmpeg` (H.264, constant rate factor 23, `yuv420p`, the setting of the export, not
  changed): a mark of normal size stays legible at that rate (real encoder: more than 30 clearly bright pixels in the rectangle on every
  frame checked, the rest of the picture within 6 levels of the original). Chroma subsampling softens the edges of a coloured mark;
  white text with an outline is the safest.
- **Existing animations.** `ImageIndex::mark_animation` marks an exported file by decoding it. A GIF is composed on its canvas frame by
  frame, keeps each delay and gets a new palette. An MP4 is decoded and encoded again by `ffmpeg`: **a second lossy generation**, a
  little softer than the original, and impossible without the program. **Regenerating from the series is better** when the series still
  exists. A file whose frames cannot be decoded (damaged, over 4096 pixels or 20 000 frames, an MP4 without `ffmpeg`) is
  `CannotBeMarked`: it has no marked file and is **not publishable** under a public watermark scope.
- **Cost.** The overlay is rendered once per output size and blended per frame; the second stage repeats the decode of the previews
  and the encode, so a job takes about twice as long (numbers in [swr-image.md](../../modules/swr-image.md#marked-animations-task-395)).
  The job runs on the existing animation worker, at low priority, one at a time, and never delays reception.

## Web configuration and the visual editor (task 396)

- **One panel, one Save.** `images.watermark` is edited by a panel inside the Images form, as the public gallery is; the page's single
  Save stores it with the rest (task 390 rule). Shown in both interface modes.
- **The preview is the engine.** `POST /api/v1/images/watermark/preview` takes the draft, validates it with the configuration's own
  validation (scope forced to `all`, so the draft is drawn even while the scope is off), draws it with `Mark` on a synthetic sample
  (1:1 disc, 16:9 or 4:3, at most 1280 px) and returns a PNG with the bounds of the mark. The client never draws the mark itself. Two
  previews at most run at once (the rest wait), the route has the default write class, and the panel waits 350 ms after an edit and
  aborts a request that is overtaken.
- **Logo upload and read.** `POST /api/v1/images/watermark/logo` takes the raw picture (declared PNG, JPEG or WebP; 2 MiB; the
  route is an explicit exception to the JSON-only body rule, like the backup upload), stores it through `store_logo` and prunes to the
  last 16, never one the settings use. `GET .../logo/{name}` returns it for the panel thumbnail (name validated; `private`, nosniff).
- **The logo is not in the backup archive.** The container (format v1) has a fixed list of entries and is a stable contract; the
  settings carry the logo's content-derived **name**. After a restore on another station the same upload gives the same name; until
  then the panel reports the missing file and the engine fails closed. Pinned by a test in `swr-config`.
- **Editor geometry** is in fractions of the image, with snapping to the safe margin and the centre, one scale factor when the shape is
  locked, and the same operations by keyboard; the stage never changes the settings by itself.
- **Not delivered here:** a sample taken from a real image (the regeneration of the copies is task 397, below).

## Serving rules, marked views and back-fill (task 397)

- **One gate.** `public_gallery.rs` resolves every public request to `Pixels::{Original, Marked, Closed}` from the configuration. Under
  `Marked`, `find_published` answers `404 public.not_found` for a product whose marked file of the current mark is not ready, on **every**
  route (image, thumbnail, preview, tiles, download, animation, overlay, values, pixel, detail), and lists, search and `latest` leave it
  out; their `total`, offsets and cursors speak of the visible products only. The bodies are checked against the disk once more when
  built, and an animation's `sizeBytes` is the size of the marked file. Under `Original` the earlier code paths are unchanged.
- **Marked views.** A marked file is served through a stand-in product, a view: id `sha256("marked-view:{id}:{hash}")` (32 hex),
  area `cache`, the marked file as path, a checksum made from the hash and the original's. The view is registered in memory (LRU of
  512, rebuilt from a `view.txt` note beside the file) and resolved before the database by the thumbnail and rendition workers, so the
  existing queues, `503 Retry-After`, tile pyramid and ETags work unchanged from the marked file, and the mark's hash is in every cache
  key: a changed mark can never be answered with an old file, and no route can name the original through a view.
- **The marking thread.** One low-priority thread in `swr-image` (`marker.rs`), started with the index, makes the marked files: new
  products through a bounded queue of 64 (a full queue drops and counts; the next scan finds them), existing ones by a scan
  newest first, at most `per_minute` (30) a minute, cancellable, idempotent and resumed from the disk. It never runs in the reception
  path or under any lock the receiver takes. The plan is read from the configuration at every step, so a changed mark, scope or
  gallery selection starts a new pass: every copy of the old hash is out of date and is made again; `out of date` counts them.
  A product that cannot be marked is `unmarkable` (kept out of the gallery, reported); a transient failure is tried again after five
  minutes; a full scan repeats every 30 minutes and a sweep every 6 hours removes the files of an old hash, of removed products
  and dead views. An MP4 animation is marked together with its first frame, which is its card.
- **Animations** wait for the export job's own marked copy (5 s, then 30 s) before the thread makes it.
- **Exports.** With a scope that covers exports, the download of an original and of a stored or display version serves the marked
  copy (made on demand); when the mark cannot be drawn the answer is `503 image.watermark_unavailable`, never the original.
- **Interface.** `GET /api/v1/images/watermark/status` and `POST .../regenerate` and `.../cancel` (`config.view`, `config.change`,
  `config.change`); the panel shows the state, the ready and out-of-date counts, and warns that saving a scope that covers the
  public gallery empties it until the copies exist. The products status carries the same counts as `watermark`.
- **Storage.** The marked copies are in the cache area and are counted in `markedBytes`; they are not reception data and are
  never kept by the retention of the originals.

## Alternatives considered

- **Drawn by the page** (CSS or JavaScript). Refused by the owner: the file under it is unmarked.
- **Burned in at each request.** No second copy, but a full decode and encode per visitor, too much for a Raspberry Pi,
  and one route that forgets it serves the original.
- **Marked only when the image is produced.** Leaves the existing images and every later change of settings uncovered.
- **Marked in place, or beside the original as a product.** Loses the original, or shows each image twice.
- **The bitmap font of task 248.** No choice of font, and unusable at the size of a watermark.

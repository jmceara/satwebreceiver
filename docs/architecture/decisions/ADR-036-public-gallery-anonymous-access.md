# ADR-036 — Public gallery: anonymous, read-only access to selected images

- **Status:** Accepted — owner's order of 2026-11-21 (task 274), mockup approved 2026-11-23.
- **Date:** 2026-11-23
- **Related:** task 274, [authorization.md](../../security/authorization.md#public-allow-list),
  [rate-limiting.md](../../security/rate-limiting.md), [network-security.md](../../security/network-security.md#reverse-proxy),
  [ADR-031](ADR-031-open-network-access-by-default.md), the reference mockup
  public-gallery.html.

## Context

The owner wants to share the station's images, above all the automatic false colour, with people who
have no account. Every image route needs `images.view` (NET-7, API-2), and opening them to anonymous
clients would expose every product, the reception records and the station position. The station is
often reached through a reverse proxy that terminates HTTPS and may be reachable from the Internet.

## Decision

1. **Separate routes.** Anonymous access uses only routes under `/api/v1/public/gallery`, declared
   `public` with a documented reason. They are read-only (`GET`), and no private route changes its
   access. The page is the client route `/public`, rendered outside the session, the WebSocket and
   the menu. Its only link out of the public routes is a discreet *Administrator sign-in* (`/?signin`).
   A visitor who is not signed in and opens the address of the station (`/`) is sent to the public
   page while it is on; while it is off, and at every other address, the sign-in screen is shown.
2. **Off by default, explicit opt-in.** `images.publicGallery.enabled` is `false`. While it is off,
   every public gallery route answers `404 public.not_found`, the answer of a hidden product, so
   nothing is served and nothing is revealed but the version of the software. The setting applies at once (read at each request), no restart.
3. **Only selected products.** The administrator lists the products, as selectors: `rule:<id>` (a
   rule of automatic enhanced products, such as the false colour), `channel:<id>` (received images of
   a channel; the operator's own enhanced versions are excluded) and `title:<text>` (a received
   product without a channel, named by its title). An empty list publishes nothing. A product is
   served only when it is an image, matches a selector, is not still being received, and is inside
   the age window `maxAgeDays` (1 to 365, default 7). Anything else, including an existing product,
   answers `404 public.not_found`; the answer never tells a hidden product from a missing one.
   Amendment (task 392, 2026-12-23): a fourth selector, `animation:<id>`, publishes the animations
   the rule `<id>` of automatic enhanced products makes of its own outputs (an animated GIF of the
   newest frames of a product line). Only an animation made by a rule carries the rule on its row,
   so an animation a person exported is never published, and the selectors `rule:`, `channel:` and
   `title:` never publish an animation: an animation is chosen on its own. The age window applies to
   the time of its first frame. Amendment (task 400, 2026-12-24): the animation is on in every built-in
   rule, and a new installation (no saved `images.publicGallery`) has the **Animations** group selected
   (one `animation:<rule>` selector for each built-in rule), the gallery itself staying off. A saved
   section is never changed by loading; a station set up earlier gets the animations through the
   *Add missing built-in rules* action of task 398.
4. **Minimal bodies.** Public answers carry the identifier, satellite, channel, region, rule, title,
   product time, size and the selector a product matches — never the reception, the plugin, the
   checksum, file paths, metadata fields, history or anything about the station. Fields are published
   from an allow-list, never by exposing a record and removing parts. Amendment (task 306, 2026-11-25):
   the **calibration** of an image (the table that turns a count into kelvin, millimetres, ...) is
   public, as are the map layers and the position under the pointer (task 300); the identifier of a
   source product (the sources a derived image inherits from) is never public, because a source may not
   be published. Reception data, signal quality, hardware, gain, pass geometry and file data stay private.
   Amendment (task 392, 2026-12-23): an animation published under decision 3 adds `kind: "animation"`,
   its file `format`, `frameCount`, `durationMs` and `sizeBytes` (the size of the file a visitor
   downloads) to the body, and never the identifiers of the frames it is made of.
5. **Station position hidden unless allowed.** `showStationLocation` (default `false`) adds the
   station coordinates rounded to 0.1° (about 11 km) to the gallery description; the station name is
   never published, the gallery has its own optional `title`. Amendment (task 394, 2026-12-23): the
   station name becomes public if the administrator writes it, or the field `{station}`, in the text
   of the watermark ([ADR-043](ADR-043-watermark.md)); nothing else about the station can be a field.
6. **What a visitor can do.** List and filter (product, region, date), see thumbnails, the preview,
   the zoom tiles and the browser image, and download the stored file. Map layers and cursor values
   join when they exist for the published products (tasks 273 and 292), through public variants that
   follow the same rules. No write, no WebSocket, no animation export. Amendment (task 392,
   2026-12-23): a visitor plays and downloads a published animation file (`/animation`, `/download`,
   one byte range, no history entry, no checksum header); the pixel, tile, map and value routes answer
   `404` for an animation, and the picture of its card is the first frame. Creating, queuing or
   cancelling an animation export stays private, always. Amendment (task 393, 2026-12-23): a visitor
   searches the published images and animations with a composite filter, `POST
   /api/v1/public/gallery/search`. A `POST` was chosen over a `GET` with an encoded filter because the
   body is bounded (8 KiB) and a filter does not end up in access logs, caches or the address of a
   shared proxy; the page keeps its own compact copy in its address for sharing. The body is a tree of
   `and`/`or` groups (depth at most 3) over at most 12 conditions of an allow-list of fields that the
   public listing already shows: type (`image`, `animation`), published product, satellite, channel,
   region, rule, time (a range) and title (`contains`, two characters or more, a literal: `%`, `_` and
   `\` match themselves, ASCII case-insensitive). Operators depend on the type: `eq` and `in` (at most 20
   values) for enumerations, `between` for time, `contains` for the title; no regular expression, no
   wildcard, no free SQL, and every value is a bound parameter. The filter is ANDed with the published
   set of decision 3 (selectors, completion, age window), so no condition reaches an unpublished
   product, and the answer is the same minimal body as the list. Pages are at most 60, newest or oldest
   first, and at most 1000 results are reachable (`400 public.search_too_deep`); every other refusal is
   one generic `400 public.invalid_search` naming the path of the offending node; a query over five
   seconds answers `503 public.search_timeout`. The route is `public` and uses the `heavy` rate class
   (30/min on a computer or a Pi 4/5, 12/min on a Pi 3, keyed by client address before any database work, with
   `Retry-After`): it was not measured on a Raspberry Pi 3, which the task records as pending.
7. **Rate limiting.** Public requests go through the same limiter, keyed by the client address
   before any database or image work: reads in the `read` class, the download and the animation file in `heavy`. Behind a
   proxy that is not in `network.trustedProxies` every visitor shares the proxy's allowance, which
   protects the station but slows a busy gallery: the deployment note says to list the proxy.
8. **Caching.** Thumbnails, previews, tiles and images answer `Cache-Control: public, max-age=300`
   with their `ETag`, so a proxy may share them for at most five minutes after a product is
   unpublished. Listings and the gallery description answer `Cache-Control: no-store`. Private
   routes keep `private`.
9. **Reverse proxy.** Nothing new: the public host name must be in `network.allowedHosts` (NET-3),
   and the security headers stay. An operator who wants only the gallery on the Internet can publish
   `/public`, `/assets/` and `/api/v1/public/` at the proxy and keep the rest on the local network.

10. **Watermark** (task 394, 2026-12-23, [ADR-043](ADR-043-watermark.md)). When the scope of
   `images.watermark` covers the public gallery, the routes that carry pixels serve only the marked
   file and what is made from it. A product without one answers `404 public.not_found` and is not
   listed. The rule is applied by task 397 through one gate in `public_gallery.rs`: a product whose
   marked file is not ready answers the same `404` on every route and is left out of lists, search and `latest`.

## Consequences

The public allow-list grows by the gallery routes; the route table and its test follow. The
configuration gains one object, `images.publicGallery`, edited by a panel of Configuration → Images
shown in both interface modes. Reception is unaffected: the routes read the index and the rendition
cache like the private ones and never wait for the pipeline.

## Alternatives considered

- **A visitor role with `images.view`.** Rejected: it would expose every product and every image
  route, including metadata and history, and it needs an account.
- **Signed share links per image.** Rejected for now: the owner asked for a gallery that updates by
  itself; links can be added later without changing this model.
- **A separate rate class for anonymous clients.** Not needed: the address key already isolates
  visitors, and the read and heavy limits were measured for a Raspberry Pi.

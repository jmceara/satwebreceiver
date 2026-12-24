# Public gallery

The public gallery is a page anyone can open without an account, showing only the images you choose — for
example the false colour images the station makes. It is **off** until you turn it on. Decision and
security rules: [ADR-036](../architecture/decisions/ADR-036-public-gallery-anonymous-access.md).

## Turning it on

1. Open **Configuration → Images** and go to the **Public gallery** panel (it is shown in both interface
   modes).
2. Switch on **Publish the public gallery**.
3. Under **Products shown**, tick what visitors may see:
   - **Colour products** — the rules of the automatic enhanced products, such as *False colour (FC)*. A rule
     makes images only while the enhanced products are on ([enhanced-products.md](enhanced-products.md)).
   - **Received channels** — the images received in a channel (your own edited versions are never
     included).

   - **Animations** — one choice for each rule that makes an animation (set its **Animation frames** in
     [Enhanced Product Rules](enhanced-products.md#animations)). Only an animation a rule makes by itself
     is ever published; an animation you export by hand ([image-animation.md](image-animation.md)) never is.

   On a **new installation** (one that never saved the public gallery) the **Animations** group is already selected, so the
   animations are published as soon as you switch the gallery on; clear the group to publish none. A station that saved the
   gallery keeps its choice. Rules make animations by default since task 400; a station set up earlier gets them through
   **Add missing built-in rules** ([enhanced-products.md](enhanced-products.md#rules-added-after-your-station-was-set-up)).

   Each group has a **Select all** / **Unselect all** button that chooses or clears only that group.
4. Optionally write a **Page title** (the station name is never published), choose the **Days of images
   shown** (1 to 365, 7 by default) and whether to **Show the approximate station location** (rounded to
   0.1°, about 11 km; off by default).
5. Press the **Save** button at the bottom of the page: it stores the gallery together with the other Images
   options, in one save. The change applies at once, without a restart.

The panel shows the address of the page, `https://<your station>/public`, and a button to open it.

## What a visitor sees

- Under **All images**, the product chips wrap onto as many lines as they need; none is hidden or needs scrolling.
- A small ramp of colours beside each name marks the kind of product (colour composite, infrared, water vapour, rain, grey for an image as received);
  it is a mark, not the scale of the image.
- The newest image of the first colour product, large, with its time in UTC, a button to open it and one
  to download it.
- **Latest by product**: the newest image of each product you published.
- **All images**: every published image of the period, grouped by day, with filters by product, period and
  region and a **Load more** button.
- **Search and filters**, above the product chips: a search box over the titles and a **Filters** button that opens a
  builder. A visitor adds conditions (type, product, satellite, channel, region, rule, time, title), groups them with
  **All of these (AND)** or **Any of these (OR)** and can nest one group inside another. A line under the box reads the
  filter back in words. The chips, the period and the region still work and are combined with the search. The filter
  is kept in the address of the page, so a search can be shared; an address filter that is not valid is ignored with a
  notice. A search covers the published images **and animations** only, shows at most 1000 results, and a visitor who
  searches too fast is asked to wait.
- **Animations** (when you published any): a card for each, with the first frame, how long it runs, its frames and its
  size. Nothing of the animation file loads until the visitor presses play on the card; then it plays in the card (a GIF,
  or an MP4 with controls) and can be downloaded. A visitor who asked the browser for **less motion** gets no automatic
  playback: a video waits for its play button and a GIF for an explicit play.
- The **viewer**, with its tools under the image: zoom with the wheel, a pinch or the `+`, `-` and `0` keys (the zoom tiles of the image
  load as you go deeper), the previous and next images, the details (time in UTC and in the visitor's own
  time, size) and the download.
- For an image with a known position on Earth: the **Borders**, **States** and **Grid** buttons in the viewer
  toolbar draw the map lines over it, and moving the pointer shows the latitude and longitude under it. An
  image the station could not place on a map shows neither. For an image with a calibration the readout also
  shows the value under the pointer (for example the temperature in kelvin and °C); for the false colour image,
  the value of the infrared channel it was made from. The reception data of the station is never public.

**With a watermark** that covers the public gallery ([Watermark](watermark.md)), a visitor receives only the marked copy of every
image and animation: the thumbnail, the preview, the zoom tiles, the viewer, the download and the animation are all made from the
marked file, and the original never leaves the station through a public address. A product whose marked copy is not made yet
is not shown at all (it is left out of the lists and the search, and its address answers "not found") until the copy exists.
After you change the mark, the gallery shows each product again as its new copy is made, newest first.

A visitor reaches nothing else: no menu, no settings, no reception data. While the gallery is off, every
public address answers "not found".

## On the internet

- Put the public name of the station in **Configuration → Network → Allowed host names**.
- Behind a reverse proxy, list the proxy in **Trusted proxies**: otherwise every visitor shares the
  proxy's request allowance and a busy gallery slows down for everyone
  ([remote-access.md](remote-access.md)).
- To publish only the gallery, let the proxy forward `/public`, `/assets/` and `/api/v1/public/` and keep
  everything else on your local network.

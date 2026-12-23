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

   Each group has a **Select all** / **Unselect all** button that chooses or clears only that group.
4. Optionally write a **Page title** (the station name is never published), choose the **Days of images
   shown** (1 to 365, 7 by default) and whether to **Show the approximate station location** (rounded to
   0.1°, about 11 km; off by default).
5. Press the **Save** button at the bottom of the page: it stores the gallery together with the other Images
   options, in one save. The change applies at once, without a restart.

The panel shows the address of the page, `https://<your station>/public`, and a button to open it.

## What a visitor sees

- Under **All images**, the product chips wrap onto as many lines as they need; none is hidden or needs scrolling.
- The newest image of the first colour product, large, with its time in UTC, a button to open it and one
  to download it.
- **Latest by product**: the newest image of each product you published.
- **All images**: every published image of the period, grouped by day, with filters by product, period and
  region and a **Load more** button.
- The **viewer**: zoom with the wheel, a pinch or the `+`, `-` and `0` keys (the zoom tiles of the image
  load as you go deeper), the previous and next images, the details (time in UTC and in the visitor's own
  time, size) and the download.
- For an image with a known position on Earth: the **Borders**, **States** and **Grid** buttons in the viewer
  toolbar draw the map lines over it, and moving the pointer shows the latitude and longitude under it. An
  image the station could not place on a map shows neither. For an image with a calibration the readout also
  shows the value under the pointer (for example the temperature in kelvin and °C); for the false colour image,
  the value of the infrared channel it was made from. The reception data of the station is never public.

A visitor reaches nothing else: no menu, no settings, no reception data. While the gallery is off, every
public address answers "not found".

## On the internet

- Put the public name of the station in **Configuration → Network → Allowed host names**.
- Behind a reverse proxy, list the proxy in **Trusted proxies**: otherwise every visitor shares the
  proxy's request allowance and a busy gallery slows down for everyone
  ([remote-access.md](remote-access.md)).
- To publish only the gallery, let the proxy forward `/public`, `/assets/` and `/api/v1/public/` and keep
  everything else on your local network.

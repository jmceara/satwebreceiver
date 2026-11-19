# Latest Images

**Latest Images** (menu *Images*, before the gallery) shows, for one satellite, the newest image of every product
your station receives. It answers "what is the current state of each product?" at a glance, on a desktop or a phone.
The [Image Gallery](image-gallery.md) is the place to browse everything by time.

## What you see

- **Satellite.** The satellite the Satellite Manager has selected is shown first; choose another from the list.
- **Sections.** One section per kind of product (for example *ABI imagery*), in the order of the
  [Product Catalog](product-catalog.md).
- **Cards.** One card per channel and region, and one per rule of the [enhanced products](enhanced-products.md) (*Rule fc*, the false colour). It shows the preview, the channel number and short name, the region,
  the time of the image in **UTC**, how long ago that was ("12 minutes ago"), and the reception status
  (*Complete*, *Incomplete*, *In progress*). Ages refresh every 30 seconds and stop refreshing while the browser tab
  is hidden.
- **Stale.** A card is marked *Stale* when its image is older than twice the normal repeat time of that product
  (a product that repeats every 30 minutes is stale after 60). A product with no fixed repeat time is never marked.
- **Open.** Select a card to open the image in the [Image Viewer](image-viewer.md).

## Live updates

When a new image of the same product, channel and region arrives, its card is replaced without reloading the page.
The page does not ask the station again on a timer. If a preview is not ready yet, the card shows a neutral
placeholder with the product type and tries once more after ten seconds.

## When it is empty

With no image received and indexed for the satellite, the page says so; cards appear as images arrive.

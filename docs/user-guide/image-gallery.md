# Image Gallery

The **Image Gallery** (menu *Images*) shows the images your station has received, newest first unless you choose otherwise, as a grid
of small previews (thumbnails). Every preview is made from an image stored on the station: nothing in the
gallery is an example, and with no images it says so.

## What you see

- **A card for each image**: its preview, the satellite and channel, the region when the image has one,
  the date and time, the product type and the reception status.
- **Date and time are in UTC**, and the zone is written next to the time. When an image does not carry its
  own time, the time shown is the time it was received, and the card says *time of reception*.
- **Reception status**: *Complete* (every part was received), *Incomplete* (part of the image is missing or
  was filled), *In progress* or *Status unknown*. The status is always written, not only colored.
- **Unknown values** are shown as *unknown*; the gallery never guesses a satellite or a channel.
- **The satellite is the one the image is of**, not the one your antenna points at. The GOES-19 broadcast also
  relays GOES-18 images: they are listed under **goes-18**, the satellite filter offers it next to *goes-19*, and
  their card says **Relayed via goes-19**. A card with no such line is an image of the satellite you receive. Which
  satellites' images a station receives, and what is not handled (the Himawari relay is *Not Implemented*):
  [GOES HRIT reception](goes-hrit-reception.md#which-satellites-images-a-goes-19-station-receives).
- **A preview that is not ready.** A preview is made by the station a moment after the image arrives (or the
  first time it is asked for). While it is made the card waits and asks again a few times; if the image cannot
  be previewed (for example it is damaged, or is not a grayscale image) the card keeps a neutral placeholder
  with the product type. The card still opens.

## Filters

The bar above the grid narrows the images by **satellite**, **channel**, **region**, **product type**, **format**,
**reception status** and **rule** (the rule of the [enhanced products](enhanced-products.md) that made a product), by a **date range** and by a **time of day**. Open a criterion (for example *Channel*) and tick one or
more values: an image is shown when it has **any** of the ticked values of a criterion, and it must satisfy **every**
criterion you use. Next to each value is the number of images that have it **under your other filters**, so you can see what
a choice would leave before making it. The values are the ones your images actually have; nothing is listed that was not
received, and an image that does not know a value (shown as *unknown*) cannot be selected by it.

- **Date range** and **time of day** are both in **UTC**, and the zone is written in the labels. The last day of the range is
  included, and the last minute of the time-of-day range is included. The time of day applies to every day of the range, so
  06:00 to 10:00 means *the morning passes*, not a single morning.
- Each active filter appears as a **chip** below the bar; the *x* of a chip removes that filter and **Clear all** removes
  every one. Changing a filter always goes back to the first page.
- The line above the grid says how many images match (*6 images match the filters*).
- On a narrow screen (under 880 pixels) the criteria are in a panel opened by the **Filters (n)** button, where *n* is the
  number of active filters; the chips stay visible.
- When no image matches, the gallery says **No images match the filters** and offers **Clear all filters**. This is not the
  same as **No images received yet**, shown when the station has stored nothing.

## Sorting and grouping

- **Sort by** the date and time (newest or oldest first), or by satellite, channel, region, product type, format or reception
  status; images that are equal by the chosen criterion keep the newest first.
- **Group by** one criterion (date in UTC, satellite, channel, region, product type, format or reception status): the grid is
  split into groups, each with a heading that shows its value and **how many images the group holds in the whole listing**,
  not only on this page. Groups follow one another in the order of their value (the newest day first for the date); the sort
  applies inside each group. A group that continues onto the next page shows its heading again. Images with an unknown value
  are in the group *Unknown*, last.
- Sorting and grouping are done by the station, so they work together with the pages.
- Your last sort and grouping are **remembered by the browser**; the filters are not, so the gallery always opens unfiltered.

## The address keeps the view

The filters, the sort, the grouping, the page and its size are all in the address of the browser, for example
`/image-gallery?page=1&size=24&satellite=goes-19&channel=C02&channel=C13&from=2026-11-13&sort=time&order=desc&group=date`. A
reload, the *Back* button and a copied or bookmarked address open the same view. The parameters are described in
[swr-image.md](../modules/swr-image.md#gallery-address-stable-contract).

## Pages

The gallery shows 24, 48 or 96 images per page (*Images per page*). The page is part of the address of the
browser (`?page=2&size=24`), so the *Back* button, a reload and a bookmark return to the same page.

## New images

When the station stores a new product the page shows *New images may be available*. The grid does not change
under your pointer: choose **Show newest** to load it again. The notice is shown only on the first page.

## Opening an image

Choosing a card opens the [Image Viewer](image-viewer.md) with that image. **Previous** and **next** image there follow
the gallery as you filtered, sorted and grouped it, and *Back to the gallery* returns to the same view. For an image
relayed through another satellite's broadcast the viewer's product information has a line **Received through** (for
example *goes-19*, with the sentence that the image is of *goes-18*).

## Comparing images

Choose **Select to compare** (above the grid) to put a box on every card. Mark **two** images: the first is A and the second B, and the bar above
the grid names them. A third cannot be marked until you clear one (its box stays disabled), so a mark is never replaced without you asking. The marks
stay while you change page, filter or group; **Clear selection** or leaving the mode removes them. With exactly two marked, **Compare** opens the
[comparison](image-viewer.md#comparing-two-images); *Back to the gallery* there returns to the same page and filters.

## Downloading from a card

Each card has a **Download** button under its details. It opens the same panel as the viewer ([Downloading](image-viewer.md#downloading)): **Download
original**, the checksum, and the derived versions, each labelled as derived. The card itself stays one link to the viewer.

## Where the previews are kept

Previews are stored in the `cache` folder of the data directory and can be deleted at any time: they are made
again when needed. They never change the original images. Their size (the longer side, 64 to 1024 pixels,
256 by default) is the option `images.thumbnailSize` of the Configuration page; previews already made keep
their size until they are made again.

## If the list is empty but images exist

The list comes from an index of the stored products. If images were copied into the products folder by hand,
or the database was lost, the index can be rebuilt from the files: `POST /api/v1/products/reindex` starts it
and `GET /api/v1/products/reindex` shows its progress. It only reads files; it never deletes or changes one. It also corrects
the satellite of images indexed before relayed images were listed under their own satellite (a GOES-18 image
received through GOES-19 was listed as GOES-19).

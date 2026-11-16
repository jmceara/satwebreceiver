# Image Gallery

The **Image Gallery** (menu *Images*) shows the images your station has received, newest first, as a grid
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
- **A preview that is not ready.** A preview is made by the station a moment after the image arrives (or the
  first time it is asked for). While it is made the card waits and asks again a few times; if the image cannot
  be previewed (for example it is damaged, or is not a grayscale image) the card keeps a neutral placeholder
  with the product type. The card still opens.

## Pages

The gallery shows 24, 48 or 96 images per page (*Images per page*). The page is part of the address of the
browser (`?page=2&size=24`), so the *Back* button, a reload and a bookmark return to the same page.

## New images

When the station stores a new product the page shows *New images may be available*. The grid does not change
under your pointer: choose **Show newest** to load it again. The notice is shown only on the first page.

## Opening an image

Choosing a card opens the Image Viewer with that image. The viewer is not available in this version: the
page says *Not Implemented*.

## Where the previews are kept

Previews are stored in the `cache` folder of the data directory and can be deleted at any time: they are made
again when needed. They never change the original images. Their size (the longer side, 64 to 1024 pixels,
256 by default) is the option `images.thumbnailSize` of the Configuration page; previews already made keep
their size until they are made again.

## If the list is empty but images exist

The list comes from an index of the stored products. If images were copied into the products folder by hand,
or the database was lost, the index can be rebuilt from the files: `POST /api/v1/products/reindex` starts it
and `GET /api/v1/products/reindex` shows its progress. It only reads files; it never deletes or changes one.

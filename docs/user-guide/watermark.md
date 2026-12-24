# Watermark

A **watermark** is a text, a logo or both, written into the images that leave your station. The image you received is
never changed: the station writes the mark into a **separate copy**.

> **Not available yet.** The engine and the settings exist, and the settings are checked and kept, but no image is
> marked and nothing is served differently until the screen (task 396) and the rules of the public gallery (task 397)
> are delivered. This page is completed with them.

## What it will do

- You choose where the mark applies: nowhere (the default), the public gallery, what is downloaded and exported, or both.
- With the public gallery covered, visitors get only marked copies. An image whose copy is not ready is not shown.
- The text can carry the station name, satellite, product, channel, region and UTC time of each image. Your station name
  becomes public only if you put it in the text.
- Position and size are fractions of the image, so one setting suits images of any size.

## What it does not do

A watermark shows where an image came from. It does not prevent copying: a mark in a corner can be cropped, and any mark
can be retouched. Repeating the mark over the whole image makes that harder. There is no hidden mark.

The settings are listed in [configuration.md](../operations/configuration.md) (`images.watermark`); the decisions are in
[ADR-043](../architecture/decisions/ADR-043-watermark.md).

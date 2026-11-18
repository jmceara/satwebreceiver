# Image Enhancement

Enhance a stored image — invert it, crop it, turn or mirror it, stretch its levels, adjust its gamma, apply a lookup table, or
colour it with a colour map or a gradient in physical units — see the result beside the
original, and store it as a **new version**. The original is never changed: every enhancement is a separate file
with the list of operations that made it recorded with it, and you can always go back to the image as received.
Technical description: [swr-image.md](../modules/swr-image.md#enhancement) and
[swr-image-proc.md](../modules/swr-image-proc.md).

## Open it

- From the **Image Viewer**, choose **Enhance** in the toolbar: the screen opens with that image.
- Or open `/image-enhancement?product=<identifier>` (the address the viewer uses). Without an image, the screen says
  so and points to the viewer and the gallery.
- Only images can be enhanced; a text product, or an image the server cannot decode (a colour or interlaced PNG), is
  refused with the reason. A server without the image service shows *Image enhancement is not available*.

## Build a chain

A **chain** is a list of operations applied in order, from the first. With no step the result is the original.

1. **Add step** and choose an operation. Each has its own values (sliders, choices), built from what the server offers,
   so an operation added in a later version appears without a new interface.
2. Change the values: the picture updates after a short pause. A value out of range is marked and the preview waits.
3. Move a step up or down, **reset** it to its default values, or **remove** it. A chain has at most 16 steps.

| Operation | What it does | Values |
|---|---|---|
| **Invert** | Reverses black and white. Doing it twice gives the image back | none |
| **Crop** | Removes a margin from each side | left, top, right, bottom, in % of the image (0 to 99.99) |
| **Rotate** | Turns the image clockwise | 90°, 180° or 270° |
| **Flip** | Mirrors the image | horizontal (left to right), vertical (top to bottom) or both |
| **Levels** | Stretches the range between a black point and a white point to the full range | black point and white point, in % of the full scale; the black point must be below the white point |
| **Gamma** | Brightens or darkens the mid-tones without moving black and white | gamma, 0.10 to 10.00 (1.00 changes nothing; above 1 brightens, below 1 darkens) |
| **Lookup table** | Replaces every value by the entry of a curve, spread over the range of the image | a curve (identity, inverted, S curve, cold tops), an imported table or your own numbers |
| **Colour map** | Makes a colour image from the grayscale one, by position in the range | a map (grayscale, thermal, viridis, magma, inferno, plasma), an imported map or your own colours |
| **Gradient** | Makes a colour image from the **physical value** of every pixel (kelvin and other units), the way Goestools makes the *enhanced* images | a gradient of the catalog, an imported one or your own stops |

Values that are positions (crop) or levels (levels) are **fractions of the image**, not pixels or counts, so the chain
gives the same result on the reduced preview and on the full image, and at 8 or 10 bits.

## Tables: curves, colour maps and gradients

The **Lookup table**, **Colour map** and **Gradient** steps take a **table**. Choose one from the list: the built-in tables of the
catalog, the tables you imported, or *Custom text* to write one. Next to a built-in table the screen shows what it is for, its unit
and range, and **where it comes from**: source, author and license, with a link. Every table taken from another project is
credited that way; the same credits are in `THIRD-PARTY-NOTICES.md`.

The catalog has the Goestools gradients for channels 07, 08/09 and 13/14/15 (the colours of the `chNN_enhanced` images), the
SSEC/CIRA-style channel 13 gradient of usradioguy.com, the SatDump tables for the longwave window, water vapour and the shortwave
window (also in a **transparent** variant, whose warm side is see-through so the image can lie over another), the gradients
of the Level 2+ products (sea and land surface temperature, CAPE, total precipitable water, rainfall rate, cloud top temperature and
height), and the perceptually uniform maps viridis, magma, inferno and plasma.

**A gradient needs the physical values of the pixels.** It colours a pixel by what it measures (237.9 K), not by its count, so it
works on an image that has an image data function (the ABI channels and Level 2+ products received over HRIT) and says so when it
does not. It is refused after a step that changes the counts (invert, levels, gamma, lookup table: the counts then no longer
mean kelvin); crop, rotate and flip keep the values. A temperature gradient is also refused on an image whose values are not
kelvin (for example the reflectance of channel 02). Between two stops the colour is interpolated; two stops a thousandth apart
make a **hard step** (the Goestools gradients step at 238 K from a grey scale to a colour scale).

**Import a table.** In the **Colour tables** panel (closed until you open it) choose the kind, give it a name and choose the file; the server reads and checks it
(at most 64 KiB) and keeps it in its data folder. Accepted:

- **Text**: for a gradient, lines `stop 237.999 #00ffff` (a value in the unit, then `#rrggbb` or `#rrggbbaa`), optionally
  `unit K`, `interpolation rgb` or `hsv`, and `strip 163 330 #ffffff …` for colours spread evenly between two values; for a colour map,
  `#rrggbb` colours; for a lookup table, numbers from 0 to 65 535. A `#` followed by a space starts a comment.
- **Goestools gradient file**: the `[handler.gradient.ch13]` blocks of a `goesproc` configuration (one table per block, in kelvin
  unless you say another unit).
- **PNG strip**: an image one pixel wide or high, 2 to 512 pixels, 8-bit grayscale or 16-bit grayscale (a lookup table), RGB or
  RGBA (a colour map; or a gradient when you give the value of its first and last pixel and its unit).

A table that is over the limits, cannot be read or has a value out of range is refused with the reason, and nothing is stored.
An imported table is used by copying it into the step, so a chain keeps working (and a saved version keeps its record) if the table
is later deleted from the library.

## Colour results

A colour map or a gradient makes a **colour image**, and nothing can follow it in the chain. The preview shows it in colour.
**A colour result cannot be stored as a version yet**: the gallery, the thumbnails and the viewer read grayscale images only, so the
*Save as a new version* button is disabled with the reason while the chain makes a colour image. A lookup table keeps the image
grayscale and can be saved like the other steps.

## Compare with the original

Choose what to show: **Enhanced**, **Original** or **Side by side**. **Reset to original** empties the chain. The
screen says the original is only read, never written.

The picture is a **preview**: made on the server on a reduced image, with 8 bits per pixel, so it is quick (a fraction of
a second on a full disk after the first one). The screen tells its size, the size of the full image and the bit depth of
the image. The stored version is made on the **full image at the bit depth it was transmitted with** (a 10-bit image stays
10-bit; nothing is reduced to 8 bits).

If the server is busy with other enhancements, the screen says so and asks again by itself; reception is never slowed
down, because enhancement runs at the lowest priority.

## Save a version

**Save as a new version** needs at least one step and no marked value. When it ends the screen shows the file name, size,
bit depth and checksum, and a link to download it. Saving the same chain on the same image again stores nothing: it answers
*Already stored*. An image can have at most 100 versions.

The version is also **listed in the Image Gallery**, under the product type **Enhanced**, with the satellite, channel, region and
time of the original and an **Enhanced version** mark; open it in the viewer from there or from **Saved versions**. Choose
the type *Enhanced* in the gallery filters to see only versions, or leave it out to see them beside the originals.

**Saved versions** lists what was made from this image, each with its chain, its picture, a download link and **Load chain
into editor** to start from it.

## What a version is not

- It has **no physical value**: after invert or levels the counts no longer mean kelvin, so the value under the cursor of
  the viewer is not offered for it (the original keeps it).
- It is not an original: it is not a reception product, its record is its chain, and it is removed together with its
  original by the retention policies (deletion only happens there).
- A version whose entry in the gallery was lost with the database is listed again by saving the same chain again.
- Only one channel (grayscale) images are enhanced in this version; a colour result is a preview only (above), and channel
  composites (RGB, false colour) come with the later tasks of the enhancement phase.

## Phone

The screen works at 360 px: the controls have touch-sized targets and the picture fits the width.

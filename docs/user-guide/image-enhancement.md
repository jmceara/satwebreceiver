# Image Enhancement

Enhance a stored image — invert it, crop it, turn or mirror it, stretch its levels, adjust its gamma — see the result beside the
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

Values that are positions (crop) or levels (levels) are **fractions of the image**, not pixels or counts, so the chain
gives the same result on the reduced preview and on the full image, and at 8 or 10 bits.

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
- Only one channel (grayscale) images are enhanced in this version; colour and composites come with the later tasks of
  the enhancement phase.

## Phone

The screen works at 360 px: the controls have touch-sized targets and the picture fits the width.

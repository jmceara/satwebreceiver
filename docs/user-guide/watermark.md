# Watermark

A **watermark** is a text, a logo or both, written into the images and animations that leave your station. The image you
received is never changed: the station writes the mark into a **separate copy**. The settings are in
**Configuration → Images → Watermark**, and one **Save** at the bottom of the page keeps them together with the rest of the page.

## Where it applies

| Choice | What is marked |
|---|---|
| Nowhere (the default) | Nothing. |
| Public gallery only | What visitors see on the public page. People signed in to the station, and what you download, are the original. |
| Downloads and exports only | What users download and what the station exports (animations, comparisons, contact sheets). The public gallery is not marked. |
| Everything that leaves the station | The public gallery, the downloads and the exports. |

The screens of the signed-in users, the measured values and every image made from the original never carry the mark. With the
public gallery covered, **no public image or animation is shown without its mark**: one whose marked copy is not ready is left
out of the gallery until it is. The mark is written into the file, not drawn by the page, so a visitor who saves the picture gets it.

## What the mark is made of

Choose **Text**, **Text and logo** or **Logo only**.

- **Text.** Up to 200 characters on 5 lines. The buttons under the box put a field into the text: station name, satellite,
  product, channel, region and UTC time of each image; the field is replaced by its value in every image. Your station name becomes
  public only if you put it in the text. Choose the font (Sora or JetBrains Mono), bold, alignment of the lines, colour, opacity,
  an outline and a shadow (offset, blur, colour, opacity). The letter size is a share of the image height; **Fill the rectangle**
  lets the letters take the largest size the rectangle holds, so resizing the rectangle resizes the text.
- **Logo.** Choose a PNG, JPEG or still WebP picture of at most 2 MiB and 2048 pixels on a side, or drop it on the box. It is kept
  on the station as a plain PNG named after its content; the station keeps the last 16 logos and never removes the one in use.
  The logo can sit beside or below the text, with its own size and opacity. A mark that needs a logo and has none is refused.
- **Repeat.** Repeating the mark over the whole image makes it harder to crop out, and it hides more of the image.

## Position and size: the editor

The picture under **Position and size** is a synthetic sample (a made-up globe, never one of your images), drawn **by the station
with the same engine that marks the real files**, so what you see is what is written. It is redrawn a moment after you stop editing.
Choose the shape of the sample (1:1 for a full disc, 16:9 or 4:3) to see how the mark falls on images of that shape.

- **Mouse or finger:** drag the dashed rectangle to move it; pull a handle to resize it. By default the rectangle keeps its shape;
  holding **Shift** while resizing does the opposite (or turn the switch off). It snaps to the safe margin and to the centre.
  On a touch screen the top and bottom handles are hidden; the corners and sides resize it.
- **Keyboard:** focus the rectangle; the arrows move it, **Shift** and the arrows resize it, **Ctrl** or **Command** takes a larger step.
  The new position is announced.
- **Nine places** put it against a margin or the centre in one click; **Back to the default place** restores it. The numbers
  (from the left, from the top, width, height, in percent) are the same values, for fine tuning.
- The position is stored as fractions of the image, so one setting suits an image of any size. The **safe margin** keeps it off the edges.
- While the text is empty the sample shows a stand-in text, so you can choose the place before writing the words; nothing of it is stored.

## When the settings change

Saving a different mark makes every copy already made **out of date**: the station makes them again in the background, newest
first, one product at a time and at most 30 a minute, with a low priority that never delays reception. Products received later
are marked as they arrive. The block **Marked copies of the public gallery**, at the end of the panel, shows the state, how many
products have the copy of the saved mark and how many are out of date, what could not be marked, the space the copies take, and has
**Regenerate now** and **Cancel**. The numbers are those of the saved settings: change the mark, press **Save**, then watch them.

While the scope covers the public gallery, a product is shown there only when its copy of the saved mark exists. Turning the
scope on, or saving a different mark, therefore makes the gallery empty or partial until the copies are made; the original is never
shown in the meantime. The panel warns you before you save such a change. A product that cannot be marked (a picture that cannot
be decoded, a damaged animation) is counted and stays out of the gallery.

With a scope that covers downloads and exports, the download of an image and of a stored version is the marked copy, made when it
is asked; if the mark cannot be drawn the download is refused instead of giving the original.

While an animation is exported under a watermark, the job shows a second stage (the copy with the mark); if that copy fails,
the animation is stored without a mark and the job says so, and the public gallery does not show it until it is marked.

## What it does not do

A watermark shows where an image came from. It does not prevent copying: a mark in a corner can be cropped, and any mark can be
retouched. Repeating the mark over the whole image makes that harder. There is no hidden mark.

## Backups

A backup carries the settings, which hold the **name** of the logo file, not the picture (the archive format has a fixed content).
After restoring on another station, upload the logo again: the same picture gets the same name, so the settings find it. Until then
the panel says the logo file is missing and the station marks nothing with it (it never marks without the logo it was asked for).

The settings are listed in [configuration.md](../operations/configuration.md) (`images.watermark`); the decisions are in
[ADR-043](../architecture/decisions/ADR-043-watermark.md).

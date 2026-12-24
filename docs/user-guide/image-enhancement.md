# Image Enhancement

Enhance a stored image — invert it, crop it, turn or mirror it, stretch its levels, adjust its gamma, apply a lookup table, or
colour it with a colour map or a gradient in physical units — see the result beside the
original, and store it as a **new version**. Or merge three channels of one scan into a colour picture
([RGB composition](#rgb-composition)). The original is never changed: every enhancement is a separate file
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
| **Brightness** | Makes every value lighter or darker by a fraction of the full scale; black and white are clipped | offset, -100 % to +100 % (0 changes nothing) |
| **Contrast** | Spreads the values away from a pivot, or flattens them towards it | gain, 0.00 to 4.00 (1.00 changes nothing), pivot, 0 % to 100 % of the scale (50 % is the middle) |
| **Gamma** | Brightens or darkens the mid-tones without moving black and white | gamma, 0.10 to 10.00 (1.00 changes nothing; above 1 brightens, below 1 darkens) |
| **Sharpen** | Makes edges crisper (an unsharp mask). It also sharpens noise, so use the threshold to leave small differences alone | radius 0.3 to 10.0 pixels, amount 0.00 to 5.00 (0 changes nothing), threshold 0 % to 100 % of the scale |
| **Median filter** | Removes isolated wrong pixels (salt and pepper, bit errors from a weak signal) and keeps edges | window 3 x 3 or 5 x 5 |
| **Gaussian smoothing** | Blurs the image to soften fine noise; it also softens detail | sigma 0.3 to 10.0 pixels |
| **Bilateral filter** | Smooths noise but keeps edges. It is the slowest filter: on a full disk radius 5 takes about 11 seconds on a PC and much longer on a Raspberry Pi | radius 1 to 5 pixels, spatial sigma, range sigma (% of the scale) |
| **Equalize histogram** | Spreads the values so every level is used about equally often; raises the contrast of a dull image. It depends on the whole image, so the same step gives a different result on another image | none |
| **Adaptive equalization (CLAHE)** | Equalizes the contrast **tile by tile** and blends the tiles so no seam shows, which brings out local structure (cloud texture, coastlines) that a global equalization drowns. It also raises noise in flat areas; lower the clip limit to be gentler. On a full disk it takes well under a second on a PC | tiles across and down 1 to 64 (default 8 x 8), clip limit 1.00 to 40.00 (default 3.00; 1.00 is almost no change, 40.00 is close to plain tile-by-tile equalization) |
| **Map overlay** | Burns the country borders (with coastlines and lakes), the state and province lines and/or a latitude and longitude grid into the picture, white, black or gray, with the width in pixels of the full image and an opacity. It needs the image to have its **navigation** and to be **before any crop, rotate or flip** (they move the pixels); otherwise the step is refused and says why. It is a visual aid, accurate to a few pixels, and it takes a grayscale image: it cannot be put after a colour step (to see the lines over a colour image use the viewer layer) | borders, states and provinces, grid, grid step 1 to 30 degrees (10), colour (white), width 0.3 to 10.0 px (1.0), opacity 0 to 100 % (100) |
| **Stretch between percentiles** | Ignores the darkest and the brightest few percent and spreads the rest over the whole scale; less sensitive to a few stray pixels than Levels | low percentile 0 % to 100 % (default 2), high percentile 0 % to 100 % (default 98), low below high |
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
The *Lookup table* also has the **USRadioguy channel 02 curve** (Carl Reinemann and Pieter Noordhuis, BSD-2-Clause), the contrast curve of the visible channel that
the USRadioguy false colour uses for its rows.

**A gradient needs the physical values of the pixels.** It colours a pixel by what it measures (237.9 K), not by its count, so it
works on an image that has an image data function (the ABI channels and Level 2+ products received over HRIT) and says so when it
does not. It is refused after a step that changes the counts (invert, levels, brightness, contrast, gamma, sharpen, median, gaussian, bilateral, equalize, percentile stretch, CLAHE, lookup table: the counts then no longer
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

A colour map or a gradient makes a **colour image**, and only the legend and caption band can follow it in the chain. The preview shows it in colour and
marks it *Colour result*.
**A colour result can be saved** like any other chain: *Save as a new version* stores an 8-bit colour image (RGB, or RGBA when the
table has transparent parts), listed in the Image Gallery with a colour thumbnail and opened in the Image Viewer with zoom, like a
grayscale version. *Saved versions* and the result of a save say *RGB colour* or *RGBA colour (with transparency)*. A lookup table
keeps the image grayscale and is saved like the other steps.

A colour version is **a picture to look at, not a calibrated measurement**: the colours stand for values, but the file holds no
counts and no physical value, and **it cannot be enhanced further**. In the Image Viewer the *Enhance* action of a colour version is
disabled with the reason; enhance the original image instead (the version keeps its chain, and *Load chain into editor* copies it
into the original's screen). The server refuses a chain that starts from a colour version.

## Legend and caption band (task 248)

*Legend and caption band* is the one step that can **follow a colour step**. It adds a band **below** (or **to the right of**) the picture with
a caption and, for a picture coloured by a gradient or a colour map, the colour scale with its values (in kelvin and degrees Celsius for a
temperature); the band is added, never drawn over the image, so no pixel of the picture changes. The caption text is a template with the
fields `{satellite}`, `{product}`, `{channel}`, `{region}`, `{time}`, `{recipe}` and `{station}` (blank is *satellite, product, region,
time*; `{recipe}` and `{station}` are empty for now). The band can be dark or light, and the words burned into it (and the decimal comma) are in English or Brazilian
Portuguese, as chosen. A grayscale picture gets the caption only. The step is not part of the automatic colour products; the Image Viewer offers
*Download with legend* instead ([Colour legend](image-viewer.md#colour-legend-task-248)). The text is drawn with a small built-in font, so a very
unusual character shows as `?`.

## RGB composition

The screen has two modes, as tabs: **Operation chain** (above) and **RGB composition**. A composition takes **three grayscale
originals of one scan**, one for each of **red, green and blue**, applies steps to each channel, merges them and stores the result as a
**colour version** linked to all three originals. The image the screen was opened for is the **anchor**: the sources are looked for in
its scan. A mode that the server cannot offer is not shown.

**What belongs together.** Sources are accepted only when they are the same observation, and the screen shows what is refused instead of
hiding it:

- the same **satellite** and the same **region**, or, for the channel images of a Meteor pass, which have no region, the same
  **pass** ([Meteor-M LRPT](meteor-lrpt.md));
- scan times within **60 seconds** of each other (the bands of one scan are observed together; the next full disk scan, 10 or 15 minutes
  later, is refused). The limit comes from the documented behaviour of the scan, not from a measurement of your files;
- **complete originals**, or originals received incomplete whose missing parts the station knows: such a file is listed with *incomplete:
  its missing parts stay marked in the result*, and the stored colour version is marked **incomplete** with those parts covered in the
  viewer. A file received incomplete whose missing parts are not known is listed with its reason, because the part that is missing would
  be black in the picture;
- **never a derived version**: an enhanced version would be enhanced twice, so a screen opened on a version says it cannot be a source and
  asks for a received image;
- the channel of each file is the one the recipe asks for the role, and the three files have the same proportions (see *Alignment*).

**Choose a recipe.** A **recipe** says which channel feeds each role and which steps are applied. Choose one under **Recipe**: a **built-in
example**, a recipe you **saved**, or **Custom**. The examples are **examples, not calibrated products**: they use the counts as
transmitted, not radiances, reflectances or temperatures, they are loosely modelled on combinations of other software, and none is the
product of a weather service. The infrared channels (7 to 16 of the ABI) are transmitted as **inverted counts** (the highest value is the
coldest), so cold cloud tops are bright in them; the screen says so under each infrared role. A recipe chooses *channels*, not files: the
files are the originals of the anchor's scan that have those channels.

**Sources.** For each role, **Channel for Red** (and Green, Blue) lists the originals of the scan, one per channel, with their scan time and
size; a file that cannot be a source is listed with the reason and cannot be chosen. A recipe fills the three channels; you can change one
by hand. The screen then finds the file of each channel in the scan and shows, for each role:

| Status | Meaning |
|---|---|
| **Found** | The file, its scan time and its offset from the anchor in seconds, with a link to open it in the viewer |
| **Missing** | No complete original of that channel was received in this scan |
| **Refused** | A file exists but cannot be used, with the reason: incomplete, a derived version, no channel, another satellite or region, a scan time too far from the others, a different shape |

The preview and **Save composition** wait until every role has a file; the screen says which one is missing. The reason of a refusal by the
server (for example a file that changed after it was chosen) is shown on the role it is about.

**Steps.** Behind each role, **Adjust Red** (and Green, Blue) opens a chain applied to **that channel alone**, before anything else, at the bit
depth it was transmitted with: **Invert**, **Levels**, **Brightness**, **Contrast**, **Gamma**, **Sharpen** and **Lookup table**. **Adjust the final steps** opens a chain applied after
the merge to the three colour channels alike: those four and **Crop**, **Rotate** and **Flip**. Crop, rotate and flip are not offered on one
role because they would move that channel against the others. A **colour map** or a **gradient** is never offered: the result is already
colour, and a gradient needs the physical value of a channel. The forms are the same as in the operation chain; a value the server
refuses is marked on the role and the step it belongs to.

**Alignment.** The channels of one scan can have different resolutions. The picture has the size of the **largest** source; a smaller one is enlarged by bilinear interpolation, with the pixel
centres aligned and the edges clamped, in integer arithmetic so the same files and recipe always give the same bytes. A source whose
proportions differ from the largest is **refused, never stretched**.

**Preview.** The picture is made on the server from the three files **reduced to a screen** and is an 8-bit colour picture; it updates after a
short pause, and a busy server is waited out as in the operation chain. Reception is never slowed down. The stored composition is made
from the full-size originals.

**Save the recipe.** Give it a **name** (and a description) and choose **Save recipe**: it is kept in the server's data folder under an
identifier made from the name (lower case letters, digits and dashes). If a recipe already has that identifier the screen asks before it
**replaces** it; an identifier of a built-in example cannot be replaced. **Delete recipe** removes a saved recipe after a confirmation;
compositions already stored keep their own copy of the recipe. The library holds a limited number of recipes and says how many.

**Save the composition.** **Save composition** stores an **8-bit RGB** colour version (a PNG) linked to its three sources and to the recipe
that made it. It says *Composition stored*, or *Already stored* when the same recipe on the same files had been stored before; nothing is
written twice. The result shows the file, its size, the grid the sources were brought to and the three sources, with **Open in viewer**. The
version is listed in the Image Gallery (type **Enhanced**, beside its red source) and under **Saved versions** of *each* of the three
originals. A composition counts for the limit of 100 versions of its red source.

**Saved versions** shows a composition with its **sources by role and channel** (one that was removed from the index is marked *Removed*),
its **RGB colour**, its recipe, **Open in viewer** and **Load recipe into editor**. A composition has no chain, so *Load chain into editor* is
not offered for it. In the Image Viewer a composition shows a notice that links **all three** sources, and *Enhance* stays unavailable: like
every colour version it is a **picture to look at, not a calibrated measurement**.

## False colour (task 105)

False colour pictures are **visual enhancements, not calibrated measurements**: they make clouds, land and water easier to tell
apart, and the colours are not temperatures or reflectances. Every one of them is listed under **Examples** in the *RGB
composition* mode and is labelled so, with the credit of its tables.

1. Open a channel 02 or 13 image of the scan, choose **RGB composition** and pick a recipe:
   * **False colour (FC)** is the Goestools `fc` product: channel 02 (through the wx-star contrast curve) picks the row and channel 13
     the column of the wx-star colour table. *False colour (FC), 20 % saturation* is the same at 20 % saturation, and *False
     colour, usradioguy.com table* uses the table (version 2.8) and curve of usradioguy.com, which brings out land and may turn winter
     scenes bluish. They need channels **2 and 13 of one scan**.
   * **False colour, USRadioguy night table** and **natural table** read the same channels through other tables of the USRadioguy
     edition of Goestools (Carl Reinemann and Pieter Noordhuis, BSD-2-Clause): the night table keeps the cloud tops visible in blue-grey where
     channel 02 is dark, the natural table is experimental (its land colours are guessed from brightness and temperature).
     **False colour, Himawari-9 table (day)** and **night table** need the bands **VIS and IR1** of one relayed Himawari-9 scan; they
     use the Himawari curves that bring the relayed counts to the scale of the GOES channels. The credit is shown with each recipe
     and in the list of 2-D tables.
   * **USRG GeoColor** and **USRG GeoFusion** (channels **2 and 13**, or **VIS and IR1** for the Himawari-9 ones, of one scan) are the
     [products of the same name](enhanced-products.md); the image must be georeferenced. The land colour is a climatology.
   * **Split window difference** colours the difference between channels 13 and 15 (channels 13 and 15), from -10 K to +10 K.
   * **Day cloud convection** and **Day rocket plume** colour channel 02, 13 or 07 and 08 in kelvin, read from the image data
     function; they are meaningful by day.
   * **Nighttime microphysics** (channels **15, 13 and 07** of one scan) colours the difference 15 - 13 in red (-6.7 to +2.6 K), the
     difference 13 - 07 in green (-3.1 to +5.2 K) and channel 13 in blue (243.55 to 292.65 K), calculated in kelvin from the image data
     function at the bit depth the channels were sent with (credit: SatDump). It is meant for the night; a channel without an image
     data function is refused and says which role it is.
   * The plain **7-13-15** and **789** recipes are three-channel RGB.
2. The sources are found for you among the originals of the same scan (same satellite, region and a scan time within 60 s); a mismatch
   or an incomplete image is refused and says which role is at fault. Channels of different sizes (channel 02 is larger than
   channel 13) are brought to the larger grid.
3. Preview, then **Save a version**: the result is a colour version, listed in the Image Gallery, and every parent is recorded.
4. **At night** channel 02 is dark, so the picture is the infrared grey scale of channel 13 (and the cold cloud colours); that is how
   Goestools behaves too.

**2-D tables.** Open the **Colour tables** panel and look under *False colour tables (2-D)*: the built-in tables are listed with the
author, source and license of each, and the imported ones with a **Delete** button (it asks first). To import one give an identifier
(lower case letters, digits and single dashes, up to 48), a name, the table as a PNG of 256 x 256 pixels (8-bit RGB or RGBA) and,
if you have one, the curve of the rows as a PNG of 256 x 1 pixels (8-bit grayscale; it takes the identifier of the table); tick
*Replace* to overwrite an imported table of the same identifier. A file over the size limit is refused before it is sent, and the
server's refusals (not a PNG, wrong size or format, identifier taken, library full) are shown with their reason. The table is then
named in a recipe as `"merge": {"kind": "lookup2d", "table": "<id>"}` (API: [swr-api.md](../modules/swr-api.md)).

## Blends, layers and day/night (task 247)

Some pictures put **two colour renditions of the same scan** together: the false colour with the cold cloud tops of the infrared in colour over it, or the false colour by day
and the infrared by night. They are **visual enhancements, not calibrated measurements**, and every one is listed as such with the credit of its tables. Open the **Blend and
layers** mode of this screen, pick a recipe and an image of the scan:

* **False colour + IR cold tops (blend)**: the false colour (channels 2 and 13) with the enhanced infrared of channel 15 laid over it at an **opacity** (55 % by default, as the
  usradioguy.com pictures). The whole picture takes some of the infrared colours; lower the opacity for more of the false colour.
* **False colour + IR cold tops (layer)**: only the **coloured** cold tops of channel 13 lie over the false colour (the warm side of its gradient is transparent); everything else is
  the false colour untouched. A layer can also be keyed on a **colour** (every pixel within a tolerance of it is treated as empty).
* **False colour day / IR night**: the false colour where the sun is up and the infrared of channel 13 where it is down, mixed through a **twilight band** (0 to 8 degrees of sun
  elevation by default; the picture is fully day above the upper elevation and fully night below the lower one). The sun elevation of each pixel comes from the **navigation** of the
  image at the **start of the scan**, so an image without navigation cannot be merged, and near the line between day and night of a full disk it can be off by up to about two
  degrees because the scan takes about ten minutes. Pixels outside the disk count as night. At local noon over the Americas nearly the whole disk is day: the infrared shows only
  where the sun is below the horizon (the polar rim in winter, the night side at other hours).

The screen finds the channels each recipe needs in the scan of the image you opened and says which are **found**, **missing** (nothing of that channel was received in the scan) or
**refused** (for example incomplete, or more than 60 seconds from the others), with the reason; nothing is hidden and nothing is replaced silently. Both renditions must be the same size.
**Save composite** stores the picture as a new version linked to **every source image**; it is listed under each of them, and saving the same recipe on the same files again says
*Already stored*. The originals are never changed. There is no night underlay with city lights: the night side is the infrared alone.

## Automatic colour images

The station can make the coloured images by itself as images arrive, from rules, with no channel, recipe or gradient to choose: see
[Enhanced products](enhanced-products.md) (Configuration → Images, *Colour images like Goestools*). Use the screens above to make one
version by hand with your own choices.

## Compare with the original

Choose what to show: **Enhanced**, **Original** or **Side by side**. **Reset to original** empties the chain. The
screen says the original is only read, never written.

The picture is a **preview**: made on the server on a reduced image, with 8 bits per pixel, so it is quick (a fraction of
a second on a full disk after the first one). The screen tells its size, the size of the full image and the bit depth of
the image. The stored version is made on the **full image at the bit depth it was transmitted with** (a 10-bit image stays
10-bit; nothing is reduced to 8 bits).

If the server is busy with other enhancements, the screen says so and asks again by itself; reception is never slowed
down, because enhancement runs at the lowest priority.

## Editing a stored product (task 273)

**Edit** in the Image Viewer of a derived product opens this screen filled with what made it: the chain on the same original, or the
composition or composite with its recipe, its mode and **the same source files** (a note says so; choosing another channel or recipe looks
for the files of the scan again). A note at the top names the product being edited; saving stores a new product beside it.

A composition and a composite have a **Map and legend** box after their own steps: the *Map overlay* (borders, states, latitude and
longitude grid) and the *Legend and caption* band, applied to the finished colour picture as the automatic rules apply them. The overlay needs
the navigation of the sources; without it the step says so. A false colour made by a rule arrives with its borders already in this box.

## Save a version

**Save as a new version** needs at least one step and no marked value. When it ends the screen shows the file name, size,
bit depth and checksum, and a link to download it. Saving the same chain on the same image again stores nothing: it answers
*Already stored*. An image can have at most 100 versions.

The version is also **listed in the Image Gallery**, under the product type **Enhanced**, with the satellite, channel, region and
time of the original and an **Enhanced version** mark; open it in the viewer from there or from **Saved versions**. Choose
the type *Enhanced* in the gallery filters to see only versions, or leave it out to see them beside the originals.

**Saved versions** lists what was made from this image, each with its chain, its picture, a download link and **Load chain
into editor** to start from it.

## Processing history (task 106)

**Processing history** (under *Saved versions*) records how every version of this image was made: the date and time (UTC), the
version of the software, every step with the **version of its operation** and its values, and the original or originals it came
from (a composition lists all three, with their roles). The record is written when you save, so it stays true if a later
release changes what an operation does: the history says which version made the picture.

- **Apply to another image…** takes the chain of a version, asks which image to apply it to (the list starts with images of the
  same satellite, channel and region) and stores the result as a new version of **that** image. If the chain uses an operation or
  an operation version this server no longer has, the button is disabled and says why, and nothing is stored. A version made by an
  RGB composition or a composite is not applied as a chain: use *Compose* with its recipe.
- **Delete version** removes one derived version, its file and its record, after you confirm. Only derived versions can be
  deleted this way: **an original is never deleted here**, and the originals a version was made from are not touched. A version that
  was made from several originals is deleted once, and its entry disappears from the history of each. This cannot be undone; save
  the chain again to make the version again.

The same history is in the Image Viewer (Advanced mode, [Image Viewer](image-viewer.md#processing-history-task-106)).

## What a version is not

- It has **no physical value**: after invert or levels the counts no longer mean kelvin, so the value under the cursor of
  the viewer is not offered for it (the original keeps it). For a colour version the card instead shows the **colour** of the
  pixel (see [Image Viewer](image-viewer.md#value-under-the-cursor)), never a count or a value.
- It is not an original: it is not a reception product, its record is its chain, and it is removed together with its
  original by the retention policies, and you can delete it yourself under [Processing history](#processing-history-task-106).
- A version whose entry in the gallery was lost with the database is listed again by saving the same chain again.
- Only one channel (grayscale) images are enhanced by a chain; the result may be colour (above), but a colour version cannot be the
  start of another chain, nor a source of a composition. The RGB composition above merges three channels with the steps you choose;
  false colour products and anything calibrated come with later tasks.

## Phone

The screen works at 360 px: the controls have touch-sized targets and the picture fits the width.

## Histogram

Under the picture, the **Histogram** card shows how many pixels have each value in the original and, once the chain has a step, in its result. It is drawn from the
same reduced picture as the preview, at the bit depth the image was transmitted with, in 128 groups of values, with a linear or a **logarithmic scale** (the logarithmic
one keeps a few very tall groups from hiding the rest). For an incomplete image the lines that were never received are **not counted** and the card says how many pixels
were left out; **Equalize histogram**, **Adaptive equalization (CLAHE)** and **Stretch between percentiles** leave those lines as they are and keep the rest off the fill value. A step placed after one that
changes the values (levels, gamma, ...) no longer knows which lines were missing, so put these two first. If the server cannot make the histogram, the card says so; the
preview and the chain are not affected.

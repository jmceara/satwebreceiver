# Image Viewer

The **Image Viewer** shows one image your station has stored, with the information the station holds about it. It
has no entry in the menu: you open it by choosing a card in the [Image Gallery](image-gallery.md). Everything it
shows comes from the stored product; nothing is an example.

## What you see

- **The image**, fitted to the available area with its proportions kept: it is never cropped and never stretched
  (an image smaller than the area is shown at its own size, never enlarged on its own).
  The area around it is a neutral gray, so the edges of the image can be seen in the light and in the dark theme.
  While the image loads, a progress bar and the percentage are shown. If it cannot be shown, the viewer says why
  and offers *Try again*.
- **Product information** beside the image (below it on a narrow screen): satellite, channel, date and time,
  region, product type, format, dimensions in pixels, bit depth, file size and the reception status. The time is
  in **UTC** and the zone is written next to it; when the image does not carry its own time, the time of reception
  is shown and the panel says so. A value the image does not have is shown as **—**, never as zero. The satellite is
  the one the image is **of**; an image the broadcast of another satellite relayed (a GOES-18 image received by a GOES-19
  station) has a line **Received through** naming the satellite of the reception and saying so
  ([which satellites' images a GOES-19 station receives](goes-hrit-reception.md#which-satellites-images-a-goes-19-station-receives)).
- **Kind of image and colour.** For an ABI image the panel says what kind of image it is. An image with a channel
  (for example *Channel 13*) is **a single channel, shown in greyscale; it is not a colour product**. An image with no
  channel (a derived Level 2 product such as the cloud top temperature) says that it has **no ABI channel**: it is one
  quantity in greyscale, not a single-band image and not a colour product. The line *Colour product (FC)* shows
  the state **Not Implemented**: false colour is composed from channels 02 and 13 and is not available in this
  version (see the [Product Catalog](product-catalog.md)).
- **Shown as.** This line says what is on screen: *Preview, a reduced copy (JPEG)*, *The original, as stored*, or
  *Display rendition*.
- **Zoom and navigation controls** above the image: zoom out and in, fit to window, actual size, the zoom level,
  the *Smooth pixels* and *Keep the view* switches, the keyboard shortcuts, and previous and next image with the
  place of the image in its listing (*Image 24 of 310*).

## Reading the greyscale

The grey levels are the values the satellite transmitted; the station applies no contrast, colour table or
inversion. For the infrared channels (for example 7, 13, 14 and 15) and for the cloud top temperature the scale is
**inverted**: the coldest temperatures are the lightest and the warmest the darkest. Clouds therefore look white and
warm surfaces such as land by day look dark, while the ocean is a lighter grey. A product defined only where there
is a cloud (the cloud top temperature) is black elsewhere. The table that gives the temperature of each level is in
the source headers of the image (`lrit.data_function`, in the metadata panel), and the viewer reads it for you:
see [Value under the cursor](#value-under-the-cursor). Goestools writes the same transmitted values before any
enhancement.

## Value under the cursor

For an image whose product carries its **image data function** (the CMI channels of a real GOES-R reception
carry it), the card *Value under the cursor* under the picture shows what the grey level under the
mouse pointer means. Move the pointer over the image (or tap on a touch screen) and, a moment after it
stops, the card shows:

- the **position**: the column and line of the pixel in the original image, counted from 0;
- the **count**: the grey level of that pixel as it was transmitted (0 to 255), read from the stored original, not
  from the picture on the screen, so a zoomed preview never changes it;
- the **value**: the physical quantity for that count, in the unit of the product. For the infrared channels it is
  the brightness temperature in kelvin, and the card also gives it in degrees Celsius (kelvin minus 273.15); for
  the visible channel it is the reflectance factor (a number without a unit); for a Level 2+ product it is the
  quantity and unit the product itself names.

Example, channel 13 of GOES-19: count 255 is 89.62 K (-183.53 °C) and count 0 is 340.35 K (67.20 °C), which is why
the coldest cloud tops are the lightest pixels.

What the card does not do:

- It is **absent** when the product has no image data function (an NWS image, a text product, an image stored
  without the record); nothing is estimated for it.
- A line of an incomplete image that was never received says *Not received* instead of showing a temperature: the
  count of such a line is the fill value, not a measurement.
- It reads **8-bit** originals; for any other depth the card says that the values of the pixels cannot be read.
- The black space around the disk is read like any other pixel (in a real channel 13 full disk its count is 0,
  which is 340.35 K); for an image with navigation the card says the pixel is *off the disk* (see below).
- It follows the pointer only; there is no keyboard equivalent yet.

The first value read for an image takes a moment (the server decodes the original once and keeps it for two
minutes); the next ones follow the pointer.

### Latitude and longitude

A GOES-R image (GOES-19 or a relayed GOES-18 full disk, a mesoscale sector) carries its **navigation**: the
geostationary projection it was made in. For such an image the card also shows the **latitude** and **longitude** of
the centre of the pixel under the pointer, with N or S and E or W (in Portuguese N or S and L or O), to three decimals
(about 100 m; a pixel is 2 km wide under the satellite and wider toward the edge of the disk). A pixel of the space
around the Earth says *Off the disk* instead. The position comes from the image's own navigation headers, in its own
projection: nothing is reprojected or estimated. On a real full disk the coordinates match known coastlines within
about 2 pixels.

An image without navigation (an NWS image, an image stored without its record) shows no latitude or longitude. The
card appears for an image that has a navigation even if it has no image data function. A derived version uses the
navigation of the images it was made from ([below](#a-derived-version)).

### A derived version

A derived version (an enhanced channel, a false colour, a composite) has no headers of its own, but it shows the same
place on Earth as the received images it was made from. When none of its steps moved the pixels (no crop, rotation or
flip), the card reads from those images:

- the **latitude and longitude**, from the navigation of one of them, named in the note under the card;
- the **value**: the count and the physical value of the first **infrared** channel of the recipe (for a false
  colour, channel 13: the brightness temperature in kelvin and in °C), or of another calibrated channel when there is no
  infrared one. The *Source pixel* row names the channel and the pixel of that channel the value comes from: when the
  version is larger than the channel (a false colour is made at the size of the visible channel, the infrared is
  enlarged), it is the infrared pixel that holds the centre of the pixel you point at. The value is the transmitted
  count of that pixel, never the blended value used for the colour.

The colour of the pixel of the version is still shown, as for any colour version: the colour is a picture, the
value is the measurement of the source. A version that cannot read its sources says why: it was made before recipes
were recorded, a step moved its pixels, its sources are no longer stored, or none of them has a navigation or a
calibrated channel. Pixels of a legend band added below or beside the image have no location and no value.

### A colour version

A **colour version** (an enhanced version made with a colour map or a gradient, see
[Image Enhancement](image-enhancement.md#colour-results)) has no count and no physical value: a colour is not a measurement. For it the
card shows the **position**, the **colour** of the pixel as a small swatch with its `#rrggbb` text, the **red, green and blue**
samples (0 to 255) and, for a version with transparency, the **opacity** (0 to 255 and as a percentage). The swatch is drawn over a
checkerboard so a transparent pixel can be told from a plain one. The toolbar's **Enhance** action is disabled for a colour
version, with the reason, because a colour image cannot be the start of a chain.

An **RGB composition** (see [Image Enhancement](image-enhancement.md#rgb-composition)) is a colour version made from three originals. Its
notice names the composition and lists **all three sources**, each with its role (red, green, blue), its channel and a link that opens it in
the viewer, instead of the single link to the original of an enhanced version.

## Display rendition

A browser shows 8-bit images as they are stored. The images the station receives from some satellites have more
bits per pixel (for example 10 bits stored in a 16-bit file), which a browser shows almost black. For those the
station makes, once, a **display rendition**: the same pixels mapped to 8 bits, with no contrast change. The panel
then says *Display rendition* and gives the size shown and the dimensions and depth of the **original**, which is
stored unchanged: the viewer never replaces or modifies a stored file. The first time you open such an image it
can take a few seconds (the viewer says *Preparing the display image*); the rendition is kept in the `cache`
folder of the data directory and can be deleted at any time.

## Full screen

Choose **Full screen**, or press **F** while the focus is in the viewer. To leave, choose **Exit full screen**, or
press **F** or **Esc**. Focus stays inside the viewer while it is in full screen and goes back to the button when
you leave, so the keyboard alone is enough. If your browser does not offer full screen, the viewer expands over
the page instead and works the same way.

## Zoom and pan

The zoom is shown as a percentage of the **original pixels**, whichever copy is on screen: at **100 %** one pixel of
the image is one pixel of your screen, at 200 % it is two. The smallest zoom is *fit* (the whole image in the
area); the largest is **800 %**. Zoom with the wheel or the pinch gesture (about the pointer or the fingers), the
**Zoom in** and **Zoom out** buttons, or the keys. Move the zoomed image by dragging it with the mouse or a finger,
or with the arrow keys; the image can never be moved so that it leaves the area. **Fit to window** shows the whole
image again, **Actual size (100 %)** goes to 100 % about the centre of the area.

At 100 % and above, pixels are drawn sharp so you can inspect them; the **Smooth pixels** switch (or **S**) smooths
them instead.

### Detail while you zoom

The viewer starts with the **preview**, a reduced JPEG copy made by the station (task 219). When you zoom in past
what the preview has, the viewer asks the station for the **zoom tiles** (JPEG pieces of the image at several
resolutions), draws only the pieces that are in view and keeps the preview underneath until they arrive. If the
tiles are not ready yet the preview stays and the viewer says so; it asks again every two seconds. An image that is
not larger than its preview has no tiles, and the preview is all there is (it is JPEG, so it is not the stored
file; the original is downloaded by the export of a later version). Tiles are JPEG renditions of the original: the
original is never changed. An image the station cannot make a preview of is shown from the stored image itself.

## Previous and next image

The **Previous image** and **Next image** buttons (or **P** and **N**) move through the **listing the viewer was
opened from**, in the order and with the filters of the gallery, across its pages. The first image of the listing
has *Previous* disabled and the last has *Next* disabled. The place in the listing and the way back to the
gallery follow you: *Back to the gallery* leads to the gallery page that holds the image you are on.

The listing is in the address of the viewer (`product`, `page`, `size` and the filters and sort), so reloading the
page, or using the browser's back and forward buttons, shows the same image with the same neighbors. An image that
is not part of the listing (for example it was removed meanwhile) has both buttons disabled and says so.

**Keep the view for an image of the same size.** With this switch on, moving to an image with the same dimensions
keeps the zoom and the position, which makes it easy to compare the same area over time. Otherwise (and for an image
of other dimensions) the next image opens fitted.

## Keyboard shortcuts

They work while the focus is in the viewer (the image area or its buttons) and are off while a form field has the
focus. The **Keyboard shortcuts** button of the viewer lists them.

| Key | Action |
|---|---|
| **+** (or **=**) | Zoom in |
| **-** | Zoom out |
| **0** | Fit to window |
| **1** | Actual size (100 %) |
| **Arrow keys** | Move the zoomed image (only when zoomed, with the focus on the image area) |
| **P** / **N** | Previous / next image |
| **S** | Smooth or sharp pixels |
| **F** | Full screen (**Esc** leaves) |

Every function is also a button, so the pointer is never required. Touch: drag with one finger, pinch with two.
(Swipe to change image and double tap to zoom are added by a later version.)

## Back to the gallery

*Back to the gallery* (and the *Image Gallery* step of the breadcrumb) returns to the page of the gallery you came
from.

## When the image is not found

If the identifier in the address is unknown (for example the image was removed) or is not valid, the viewer says
**Image not found** and links to the gallery.

## Incomplete images

An image whose status is *Incomplete* or *In progress* opens with its status, and the parts that were **not received** are marked over the
picture with a hatched pattern; the legend under the viewer says **Not received**, how many areas and lines they are, and the **Completeness** line
of the product information gives the real count, such as *14 of 16 segments*. When the number of segments is not known, only the count received (or
*Segment count not available*) is shown: no percentage is ever calculated. The marks follow zoom and pan. **Hide pattern** removes the hatch; the
areas stay empty. Nothing is drawn, filled or estimated for a part that was not received. The note under the viewer says why the image is incomplete
when the product states it (for example *Segments were not received*, or that reception ended because no segment arrived for 15 minutes). If the
product does not say which parts are missing, the viewer says so and shows the file as stored, with nothing marked.

An image that is *In progress* is refreshed while it is received (at most every two seconds) and keeps your zoom and position; when reception ends
its status becomes *Complete* or *Incomplete*. The gallery card of an incomplete image shows the same status and counts, and its thumbnail shows only
the received data.

## Metadata and history

The **Metadata and history** button under the product information opens a panel (a sheet at the bottom of the screen on a narrow screen). Press
`Escape` or the close button to close it; the focus returns to the button.

- **Metadata** lists everything recorded about the image in five sections: *Product* (satellite, channel, region, type, time, size in pixels,
  depth, status), *File* (format, size, checksum and its algorithm, the path inside the data root, when it was stored), *Reception* (the reception that
  received it, when known, its status and the decoder plugin), *Source headers* (the header fields delivered with the file, with their original
  names, in the order they came) and *Derived versions* (the files made from this image, such as its preview). The search box filters the keys and
  the values of every section; the copy button next to a value copies it.
- A value that is not known is shown as **—**. **time of reception** next to the date means the file carried no time of its own and the time it was
  received is shown instead. **cut to the limit** and **characters replaced** mark a header value that was shortened or contained characters that
  cannot be shown; header values are always shown as plain text.
- **History** lists what happened to the image since it was received, newest first: received, stored, indexed, a change of status, re-indexing and
  the creation of its thumbnail, preview, display image or zoom tiles. Older events are loaded with *Show older events*. A history that was lost
  together with the database is not recreated: the list starts from what is still recorded.

## Downloading

The **Download** button above the product information opens a panel with what can be downloaded for this image.

- **Download original** is the file exactly as the station received and stored it, byte for byte. Nothing is converted. Its name tells what it is,
  for example `goes-19_image-abi_C13_20261114T120500Z_original.png`: satellite, product type, channel, UTC time, `original` and the format.
- The panel shows the file name, the size and the **checksum** with its algorithm (SHA-256). To verify a download, compute the SHA-256 of the file
  you saved and compare it with the value shown.
- **Derived versions** are files made from the original, such as the display image the viewer builds for images a browser cannot show as stored.
  Each is labelled *Derived* with its kind, format and size, and its name carries `derived-` and its kind: it is never offered under the name of the
  original. The display image appears in the list after the image has been viewed; versions made by image enhancement appear there when that feature
  is available.
- An **incomplete** image can be downloaded as stored; the panel says so: the parts that were not received are missing from the file.
- If the panel says **The stored file is missing**, the index lists the image but its file is no longer on the disk. It is not recreated: re-index the
  products so the index matches the disk.
- Every download is recorded in the image history as *Exported*. At most four downloads run at the same time; with more, try again in a moment.

Press `Escape` to close the panel; the focus returns to the button.

## Comparing two images

**Compare with…** (in the toolbar) opens a list of images, by default only those of the same satellite, channel and region as the one you are
viewing; turn off *Same satellite, channel and region* to see them all. Choose one to open the comparison, where the viewed image is **A** and the
chosen one is **B**. You can also mark two images in the gallery ([Comparing images](image-gallery.md#comparing-images)).

The comparison has four modes, chosen with the buttons above the images:

- **Side by side**: each image in its own view. With *Link zoom and pan* on (the default when both images have the same size), zooming or moving
  one does the same to the other; turn it off to move them apart.
- **Swipe**: one image over the other. Image A is on the left of a divider and image B on the right; move the divider with the *Divider position*
  slider (arrow keys, `Home` and `End`, or drag it). The value is written next to it.
- **Alternate**: one image at a time. The button shows the other one; the line next to it says which image is on display.
- **Fade** (task 250): image B drawn over image A with an **opacity** you set with the *Opacity of image B* slider (0 to 100 %, 50 % by default; arrow keys, `Home` and `End`, or drag it; the value is written next to it). Zoom and pan stay linked. The fade only changes how the picture is *displayed*: no pixel of either image is mixed or changed, and the opacity (when not 50 %) is part of the address.

Each image is named **A** or **B** with its satellite, channel, date and time (UTC), status and size, always in text. *Swap A and B* exchanges them.
*Open A in the viewer* and *Open B in the viewer* go back to a single image; *Back to the gallery* returns to the page and filters you came from.

Swipe, alternate and fade need two images with the same size in pixels. When the sizes differ (or one is not stored), only side by side is offered, with
zoom and pan apart, and the screen says why. The images are aligned **by pixel position, not by geographic position**: the same pixel of both is
shown at the same place, whatever area of the Earth each covers. An incomplete image keeps its marked areas that were not received. Comparing never
creates or changes an image, and the address of the comparison can be copied or reloaded.

**Compare in an animation or a contact sheet.** When A and B are images of the same satellite, this action opens the comparison dialog of the
[Image Animation](image-animation.md#comparisons-and-contact-sheets) module with A's product line first and B's as the second, over the UTC day of A:
a side-by-side animation, a transition from one to the other, or a contact sheet of A and B themselves (offered only when their times are within
60 seconds of each other, that is, when they are renditions of one scan).

## Map layers (task 246)

Over an original image of a GOES-R satellite the viewer can draw **country borders with coastlines and lakes**, the **lines of states and provinces** and a **latitude and longitude grid** (every 5, 10, 15 or 30 degrees), from the *Map layers* control. They
are **drawn over the picture, never in it**: they follow zoom and pan, stay thin and sharp when you zoom, and are not part of what you download. They are off by default and the choice is kept in the address, so a reload or the back button
brings them back. The lines are placed with the same navigation as the latitude and longitude of *Value under the cursor* and agree with the coasts to within a few pixels (the data is a 1:50 000 000 map and the navigation is accurate to about one pixel), so
they are a guide, not a survey. The map data is Natural Earth, public domain, and is credited while a layer is on. An image with **no navigation** shows no layers and says why; to put the lines into a saved picture use the
*Map overlay* step of the Image Enhancement screen on the original, or use **Edit** on the derived version (below).

A **derived version** (an enhanced channel, a false colour, a composite) is drawn with the navigation of one of the received images it was made from, which the card names
(*Placed with the navigation of channel 2…*), as long as none of its steps moved the pixels. A version that was cropped, rotated or flipped, made before recipes were
recorded, or whose sources are gone or have no navigation, shows no layers and says why. A legend band added below or beside the image is left clear.

## Editing a derived product (task 273)

A derived product (an enhanced version, a false colour, a composite) has an **Edit** button in the box that says what it was made from. It
opens the Image Enhancement screen **filled with what made the product**: the same operations and parameters, or the same recipe with the same
source images, and its map and legend steps. Change what you need (for example turn on the **Graticule** of the *Map overlay*) and save: a
**new product** is stored, and the one you started from stays as it is.

- A product made before the recipes were recorded shows **Edit** greyed out with the reason; the editor cannot be filled from it.
- An **animation** shows **Edit** greyed out and *Unsupported*: it has no recipe of its own. Open one of its frames and edit that image.
- Edit is shown only to accounts that may process images.

## What a coloured image means (task 449)

Right below an image coloured by the station, in every mode, a text says **what it shows**, **what the colours say** (with their temperatures,
heights or rain rates) and **what it is for**. The same text is in the public gallery and in the animation of a rule. A picture made with a table of your
own is explained by its channel, and its colours by the [legend](#colour-legend-task-248).

## Colour legend (task 248)

Over a **colour version** (a picture made by a gradient or a colour map in Image Enhancement) the viewer shows a **legend**: a colour bar
with its values, in the unit of the data (for a temperature in kelvin, in degrees Celsius too, for example *238 K (-35 °C)*), and a line
with the satellite, product, region and time. Where the colours change abruptly (the Goestools infrared gradient has a step at 238 K) the
bar shows the step and the value is marked. The values are text, so a screen reader reads them; the colours alone carry nothing. The legend is
generated from the same gradient that coloured the picture, so it cannot disagree with it. A colour made by a two-dimensional false-colour
table has no scale: it shows the caption and *Visual enhancement*.

The legend is **over the picture, never in it**: the *Legend* button hides and shows it (it is on by default, and it takes no clicks, so it
does not get in the way of panning or the pixel readout). It adapts to a phone screen and to both themes. *Download with legend* makes a copy
of the picture with the legend and the caption in a **band below the image** (the pixels of the image are not touched), stores it as a new
derived version and downloads it; asking twice does not store twice. A version that already has the band shows no overlay (the legend is in
the picture).

## Processing history (task 106)

In the **Advanced** interface mode the viewer shows a **Processing history** card. For an original it lists every version made from it; for a
version it shows the record of that version: when it was made (UTC), by which software version, each step with its operation version and
values, and the originals it came from (a link opens each one, an original that was removed is marked). **Apply to another image…** applies
the chain to an image you choose and stores a new version of it; **Delete version** removes a derived version after a confirmation and, in the
viewer of that version, takes you back to its original. An original cannot be deleted here. See [Image Enhancement](image-enhancement.md#processing-history-task-106).

## Not available yet

Comparing a whole series of images and a difference image between two images are added by later versions.

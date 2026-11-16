# Image Viewer

The **Image Viewer** shows one image your station has stored, with the information the station holds about it. It
has no entry in the menu: you open it by choosing a card in the [Image Gallery](image-gallery.md). Everything it
shows comes from the stored product; nothing is an example.

## What you see

- **The image**, fitted to the available area with its proportions kept: it is never cropped and never stretched.
  The area around it is a neutral gray, so the edges of the image can be seen in the light and in the dark theme.
  While the image loads, a progress bar and the percentage are shown. If it cannot be shown, the viewer says why
  and offers *Try again*.
- **Product information** beside the image (below it on a narrow screen): satellite, channel, date and time,
  region, product type, format, dimensions in pixels, bit depth, file size and the reception status. The time is
  in **UTC** and the zone is written next to it; when the image does not carry its own time, the time of reception
  is shown and the panel says so. A value the image does not have is shown as **—**, never as zero.
- **Shown as.** This line says what is on screen: *The original, as stored*, or *Display rendition*.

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

## Back to the gallery

*Back to the gallery* (and the *Image Gallery* step of the breadcrumb) returns to the page of the gallery you came
from.

## When the image is not found

If the identifier in the address is unknown (for example the image was removed) or is not valid, the viewer says
**Image not found** and links to the gallery.

## Incomplete images

An image whose status is *Incomplete* or *In progress* opens with its status shown, and a note says that the
missing areas are not marked yet. It is shown as it is stored.

## Not available yet

Zoom and previous/next navigation, the full metadata, the marking of missing areas, comparing two images and
downloads are added by later versions.

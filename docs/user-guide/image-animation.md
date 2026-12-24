# Image Animation

**Image Animation** (menu *Images*) plays the images of one product as a loop, like a short video: by default the
current day, so you can watch clouds and weather systems move. It works on a desktop with the mouse and the keyboard
and on a phone with touch. The pictures are the previews of the stored images; the originals are never changed.

## Choosing what to play

- **Product.** Choose the satellite, the product kind, the channel and the region. Only combinations your station has
  received are offered. The products of each rule of the [enhanced products](enhanced-products.md) are a product kind of
  their own (*Enhanced products: fc* plays the false colour). You can also start from the **Animate** button of a card in [Latest Images](latest-images.md)
  or from the toolbar of the [Image Viewer](image-viewer.md): both open the animation of that product over today.
- **Range.** *Today (UTC)* and *Today (local time)* run from 00:00 in that clock to now; the last 3, 6, 12 and 24 hours end
  now. *Custom* takes a day or a start and an end, in **UTC**, of up to 7 days. Choose *Refresh* to load the images that
  arrived since you opened the page.
- **Same animation, same address.** The product, the range, the speed and the mode are in the address of the page: reload
  it, or copy the address, and the same animation opens.

## What you see

- The picture, with the **UTC time** of the frame and its place in the series ("12 / 96") over it. A frame that was received
  incompletely is marked. A frame that is not loaded yet, or could not be loaded, says so; nothing is drawn in its place.
- While the previews load (four at a time, the newest first) a bar shows the progress. When all are loaded the animation
  starts from the first frame, unless you already took control or your system asks for reduced motion; then press
  *Play*.
- The **timeline** has one mark per frame: lighter while it is not loaded, crossed out when it could not be loaded, amber when
  it was received incompletely. A red vertical mark is a **gap**: images that should have arrived, going by the normal repeat
  time of the product, and did not. The gaps are also listed in text with the number of frames missing. A product with no
  fixed repeat time has no gaps. Drag the slider to look at any frame.
- When the range holds more images than the animation takes (96 by default; the `images.animationMaxFrames` option sets it,
  10 to 300), the newest are shown and the page says so. Choose a shorter range to see the rest.

## Controls

| Control | What it does |
|---|---|
| Play / pause | Starts or stops the animation |
| First, previous, next, last frame | Steps one frame; stepping pauses the animation |
| Speed | 1 to 20 frames per second (6 by default) |
| Mode | *Loop* returns to the first frame after the last; *Back and forth* reverses at both ends |
| Pause on the last frame | 0, 0.5, 1 or 2 seconds added to the last frame (1 second by default) |
| Skip incomplete frames | Leaves the frames received incompletely out of the playback; they stay on the timeline |

## Shortcuts

| Keys | Action |
|---|---|
| `Space` | Play or pause |
| `←` and `→` | Previous and next frame |
| `Home` and `End` | First and last frame |
| `+` and `-` | Faster and slower |

The shortcuts do nothing while a form field (a list, a time or the timeline) has the focus. On a touch screen, **tap** the
picture to play or pause and **swipe** sideways (at least 40 pixels) to step one frame.

The animation pauses while the browser tab is hidden and continues when you come back to it, if it was playing.

## Memory and phones

Every frame is kept in the browser as a decoded picture while the animation runs: about 16 MB for a 2048 x 2048 preview
(the default size is 2048 pixels on the longest side), so a long range needs a lot of memory. On a phone use ranges of up to 24 hours,
or ask the administrator for fewer frames (`images.animationMaxFrames`) or smaller previews (`images.previewMaxSide`).

## When it is empty

With no image of the product in the range, the page says so: choose a longer range or another product. Exporting an
animation as a file is not available yet.

## Export

An animation can also be made **by a rule of the enhanced products** ([enhanced-products.md](enhanced-products.md#animations), off by
default), for the public gallery: the rule's own GIF is separate from the exports you ask for here, which are never published.

The **Export** button of the controls saves the animation you are looking at as a file: an **animated GIF** (always) or an **MP4** video (when the
administrator installed the `ffmpeg` program; otherwise the option is disabled and says why, see
[../operations/animation-export.md](../operations/animation-export.md)).

1. Press *Export*. The dialog shows how many frames will be exported (at least two are needed): the frames of the range you chose.
2. Choose the **format**, the **size** (the longest side in pixels, up to the size of the previews), the **speed** (1 to 20 frames per second) and
   how long the **last frame is held** (0 to 2 seconds).
3. Press *Start export*. The export is a background job: a bar shows the frames done, you can close the dialog or leave the page and the job goes on,
   and you can *Cancel* it. One export runs at a time and four more may wait; when the queue is full the dialog says to try again later.
4. When it is done, *Download* saves the file, and the product is listed in the Image Gallery as an **animation** with the settings it was made with.

What to know:

- The file is made from the **previews** of the images, reduced to the size you chose; the originals are not changed. A frame whose preview cannot be
  read is **left out** and the dialog says how many; it is never replaced by another image.
- A **GIF of a single-channel image** keeps its 256 gray levels. A colour animation (enhanced or false colour images) uses **one palette of up to 256
  colours** for the whole file, without dithering, so it can show banding in smooth gradients; MP4 keeps the colours better and is much smaller.
- The same request gives the same file (it is not stored twice).
- A file larger than the limit of the station (200 MiB by default) is stopped and nothing is stored.
- Jobs are remembered only until the station restarts; the files they made stay.
- **Watermark.** When the administrator turned the watermark on (any scope but *off*, in the configuration), the export also makes a **marked copy** with the
  mark on every frame, as a second stage of the same job (the bar starts again and the job takes about twice as long). The file you download is the
  original, without the mark; the marked copy is kept for the public gallery and for the exports the scope covers. If the copy cannot be made
  (it is over the size limit, the logo is missing) the export is still stored and the job tells why there is no copy; that animation is then not shown in a
  public gallery that requires the mark. Cancelling during the second stage cancels the whole export.

## Comparisons and contact sheets

The **Compare** button of the controls (next to *Export*) makes a picture from several product lines of the same satellite, with the line you are looking
at as the first:

- **Side by side or grid**: two lines side by side, or up to four (2 x 2) or nine (3 x 3) in a grid, over the same range, one frame for each frame of the
  first line. Every panel has a **label** with the satellite, the channel or product and the region (or the text you typed), and the UTC time of the frame
  it shows. The other lines are matched to the first **by scan time**, within 60 seconds; where a line has no frame that close the panel says *no frame
  near hh:mmZ*: it is never filled with an image of another time. All the panels have the same scale; an image is never enlarged.
- **Transition**: one rendition changes into another for every scan, for example the false colour into the enhanced channel 15: the first is held, it
  changes by a **cross-fade** (the two mixed in proportion) or a **wipe** (the second uncovers the first from the left), and the second is held. You choose
  how long each is held (0 to 5 seconds) and how long the change lasts (0.1 to 5 seconds). A scan that lacks one of the two renditions is left out and
  counted.
- **Contact sheet**: one still picture (PNG or JPEG) of up to nine renditions of **one scan**, labelled. You choose the scan, and the renditions that
  were received for it (each within 60 seconds of that scan).

The dialog shows, before you start, how many frames of each line match the first and where the gaps are, and a *preview* of the first scan made from the
images already on the screen (the real picture is made by the station). Then it works like [Export](#export): a background job, one at a time, the
result stored as a product of the gallery (an **animation**, or a **contact sheet** with a thumbnail that opens in the Image Viewer). The size is limited
by the memory of the station (1 024, 1 536 or 2 048 pixels on the longest side) and a transition by 900 frames; MP4 needs the `ffmpeg` program as for the
export.

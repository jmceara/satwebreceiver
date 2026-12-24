# Enhanced products (colour images like Goestools)

The station can make coloured products **by itself** as images arrive, the way a Goestools station does with `goesproc`: the
enhanced infrared images, the false colour and the Level 2+ products in colour, all with the map borders. The switch **Colour images
like Goestools**, the counters and the progress of a back-fill are in **Configuration → Images** (the **Enhanced products** panel, below
the form); the rules are in the **Enhanced Product Rules** screen (menu *Images*), which the panel links to.

Every product is a **derived version**: it is listed next to its original in the **Image Gallery**, in **Latest Images** and in the
**animations**, and it opens in the **Image Viewer**. The originals are never changed. A coloured product is a picture to look at, a
visual enhancement and **not a calibrated measurement**.

## Turning it on

Turn on **Colour images like Goestools** and save. It is **off** until you turn it on, on every kind of computer, because it uses
processor time and disk space. From then on, every image that arrives complete is given to the rules that are on.

If you used the switches *False colour images* and *Enhanced infrared images* of an earlier version, nothing changes for you: the
station turned them into the master switch and the rules, with the same regions and wait.

## The rules

A **rule** says which images it takes and what it makes from them. The station starts with the rules of the Goestools configuration:

| Rule | Takes | Makes |
|---|---|---|
| Channel 07 enhanced | channel 7 of any satellite (the GOES-R images), every region | the Goestools gradient of channel 7, with borders |
| Channel 08 and 09 enhanced | channels 8 and 9 | the water vapour gradient, with borders |
| Channel 13, 14 and 15 enhanced | channels 13, 14 and 15 | the infrared gradient (cold tops in colour), with borders |
| False colour (FC) | channels 2 and 13 of one scan | the false colour (wx-star table and channel 02 curve), with borders |
| Level 2+ rules (SST, LST, CAPE, TPW, rainfall rate, cloud top temperature and height) | the Level 2+ product of that code | the product in colour in its unit, with borders |
| USRadioguy false colour (day, night and natural tables), with the channel 02 curve | channels 2 and 13 of one **full disk** of GOES-19 or GOES-18; the channel 2 image alone for the curve | three colour pictures and one gray picture of the scan, with borders |
| USRadioguy Himawari-9 false colour (day and night tables) | the bands VIS and IR1 of one relayed Himawari-9 full disk | two colour pictures, with borders |
| USRG GeoColor | channels 2 and 13 of one **full disk** of GOES-19 or GOES-18; VIS and IR1 of one relayed Himawari-9 full disk | the false colour with the land in its natural colour for the time of the year, with borders |
| USRG GeoFusion | the same images | USRG GeoColor with the colours of cold cloud tops over it, with borders |

**USRG GeoColor and USRG GeoFusion** follow the products of the same name of the USRadioguy edition of Goestools (Carl Reinemann, on
Goestools by Pieter Noordhuis). Clouds, ocean and night are those of the USRadioguy false colour. On land the brightness is what the
satellite saw, but the **colour is not**: it is that of NASA's Blue Marble (Reto Stockli, NASA Earth Observatory) for the time of the
year, so a flood, a fire or an early winter does not show in it. Coasts come from Natural Earth. The pictures are for looking at, not
for measuring. Everything needed is in the application; nothing is downloaded. No product is made, and the rule says why, when a
channel is missing (GOES-18 relayed through GOES-19 brings channel 13 only) or when the image does not say where on the Earth it is.

The USRadioguy rules are the tables of the **USRadioguy edition of Goestools** by Carl Reinemann (usradioguy.com), on the Goestools of
Pieter Noordhuis (BSD-2-Clause, <https://github.com/creinemann/goestools>), shown with their credit in each rule's overview and in the list
of 2-D tables of Image Enhancement. They are on by default (when the master switch is on), take the full disk only, and each can be
switched off like any rule. The night table is the day table with the cloud tops of the night side kept visible, and works by day too;
the natural table is experimental. Their colours are visual enhancements; those of Himawari-9 were calibrated by the authors on the
images relayed through GOES-West, so a HimawariCast image, whose samples have another scale, may come out with wrong colours.
A station that already saved its rules does not get the new ones by itself: use **Add missing built-in rules** (see
[below](#rules-added-after-your-station-was-set-up)), or **Reset to the defaults** (which removes rules you made), or create them by
hand with **New rule**. An upgraded station that used the old switches keeps these rules off.

The **Enhanced Product Rules** screen lists every rule with what it makes, what it takes, its state, what it made since the application
started and when it last made something; it is drawn in the layout style chosen in Configuration → General
([layout styles](layout-styles.md)). A rule that runs is *Available*, a rule that is off or whose master switch is off is *Stopped*, the rule
being back-filled is *Running*, and a rule that **cannot run** (for example an operation that does not exist) is a *Warning* that says why;
it is never run. Open a rule for its **Overview** (what it does, what it made, the last problem). In both modes, **Switch off** or **Switch
on** a rule: off, it makes nothing more (what it made stays).

A rule of **several channels** (the false colour) waits for the other channels of the scan; when one does not complete within the wait
(5 minutes by default) the scan is **given up** and the panel and the log say which channel was missing. A channel with no calibration
cannot be coloured by a gradient in kelvin: it is counted as failed and nothing is invented.

GOES often relays the visible and the infrared channels of full disks taken **10 minutes apart**. *Minutes the scan of another channel may be
apart* (Settings of the rule, a composition only) lets the rule use the closest scan when the wait is over; the built-in GOES GeoColor uses 10
minutes, every other rule 0. The picture has the time of its first channel, and its metadata say when each one was taken. If the right channel arrives
later, the picture is made again with it. A rule saved before this setting existed keeps 0: change it in its Settings, or restore the built-in rules.

## Animations

A rule can also make an **animation** of its own outputs, for the [public gallery](public-gallery.md) or for you. It is **on by
default in every built-in rule** (24 frames of 500 milliseconds; task 400) and **off in a rule you create** until you set it. In the
**Animation** group of a rule (or in the *New rule* dialog) set **Animation frames** to a number from 2 to 48 (0 turns it off) and the
**Time of a frame** (100 to 2000 milliseconds, 500 by default). After each new output of the rule the station makes an animated GIF of
the newest outputs of the same product line (satellite, region and channel), through the same low-priority queue as the animation
export, so reception is never delayed; when that queue is full the animation is skipped and made after a later output. A line gets at
most one animation every 15 minutes and keeps its newest one: the ones made before are removed. The animation is listed under the rule
in the Image Gallery as an *animation*; one you export yourself is never listed under a rule.

**What it costs.** An animation is a GIF encode of up to 24 frames, 768 pixels at most, on one thread of the lowest priority, one
at a time, so reception, storage and the rest of the processing come first. Measured with synthetic frames (1024 x 768 sources, no watermark)
and a busy receiver stood in for by arithmetic threads: **0.5 s** on a PC with 8 cores, **2.9 s** on a Raspberry Pi 3 B+ with the
receiver idle, **3.4 to 3.5 s** with one or two cores busy and **3.9 to 4.9 s** with three of four busy; with all four cores kept busy the
encode is held back (5 to 19 s) rather than slow the receiver. The memory is about 30 MiB. With the watermark on, the marked copy
roughly doubles the time (see [the watermark](watermark.md)). The bounds do not change: one animation per product line every
15 minutes, a bounded queue that skips the animation when full, reception never waits. To stop it, set **Animation frames** to 0 in
the rule, or clear **Animations** in the public gallery.

## Editing rules (Advanced mode)

Turn on **Advanced mode** (Configuration → General) to edit the rules in the screen:

- The **Settings** section of a rule edits its name, the product kind, what it makes (a **colour table** of the catalog, other **steps** written as in Image
  Enhancement, a built-in **composition** such as the false colour, or a built-in **composite** such as the blend of the false colour with
  the cold tops), the satellites, regions, channels or Level 2+ product codes it takes (empty takes any), the **map layers** (borders,
  states and provinces, a grid) and their colour, the **legend and caption band**, the wait of a rule of several channels and its [animation](#animations). **Save**
  saves that rule alone; a problem is shown on its field. The identifier is not changed.
- **Preview on a recent image** (an action of the rule, and its **Preview** section) shows what the rule makes on the most recent image of the last seven days it takes, with a link to that
  image. Nothing is stored.
- **New rule** (above the list) and **Duplicate** open the editor in a dialog, which can preview the new rule before it is saved. **Remove**
  a rule asks first (the products it made are kept). **Reset to the defaults**, above the list, asks first (your own rules are removed;
  the products already made are kept).
- A changed rule applies to the next image that arrives. When it makes a product again from an image it already used, the new product
  **replaces** the one it made before.

## Rules added after your station was set up

A station keeps the rules it saved; built-in rules added in a later version do not appear by themselves. In the **Advanced mode**, **Add missing
built-in rules** (above the list, next to *Reset to the defaults*) adds them. The button shows how many are missing and is off, with a note, when
the station has them all. It asks first and lists the names. Then:

- A rule is *missing* only by its identifier. A built-in rule you **deleted** is missing too and is **restored**.
- A rule you created or edited is **never changed or removed**, and the master switch is left as it is.
- Each added rule comes with the built-in's own settings and its own on or off state (the built-in rules decide which start on), and nothing is
  processed again for the images already received: use [Back-fill](#back-fill) on a rule if you want that.
- The result message names what was added. Running it again adds nothing.
- **Animation (task 400).** Every rule the action adds or restores comes with the animation on (24 frames); the confirmation says so. The
  confirmation also offers, with its own count and a box that is ticked, to **turn on the animation of the unedited built-in rules**: the
  saved built-in rules that are still exactly as they were shipped and have no animation. A rule you edited in any other way (name,
  images it reads, recipe, layers, wait, on or off) keeps its own settings. A rule that is unedited but on which you had set the animation
  to 0 cannot be told from one that never had it, so it is offered too; untick the box to leave it. When only that part applies the button
  reads *Turn on the animation of N built-in rules*. The master switch is not changed.

## Back-fill

A rule works on the images that arrive after it is on. To make its products for images already stored, use **Back-fill** (Advanced mode):
an action of the rule in the screen: choose a start and an end in UTC (at most 31 days), **Count the images** to see how many it would work
on, then **Start the back-fill**. One back-fill runs at a time: the screen and the Configuration → Images panel show its progress and can
cancel it. It runs whether the rule is on or not, never by itself, and the images that arrive meanwhile keep
their place. A scan whose other channels are not stored is skipped.

## Where the products appear

- **Image Gallery:** each product has the badges *Enhanced version* and *Rule …*. The filter **Rule** and the grouping **Rule** list the
  products of one rule.
- **Latest Images:** each rule is a card of its own (*Rule ch13-enhanced*), next to the original channels.
- **Image Animation:** each rule is a product kind of its own (*Enhanced products: fc*), so the false colour plays as one animation.
- **Image Viewer:** a product says the rule that made it and links to its original; an original image says the colour products are made by
  the rules.
- **Product Catalog:** the *False colour (FC)* card says whether it is made now and links to the false colour images.

## Disk and retention

The products are stored as **lossless PNG** files (the gallery and the viewer show a JPEG preview). A retention policy of the *derived*
files can keep only some days of one rule: give it the **Rule of the enhanced products** (for example `fc`) in the **Retention Policies**
screen (Advanced mode). See [retention](retention.md).

## It never slows reception

The work runs at low priority, one image at a time, after the image is stored. When its queue is full a job is **dropped and counted**
(*Jobs dropped because the queue was full*), never delayed. The counters (products made, already stored, scans waiting, given up, failed,
dropped) are on the panel and in the System Monitor as `images.colour.*`.

On a desktop PC one rule takes 3 to 5 seconds of one processor core for a full disk; the false colour takes about 30 seconds on a Raspberry
Pi 3 and 16 on a Raspberry Pi 4. Turn the rules you do not need off.

The USRadioguy rules add **four files per GOES full disk** (three colour, one gray) and **two per Himawari-9 relay scan** (about one an hour);
their size on a real full disk was not measured. The table lookup alone takes under half a second of one core for a full disk on that PC;
the rest of the work is that of any other rule.

USRG GeoColor and USRG GeoFusion add **two files per full disk**, of about 49 MB each for a full disk of 5 424 x 5 424 (so is each false colour
file): with a visible full disk every half hour that is almost 5 GB a day for the two, so by default the two are kept for **2 days** only (about 10 GB; older composites are deleted by the retention, the plain false colour products are not touched). Change or disable that in the retention panel, see [retention](retention.md), or switch off what you do not want. Each takes
about 50 seconds on a Raspberry Pi 3, 20 on a Raspberry Pi 4 and 6 on a desktop PC, at low priority.

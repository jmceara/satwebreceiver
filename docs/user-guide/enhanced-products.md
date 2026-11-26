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

The **Enhanced Product Rules** screen lists every rule with what it makes, what it takes, its state, what it made since the application
started and when it last made something; it is drawn in the layout style chosen in Configuration → General
([layout styles](layout-styles.md)). A rule that runs is *Available*, a rule that is off or whose master switch is off is *Stopped*, the rule
being back-filled is *Running*, and a rule that **cannot run** (for example an operation that does not exist) is a *Warning* that says why;
it is never run. Open a rule for its **Overview** (what it does, what it made, the last problem). In both modes, **Switch off** or **Switch
on** a rule: off, it makes nothing more (what it made stays).

A rule of **several channels** (the false colour) waits for the other channels of the scan; when one does not complete within the wait
(5 minutes by default) the scan is **given up** and the panel and the log say which channel was missing. A channel with no calibration
cannot be coloured by a gradient in kelvin: it is counted as failed and nothing is invented.

## Editing rules (Advanced mode)

Turn on **Advanced mode** (Configuration → General) to edit the rules in the screen:

- The **Settings** section of a rule edits its name, the product kind, what it makes (a **colour table** of the catalog, other **steps** written as in Image
  Enhancement, a built-in **composition** such as the false colour, or a built-in **composite** such as the blend of the false colour with
  the cold tops), the satellites, regions, channels or Level 2+ product codes it takes (empty takes any), the **map layers** (borders,
  states and provinces, a grid) and their colour, the **legend and caption band**, and the wait of a rule of several channels. **Save**
  saves that rule alone; a problem is shown on its field. The identifier is not changed.
- **Preview on a recent image** (an action of the rule, and its **Preview** section) shows what the rule makes on the most recent image of the last seven days it takes, with a link to that
  image. Nothing is stored.
- **New rule** (above the list) and **Duplicate** open the editor in a dialog, which can preview the new rule before it is saved. **Remove**
  a rule asks first (the products it made are kept). **Reset to the defaults**, above the list, asks first (your own rules are removed;
  the products already made are kept).
- A changed rule applies to the next image that arrives. When it makes a product again from an image it already used, the new product
  **replaces** the one it made before.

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

On the computer the rules were measured on (a desktop PC), one rule takes 3 to 5 seconds of one processor core for a full disk. A
Raspberry Pi was not measured yet: turn the rules you do not need off.

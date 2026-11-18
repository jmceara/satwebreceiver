# Product Catalog

The **Product Catalog** (menu *Images*) explains what each product and each channel your station can receive is
for, and shows what your station actually holds of it. Open it from the menu, or from the *About this channel*
panel of the [Image Viewer](image-viewer.md).

## What you see

- **Satellite.** Choose the satellite; the lists below are for that satellite.
- **Product kinds.** One card per kind of product (for example the ABI imagery, the EMWIN text, the administrative
  messages): its name, what it is, how many are stored, the time of the latest one, how often it repeats on the
  broadcast (*continuous or variable* when it has no fixed repeat) and the virtual channels that carry it.
- **Channels.** One card per channel (band) of the instrument: its number and short name, the wavelength in
  micrometers, its category (visible, near infrared, infrared, water vapor), a short line about what it shows
  (clouds, water vapor, fires, fog, snow), how many images are stored and the time of the latest in **UTC**.
  *All details* opens the full description: what it shows, what it is used for, the transmissions that carry it,
  and where the description comes from and when it was verified.
- **Colour products.** False colour is a colour full disk **composed from channel 02** (through a contrast curve)
  **and channel 13** (through a colour table); the satellite does not transmit it ready. The *False colour (FC)* card is
  shown as **Not Implemented** until your station has stored an *Enhanced* version of that satellite, made by hand in
  Image Enhancement or by the *easy mode* (Configuration, Images, see the
  [Image Enhancement guide](image-enhancement.md#automatic-colour-images-task-252)); then it shows **Available** and a
  link to those versions with their number. The number counts every enhanced version of the satellite, not only false
  colour. Every image your station receives is still a single channel, or a single derived quantity, in greyscale; a
  colour image is always a derived version.
- **Level 2+ products.** Derived products such as the cloud top temperature are listed under *ABI imagery*
  (virtual channel 25). They have **no channel** and do not appear in the channel list; the viewer shows
  their channel as a dash and the gallery as unknown.
- **Not in this transmission.** The channel exists on the satellite, but the transmission your station receives
  does not carry it, so you will never see an image of it. For GOES-R HRIT, for example, only seven of the sixteen
  bands are broadcast.
- **Open in gallery** opens the [Image Gallery](image-gallery.md) already filtered by that satellite and channel (or
  product type). It appears only when images exist.

## Searching

Type in the *Search* box a channel number (`13`), a name or a keyword (`fire`, `vapor`, `fogo`). Case and accents
do not matter, and the text is searched in the language of the interface and in English. While the box is not
empty, the results replace the lists, best match first: an exact number first, then names, then descriptions.
Clear the box to return to the lists.

## Where the descriptions come from

Each description comes from the receiving plugin, with its source and the date it was verified (shown in *All
details*). The counts and times come from your own stored images; nothing is estimated. A value your station
has stored that no catalog describes is listed with its raw name and marked *Not described*. With no image stored
yet, the counts are zero and the catalog is still shown, because it describes what the station can receive, not what it
has received.

The same channel name appears on the gallery cards, and the viewer shows the full description of the channel of
the open image.
